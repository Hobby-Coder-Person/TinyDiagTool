#pragma once
#include "../ProcessModel.h"
#include "../ProcessDebugger.h"
#include "imgui.h"
#include <unordered_map>
#include <unordered_set>
#include <functional>
#include <string>
#include <future>

namespace Features::ProcessTool::Views {
    class ProcessTableView {
    private:
        ProcessModel& m_model;
        ProcessDebugger& m_debugger;

        // Filters & State
        ImGuiTextFilter m_filter;
        bool m_showFlatView = false;

        // [NEW] Toggle for Command Line Tooltip
        bool m_showCmdLineHover = true;

        DWORD m_selectedPid = 0;
        std::string m_selectedName;

        // Kill Popup State
        DWORD m_pidToKillCandidate = 0;
        bool m_openKillPopup = false;

        // Global Handle Search State
        bool m_showHandleSearch = false;
        char m_handleSearchQuery[256] = { 0 };
        std::vector<HandleInfo> m_globalSearchResults;
        std::future<std::vector<HandleInfo>> m_futureGlobalSearch;
        std::atomic<bool> m_searchingGlobalHandles{ false };

        bool m_isAdmin = false;
        void* m_hwnd = nullptr;

    public:
        ProcessTableView(ProcessModel& model, ProcessDebugger& debugger);
        void SetAdminStatus(bool isAdmin) { m_isAdmin = isAdmin; }
        void SetWindowHandle(void* hwnd) { m_hwnd = hwnd; }

        DWORD Draw(bool& autoRefresh, bool showAdminWarning);

    private:
        void DrawToolbar(bool& autoRefresh);
        void DrawHandleSearchWindow();
        void SetupTableColumns(const GlobalStats& stats);
        void DrawTreeHierarchy(const std::vector<Scanners::ProcessInfo>& data, DWORD& debugPid);
        double CalculateBranchCpu(const Scanners::ProcessInfo* p, const std::unordered_map<DWORD, std::vector<const Scanners::ProcessInfo*>>& childrenMap, std::unordered_map<DWORD, double>& memo);
        bool DrawRow(const Scanners::ProcessInfo* p, bool isTree, bool hasChildren, double overrideCpu, DWORD& debugPid);
        void HandleKillPopup();

        std::string PromptSaveFile(const char* filter, const char* defaultExt);
    };
}