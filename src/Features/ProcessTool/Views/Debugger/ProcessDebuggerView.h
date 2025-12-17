#pragma once
#include "IDebuggerTab.h"
#include "../../ProcessDebugger.h"
#include <vector>
#include <memory>
#include <string>

namespace Features::ProcessTool::Views::Debugger {
    class ProcessDebuggerView {
    private:
        std::vector<std::unique_ptr<IDebuggerTab>> m_tabs;
        ProcessDebugger& m_debugger; // Reference to shared logic
        DWORD m_selectedPid = 0;
        std::string m_selectedName;
        bool m_isOpen = false;

    public:
        ProcessDebuggerView(ProcessDebugger& debugger);
        void Open(DWORD pid, const std::string& name);
        void Close();
        void Draw();
        bool IsOpen() const { return m_isOpen; }
    };
}