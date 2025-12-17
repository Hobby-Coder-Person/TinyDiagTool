#pragma once
#include "IDebuggerTab.h"
#include "imgui.h"

namespace Features::ProcessTool::Views::Debugger {
    class HandlesTab : public IDebuggerTab {
    private:
        DWORD m_pid = 0;
        ImGuiTextFilter m_handleFilter; // Renamed from m_filter to match cpp
        std::vector<HandleInfo> m_debugHandles; // Renamed to match cpp
        std::future<std::vector<HandleInfo>> m_futureHandles;
        std::atomic<bool> m_loadingHandles{ false };

    public:
        std::string GetTitle() const override { return "Handles"; }
        void OnOpen(DWORD pid) override;
        void Draw(ProcessDebugger& debugger) override;
        void Cleanup() override;

    private:
        void Refresh(ProcessDebugger& debugger);
        void CopyToClipboard(const std::string& data);
    };
}