#pragma once
#include "IDebuggerTab.h"
#include <vector>
#include <future>
#include <atomic>

namespace Features::ProcessTool::Views::Debugger {
    class NetworkTab : public IDebuggerTab {
    private:
        DWORD m_pid = 0;
        std::vector<NetworkConnectionInfo> m_debugNet;
        std::future<std::vector<NetworkConnectionInfo>> m_futureNet;
        std::atomic<bool> m_loadingNet{ false };

        // [FIX] Track if we have performed the first scan to prevent infinite loops
        bool m_initialLoadDone = false;

    public:
        std::string GetTitle() const override { return "Network"; }
        void OnOpen(DWORD pid) override;
        void Draw(ProcessDebugger& debugger) override;
        void Cleanup() override;
    private:
        void Refresh(ProcessDebugger& debugger);
    };
}