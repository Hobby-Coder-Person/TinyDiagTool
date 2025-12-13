#pragma once
#include <windows.h>
#include <d3d11.h>
#include <memory>
#include <string>
#include <vector>
#include "Framework/IDiagnosticTool.h"

namespace Engine {

    class Application {
    public:
        Application(const std::wstring& title, int width, int height);
        ~Application();

        void Run();
        static LRESULT WINAPI WndProc(HWND hWnd, UINT msg, WPARAM wParam, LPARAM lParam);

    private:
        bool InitializeWindow();
        bool InitializeGraphics();
        void InitializeGui();
        void Cleanup();

        void CreateRenderTarget();
        void CleanupRenderTarget();

        // FIX: Declaring these members so Application.cpp can implement them
        void RenderLayout(const std::vector<std::unique_ptr<Framework::IDiagnosticTool>>& tools, Framework::IDiagnosticTool*& activeTool);
        void DrawLogger();

    private:
        std::wstring m_title;
        int m_width;
        int m_height;
        HWND m_hwnd;
        WNDCLASSEXW m_wc;

        ID3D11Device* m_pd3dDevice = nullptr;
        ID3D11DeviceContext* m_pd3dDeviceContext = nullptr;
        IDXGISwapChain* m_pSwapChain = nullptr;
        ID3D11RenderTargetView* m_mainRenderTargetView = nullptr;
    };
}