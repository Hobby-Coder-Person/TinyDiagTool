#include "Application.h"
#include "../Framework/ToolRegistry.h"
#include "../Framework/AppContext.h"
#include "../../Features/HardwareTool/HardwareScanner.h"
#include "../../Features/InputTool/InputManager.h"
#include "../../Win32/Security.h"
#include "imgui.h"
#include "imgui_impl_win32.h"
#include "imgui_impl_dx11.h"

// Forward declare the Win32 message handler for ImGui
extern IMGUI_IMPL_API LRESULT ImGui_ImplWin32_WndProcHandler(HWND hWnd, UINT msg, WPARAM wParam, LPARAM lParam);

// Ensure definition if using older SDKs
#ifndef WM_DPICHANGED
#define WM_DPICHANGED 0x02E0
#endif

namespace Engine {

    // Global pointer for the WndProc to access the application instance
    static Application* g_App = nullptr;

    Application::Application(const std::wstring& title, int width, int height)
        : m_title(title), m_width(width), m_height(height), m_hwnd(nullptr)
    {
        g_App = this;
        memset(&m_wc, 0, sizeof(m_wc));

        // [REF] Enable Per-Monitor DPI Awareness (V2)
        ::SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Elevate privileges on startup
        Win32::Security::EnableDebugPrivilege();
    }

    Application::~Application() {
        Cleanup();
        g_App = nullptr;
    }

    void Application::Run() {
        if (!InitializeWindow()) return;
        if (!InitializeGraphics()) return;
        InitializeGui();

        Engine::Framework::AppContext appContext;
        appContext.isShuttingDown = false;
        appContext.mainHwnd = (void*)m_hwnd;

        appContext.hwScanner = std::make_shared<Features::HardwareTool::HardwareScanner>();

        auto tools = Framework::ToolRegistry::Get().CreateAllTools();
        for (auto& tool : tools) {
            tool->Init(&appContext);
        }

        Framework::IDiagnosticTool* activeTool = tools.empty() ? nullptr : tools[0].get();

        bool done = false;
        while (!done) {
            MSG msg;
            while (::PeekMessage(&msg, nullptr, 0U, 0U, PM_REMOVE)) {
                ::TranslateMessage(&msg);
                ::DispatchMessage(&msg);
                if (msg.message == WM_QUIT) done = true;
            }
            if (done) break;

            if (appContext.isShuttingDown) break;

            ImGui_ImplDX11_NewFrame();
            ImGui_ImplWin32_NewFrame();
            ImGui::NewFrame();

            ImGui::DockSpaceOverViewport(0, ImGui::GetMainViewport(), ImGuiDockNodeFlags_None);

            ImGui::Begin("Navigator");
            if (ImGui::CollapsingHeader("Tools", ImGuiTreeNodeFlags_DefaultOpen)) {
                for (const auto& tool : tools) {
                    bool isSelected = (activeTool == tool.get());
                    if (ImGui::Selectable(tool->GetName().c_str(), isSelected)) {
                        activeTool = tool.get();
                    }
                }
            }
            ImGui::End();

            if (activeTool) {
                ImGui::Begin(activeTool->GetName().c_str());
                activeTool->Draw();
                ImGui::End();
            }

            ImGui::Render();
            const float clear_color_with_alpha[4] = { 0.1f, 0.1f, 0.1f, 1.0f };
            m_pd3dDeviceContext->OMSetRenderTargets(1, &m_mainRenderTargetView, nullptr);
            m_pd3dDeviceContext->ClearRenderTargetView(m_mainRenderTargetView, clear_color_with_alpha);
            ImGui_ImplDX11_RenderDrawData(ImGui::GetDrawData());

            if (ImGui::GetIO().ConfigFlags & ImGuiConfigFlags_ViewportsEnable) {
                ImGui::UpdatePlatformWindows();
                ImGui::RenderPlatformWindowsDefault();
            }

            m_pSwapChain->Present(1, 0);
        }
    }

    bool Application::InitializeWindow() {
        m_wc = { sizeof(WNDCLASSEXW), CS_CLASSDC, WndProc, 0L, 0L, GetModuleHandle(nullptr), nullptr, nullptr, nullptr, nullptr, L"TinyDiagTool", nullptr };
        ::RegisterClassExW(&m_wc);

        m_hwnd = ::CreateWindowW(m_wc.lpszClassName, m_title.c_str(), WS_OVERLAPPEDWINDOW,
            100, 100, m_width, m_height, nullptr, nullptr, m_wc.hInstance, nullptr);

        if (!m_hwnd) return false;

        ::ShowWindow(m_hwnd, SW_SHOWDEFAULT);
        ::UpdateWindow(m_hwnd);
        return true;
    }

