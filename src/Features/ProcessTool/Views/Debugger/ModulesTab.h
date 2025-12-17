#pragma once
#include "IDebuggerTab.h"
#include "imgui.h"

namespace Features::ProcessTool::Views::Debugger {
    class ModulesTab : public IDebuggerTab {
    private:
        DWORD m_pid = 0;
        ImGuiTextFilter m_moduleFilter;
        std::vector<std::string> m_debugModules;
        std::future<std::vector<std::string>> m_futureModules;
        std::atomic<bool> m_loadingModules{ false };

    public:
        std::string GetTitle() const override { return "Modules"; }
        void OnOpen(DWORD pid) override;
        void Draw(ProcessDebugger& debugger) override;
        void Cleanup() override;

    private:
        void Refresh(ProcessDebugger& debugger);
        void CopyToClipboard(const std::string& data);
    };
}