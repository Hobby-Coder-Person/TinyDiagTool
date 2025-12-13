#include "Application.h"
#include "Framework/ToolRegistry.h"
#include "../Win32/Security.h"
#include "Core/Utils.h"
#include "imgui.h"
#include "imgui_impl_win32.h"
#include "imgui_impl_dx11.h"

extern IMGUI_IMPL_API LRESULT ImGui_ImplWin32_WndProcHandler(HWND hWnd, UINT msg, WPARAM wParam, LPARAM lParam);

namespace Engine {

    static Application* g_App = nullptr;

    Application::Application(const std::wstring& title, int width, int height)
        : m_title(title), m_width(width), m_height(height), m_hwnd(nullptr)
    {
        g_App = this;
        memset(&m_wc, 0, sizeof(m_wc));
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

        // --- NEW: Context Initialization ---
        // Create the application context to pass to all tools.
        // This is where you would hook up Database pointers, ConfigManagers, etc.
        Framework::AppContext appContext;
        appContext.isShuttingDown = false; // Initialize state

        // Create tools via Registry
        auto tools = Framework::ToolRegistry::Get().CreateAllTools();

        // Inject Context into every tool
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

            // Optional: Check context for shutdown request from a tool
            if (appContext.isShuttingDown) break;

            ImGui_ImplDX11_NewFrame();
            ImGui_ImplWin32_NewFrame();
            ImGui::NewFrame();

            RenderLayout(tools, activeTool);

            ImGui::Render();
            const float clear[] = { 0.1f, 0.1f, 0.1f, 1.0f };
            m_pd3dDeviceContext->OMSetRenderTargets(1, &m_mainRenderTargetView, nullptr);
            m_pd3dDeviceContext->ClearRenderTargetView(m_mainRenderTargetView, clear);
            ImGui_ImplDX11_RenderDrawData(ImGui::GetDrawData());

            if (ImGui::GetIO().ConfigFlags & ImGuiConfigFlags_ViewportsEnable) {
                ImGui::UpdatePlatformWindows();
                ImGui::RenderPlatformWindowsDefault();
            }

            m_pSwapChain->Present(1, 0);
        }
    }

    void Application::RenderLayout(const std::vector<std::unique_ptr<Framework::IDiagnosticTool>>& tools, Framework::IDiagnosticTool*& activeTool) {

        ImGui::DockSpaceOverViewport(0, ImGui::GetMainViewport(), ImGuiDockNodeFlags_None);

        ImGui::Begin("Navigator");
        if (ImGui::CollapsingHeader("Tools", ImGuiTreeNodeFlags_DefaultOpen)) {
            for (const auto& tool : tools) {
                if (ImGui::Selectable(tool->GetName().c_str(), activeTool == tool.get())) {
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

        DrawLogger();
    }

    void Application::DrawLogger() {
        ImGui::Begin("Logs");
        auto logs = Core::Logger::Get().GetLogsCopy();
        for (const auto& log : logs) {
            ImVec4 color = (log.type == "ERROR") ? ImVec4(1, 0.4f, 0.4f, 1) : ImVec4(1, 1, 1, 1);
            ImGui::TextColored(color, "[%s] %s", log.type.c_str(), log.message.c_str());
        }
        if (ImGui::GetScrollY() >= ImGui::GetScrollMaxY()) ImGui::SetScrollHereY(1.0f);
        ImGui::End();
    }

    bool Application::InitializeWindow() {
        m_wc = { sizeof(WNDCLASSEXW), CS_CLASSDC, WndProc, 0L, 0L, GetModuleHandle(nullptr), nullptr, nullptr, nullptr, nullptr, L"TinyDiagTool", nullptr };
        ::RegisterClassExW(&m_wc);
        m_hwnd = ::CreateWindowW(m_wc.lpszClassName, m_title.c_str(), WS_OVERLAPPEDWINDOW, 100, 100, m_width, m_height, nullptr, nullptr, m_wc.hInstance, nullptr);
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
        if (io.ConfigFlags & ImGuiConfigFlags_ViewportsEnable)
        {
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
        if (m_hwnd) { ::DestroyWindow(m_hwnd); m_hwnd = nullptr; }
        ::UnregisterClassW(m_wc.lpszClassName, m_wc.hInstance);
    }

    void Application::CreateRenderTarget() {
        ID3D11Texture2D* pBackBuffer = nullptr;
        if (SUCCEEDED(m_pSwapChain->GetBuffer(0, IID_PPV_ARGS(&pBackBuffer))) && pBackBuffer) {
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

        if (g_App) {
            switch (msg) {
            case WM_SIZE:
                if (g_App->m_pd3dDevice != nullptr && wParam != SIZE_MINIMIZED) {
                    g_App->CleanupRenderTarget();
                    g_App->m_pSwapChain->ResizeBuffers(0, (UINT)LOWORD(lParam), (UINT)HIWORD(lParam), DXGI_FORMAT_UNKNOWN, 0);
                    g_App->CreateRenderTarget();
                }
                return 0;
            case WM_DESTROY:
                ::PostQuitMessage(0);
                return 0;
            }
        }
        return ::DefWindowProcW(hWnd, msg, wParam, lParam);
    }
}