    bool Application::InitializeGraphics() {
        DXGI_SWAP_CHAIN_DESC sd = { 0 };
        sd.BufferCount = 2;
        sd.BufferDesc.Width = 0;
        sd.BufferDesc.Height = 0;
        sd.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        sd.BufferDesc.RefreshRate.Numerator = 60;
        sd.BufferDesc.RefreshRate.Denominator = 1;
        sd.Flags = DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH;
        sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        sd.OutputWindow = m_hwnd;
        sd.SampleDesc.Count = 1;
        sd.SampleDesc.Quality = 0;
        sd.Windowed = TRUE;
        sd.SwapEffect = DXGI_SWAP_EFFECT_DISCARD;

        UINT createDeviceFlags = 0;
        D3D_FEATURE_LEVEL featureLevel;
        const D3D_FEATURE_LEVEL featureLevelArray[2] = { D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0 };

        if (D3D11CreateDeviceAndSwapChain(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, createDeviceFlags, featureLevelArray, 2, D3D11_SDK_VERSION, &sd, &m_pSwapChain, &m_pd3dDevice, &featureLevel, &m_pd3dDeviceContext) != S_OK)
            return false;

        CreateRenderTarget();
        return true;
    }

    void Application::InitializeGui() {
        IMGUI_CHECKVERSION();
        ImGui::CreateContext();
        ImGuiIO& io = ImGui::GetIO();
        io.ConfigFlags |= ImGuiConfigFlags_NavEnableKeyboard;
        io.ConfigFlags |= ImGuiConfigFlags_DockingEnable;
        io.ConfigFlags |= ImGuiConfigFlags_ViewportsEnable;

        ImGui::StyleColorsDark();

        ImGuiStyle& style = ImGui::GetStyle();
        if (io.ConfigFlags & ImGuiConfigFlags_ViewportsEnable) {
            style.WindowRounding = 0.0f;
            style.Colors[ImGuiCol_WindowBg].w = 1.0f;
        }

        ImGui_ImplWin32_Init(m_hwnd);
        ImGui_ImplDX11_Init(m_pd3dDevice, m_pd3dDeviceContext);
    }

    void Application::Cleanup() {
        ImGui_ImplDX11_Shutdown();
        ImGui_ImplWin32_Shutdown();
        ImGui::DestroyContext();

        CleanupRenderTarget();

        if (m_pSwapChain) { m_pSwapChain->Release(); m_pSwapChain = nullptr; }
        if (m_pd3dDeviceContext) { m_pd3dDeviceContext->Release(); m_pd3dDeviceContext = nullptr; }
        if (m_pd3dDevice) { m_pd3dDevice->Release(); m_pd3dDevice = nullptr; }

        if (m_hwnd) {
            ::DestroyWindow(m_hwnd);
            m_hwnd = nullptr;
        }
        ::UnregisterClassW(m_wc.lpszClassName, m_wc.hInstance);
    }

    void Application::CreateRenderTarget() {
        ID3D11Texture2D* pBackBuffer = nullptr;
        m_pSwapChain->GetBuffer(0, IID_PPV_ARGS(&pBackBuffer));
        if (pBackBuffer) {
            m_pd3dDevice->CreateRenderTargetView(pBackBuffer, nullptr, &m_mainRenderTargetView);
            pBackBuffer->Release();
        }
    }

    void Application::CleanupRenderTarget() {
        if (m_mainRenderTargetView) {
            m_mainRenderTargetView->Release();
            m_mainRenderTargetView = nullptr;
        }
    }

    LRESULT WINAPI Application::WndProc(HWND hWnd, UINT msg, WPARAM wParam, LPARAM lParam) {
        if (ImGui_ImplWin32_WndProcHandler(hWnd, msg, wParam, lParam))
            return true;

        if (msg == WM_INPUT) {
            Features::InputTool::InputManager::Get().ProcessRawInput(lParam);
        }

        if (g_App) {
            switch (msg) {
            case WM_SIZE:
                if (g_App->m_pd3dDevice != nullptr && wParam != SIZE_MINIMIZED) {
                    g_App->CleanupRenderTarget();
                    g_App->m_pSwapChain->ResizeBuffers(0, (UINT)LOWORD(lParam), (UINT)HIWORD(lParam), DXGI_FORMAT_UNKNOWN, 0);
                    g_App->CreateRenderTarget();
                }
                return 0;

            case WM_DPICHANGED:
            {
                auto* const suggestedRect = reinterpret_cast<RECT*>(lParam);
                ::SetWindowPos(hWnd, nullptr,
                    suggestedRect->left,
                    suggestedRect->top,
                    suggestedRect->right - suggestedRect->left,
                    suggestedRect->bottom - suggestedRect->top,
                    SWP_NOZORDER | SWP_NOACTIVATE);
                return 0;
            }

            case WM_SYSCOMMAND:
                if ((wParam & 0xfff0) == SC_KEYMENU)
                    return 0;
                break;
            case WM_DESTROY:
                ::PostQuitMessage(0);
                return 0;
            }
        }
        return ::DefWindowProcW(hWnd, msg, wParam, lParam);
    }
}