#include "ProcessTableView.h"
#include <shellapi.h>
#include <commdlg.h>
#pragma comment(lib, "comdlg32.lib")

namespace Features::ProcessTool::Views {

    ProcessTableView::ProcessTableView(ProcessModel& model, ProcessDebugger& debugger)
        : m_model(model), m_debugger(debugger) {
    }

    std::string ProcessTableView::PromptSaveFile(const char* filter, const char* defaultExt) {
        OPENFILENAMEA ofn;
        char szFile[260] = { 0 };
        ZeroMemory(&ofn, sizeof(ofn));
        ofn.lStructSize = sizeof(ofn);
        ofn.hwndOwner = (HWND)m_hwnd;
        ofn.lpstrFile = szFile;
        ofn.nMaxFile = sizeof(szFile);
        ofn.lpstrFilter = filter;
        ofn.nFilterIndex = 1;
        ofn.lpstrDefExt = defaultExt;
        ofn.Flags = OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;
        if (::GetSaveFileNameA(&ofn) == TRUE) return std::string(szFile);
        return std::string();
    }

    DWORD ProcessTableView::Draw(bool& autoRefresh, bool showAdminWarning) {
        if (showAdminWarning && !m_isAdmin) {
            ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(1, 0, 0, 1));
            if (ImGui::BeginChild("AdminWarn", ImVec2(0, 32), true, ImGuiWindowFlags_NoScrollbar)) {
                ImGui::AlignTextToFramePadding();
                ImGui::TextColored(ImVec4(1, 0.5f, 0.5f, 1), "WARNING: Running without Administrator privileges.");
            }

            ImGui::EndChild();
            ImGui::PopStyleColor();
        }

        HandleKillPopup();
        if (m_showHandleSearch) DrawHandleSearchWindow();

        DrawToolbar(autoRefresh);

        GlobalStats stats = m_model.GetGlobalStats();
        ImGuiTableFlags flags = ImGuiTableFlags_RowBg | ImGuiTableFlags_Borders |
            ImGuiTableFlags_ScrollY | ImGuiTableFlags_Resizable |
            ImGuiTableFlags_Sortable | ImGuiTableFlags_Reorderable;

        DWORD pidToDebug = 0;

        if (ImGui::BeginTable("ProcTable", 11, flags)) {
            SetupTableColumns(stats);

            if (ImGuiTableSortSpecs* sorts = ImGui::TableGetSortSpecs()) {
                if (sorts->SpecsDirty) {
                    m_model.Sort((SortColumn)sorts->Specs->ColumnUserID, sorts->Specs->SortDirection == ImGuiSortDirection_Ascending);
                    sorts->SpecsDirty = false;
                }
            }

            const auto& data = m_model.GetData();
            bool useFlatView = m_showFlatView || m_filter.IsActive();

            if (useFlatView) {
                for (const auto& p : data) {
                    if (m_filter.PassFilter(p.name.c_str())) DrawRow(&p, false, false, -1.0, pidToDebug);
                }
            }
            else {
                DrawTreeHierarchy(data, pidToDebug);
            }
            ImGui::EndTable();
        }

        if (pidToDebug != 0) {
            m_selectedPid = pidToDebug;
            for (const auto& p : m_model.GetData()) { if (p.pid == pidToDebug) { m_selectedName = p.name; break; } }
        }
        return pidToDebug;
    }

    void ProcessTableView::DrawToolbar(bool& autoRefresh) {
        if (ImGui::Button("Refresh")) { m_model.Refresh(); }
        ImGui::SameLine();
        ImGui::Checkbox("Auto (1s)", &autoRefresh);
        ImGui::SameLine();
        ImGui::Checkbox("Flat View", &m_showFlatView);
        ImGui::SameLine();

        // [NEW] Checkbox for Command Line Hover
        ImGui::Checkbox("Show CmdLine", &m_showCmdLineHover);
        if (ImGui::IsItemHovered()) ImGui::SetTooltip("Show Command Line arguments when hovering over a process name.");
        ImGui::SameLine();

        if (ImGui::Button("Find Handle")) { m_showHandleSearch = true; }
        ImGui::SameLine();
        m_filter.Draw("Search Process", 150);
        ImGui::Separator();
    }

    void ProcessTableView::SetupTableColumns(const GlobalStats& stats) {
        ImGui::TableSetupColumn("PID", ImGuiTableColumnFlags_WidthFixed, 60.0f, (int)SortColumn::PID);
        ImGui::TableSetupColumn("Name", ImGuiTableColumnFlags_WidthStretch | ImGuiTableColumnFlags_DefaultSort, 0.0f, (int)SortColumn::Name);
        ImGui::TableSetupColumn("User", ImGuiTableColumnFlags_WidthFixed, 100.0f, (int)SortColumn::User);

        char cpuHeader[64];
        snprintf(cpuHeader, 64, "CPU (%.0f%%)###CPU", stats.cpuUsagePercent);
        ImGui::TableSetupColumn(cpuHeader, ImGuiTableColumnFlags_WidthFixed, 80.0f, (int)SortColumn::CPU);

        char memHeader[64];
        snprintf(memHeader, 64, "Mem (%.1f GB)###MEM", stats.usedMemory / (1024.0 * 1024.0 * 1024.0));
        ImGui::TableSetupColumn(memHeader, ImGuiTableColumnFlags_WidthFixed, 100.0f, (int)SortColumn::Memory);

        ImGui::TableSetupColumn("Disk R", ImGuiTableColumnFlags_WidthFixed, 70.0f, (int)SortColumn::DiskRead);
        ImGui::TableSetupColumn("Disk W", ImGuiTableColumnFlags_WidthFixed, 70.0f, (int)SortColumn::DiskWrite);
        ImGui::TableSetupColumn("TCP #", ImGuiTableColumnFlags_WidthFixed, 50.0f, (int)SortColumn::Network);
        ImGui::TableSetupColumn("Threads", ImGuiTableColumnFlags_WidthFixed, 60.0f, (int)SortColumn::Threads);
        ImGui::TableSetupColumn("PPID", ImGuiTableColumnFlags_WidthFixed, 60.0f, (int)SortColumn::ParentPID);
        ImGui::TableSetupColumn("Pri", ImGuiTableColumnFlags_WidthFixed, 40.0f, (int)SortColumn::Priority);
        ImGui::TableHeadersRow();
    }

    void ProcessTableView::DrawTreeHierarchy(const std::vector<Scanners::ProcessInfo>& data, DWORD& debugPid) {
        std::unordered_map<DWORD, std::vector<const Scanners::ProcessInfo*>> children;
        std::vector<const Scanners::ProcessInfo*> roots;
        std::unordered_set<DWORD> pids;
        for (const auto& p : data) pids.insert(p.pid);

        for (const auto& p : data) {
            if (p.parentPid != 0 && pids.count(p.parentPid)) {
                children[p.parentPid].push_back(&p);
            }
            else {
                roots.push_back(&p);
            }
        }

        std::unordered_map<DWORD, double> cpuCache;
        std::function<void(const Scanners::ProcessInfo*)> RenderNode = [&](const Scanners::ProcessInfo* p) {
            bool hasKids = !children[p->pid].empty();
            double branchCpu = CalculateBranchCpu(p, children, cpuCache);
            bool open = DrawRow(p, true, hasKids, branchCpu, debugPid);
            if (open && hasKids) {
                for (auto* child : children[p->pid]) RenderNode(child);
                ImGui::TreePop();
            }
            };
        for (auto* root : roots) RenderNode(root);
    }

    double ProcessTableView::CalculateBranchCpu(const Scanners::ProcessInfo* p, const std::unordered_map<DWORD, std::vector<const Scanners::ProcessInfo*>>& childrenMap, std::unordered_map<DWORD, double>& memo) {
        if (memo.count(p->pid)) return memo[p->pid];
        double total = p->cpuPercent;
        auto it = childrenMap.find(p->pid);
        if (it != childrenMap.end()) {
            for (const auto* child : it->second) total += CalculateBranchCpu(child, childrenMap, memo);
        }
        return memo[p->pid] = total;
    }

    bool ProcessTableView::DrawRow(const Scanners::ProcessInfo* p, bool isTree, bool hasChildren, double overrideCpu, DWORD& debugPid) {
        ImGui::PushID(p->pid);
        ImGui::TableNextRow();
        ImGui::TableSetColumnIndex(0); ImGui::Text("%d", p->pid);

        ImGui::TableSetColumnIndex(1);
        bool open = false;
        bool selected = (m_selectedPid == p->pid);

        if (isTree) {
            ImGuiTreeNodeFlags flags = ImGuiTreeNodeFlags_OpenOnArrow | ImGuiTreeNodeFlags_SpanAllColumns;
            if (selected) flags |= ImGuiTreeNodeFlags_Selected;
            if (!hasChildren) flags |= ImGuiTreeNodeFlags_Leaf | ImGuiTreeNodeFlags_NoTreePushOnOpen;
            open = ImGui::TreeNodeEx((void*)(intptr_t)p->pid, flags, "%s", p->name.c_str());
            if (ImGui::IsItemClicked()) { m_selectedPid = p->pid; m_selectedName = p->name; }
        }
        else {
            if (ImGui::Selectable(p->name.c_str(), selected, ImGuiSelectableFlags_SpanAllColumns)) {
                m_selectedPid = p->pid; m_selectedName = p->name;
            }
            open = true;
        }

        // [NEW] Use the flag to determine if the tooltip should be shown
        if (m_showCmdLineHover && ImGui::IsItemHovered() && !p->commandLine.empty()) {
            ImGui::BeginTooltip();
            ImGui::Text("Command Line:");
            ImGui::Separator();
            ImGui::PushTextWrapPos(550.0f);
            ImGui::TextUnformatted(p->commandLine.c_str());
            ImGui::PopTextWrapPos();
            ImGui::EndTooltip();
        }

        if (ImGui::BeginPopupContextItem()) {
            if (ImGui::MenuItem("Inspect / Debug")) { debugPid = p->pid; }
            ImGui::Separator();

            if (ImGui::MenuItem("Open File Location", nullptr, false, !p->fullPath.empty())) {
                std::string param = "/select,\"" + p->fullPath + "\"";
                ShellExecuteA(NULL, "open", "explorer.exe", param.c_str(), NULL, SW_SHOW);
            }
            if (ImGui::MenuItem("Search Online")) {
                std::string url = "https://www.google.com/search?q=" + p->name + "+process";
                ShellExecuteA(NULL, "open", "explorer.exe", url.c_str(), NULL, SW_SHOW);
            }

            ImGui::Separator();
            if (ImGui::BeginMenu("Priority", m_isAdmin)) {
                if (ImGui::MenuItem("Realtime")) m_debugger.SetPriority(p->pid, REALTIME_PRIORITY_CLASS);
                if (ImGui::MenuItem("High")) m_debugger.SetPriority(p->pid, HIGH_PRIORITY_CLASS);
                if (ImGui::MenuItem("Above Normal")) m_debugger.SetPriority(p->pid, ABOVE_NORMAL_PRIORITY_CLASS);
                if (ImGui::MenuItem("Normal")) m_debugger.SetPriority(p->pid, NORMAL_PRIORITY_CLASS);
                if (ImGui::MenuItem("Below Normal")) m_debugger.SetPriority(p->pid, BELOW_NORMAL_PRIORITY_CLASS);
                if (ImGui::MenuItem("Low (Idle)")) m_debugger.SetPriority(p->pid, IDLE_PRIORITY_CLASS);
                ImGui::EndMenu();
            }

            if (ImGui::BeginMenu("Affinity", m_isAdmin)) {
                if (ImGui::MenuItem("All Processors")) m_debugger.SetAffinity(p->pid, (DWORD_PTR)-1);
                if (ImGui::MenuItem("CPU 0 Only")) m_debugger.SetAffinity(p->pid, 1);
                ImGui::EndMenu();
            }

            ImGui::Separator();
            if (ImGui::MenuItem("Suspend (Freeze)")) m_debugger.SetProcessFrozen(p->pid, true);
            if (ImGui::MenuItem("Resume (Thaw)")) m_debugger.SetProcessFrozen(p->pid, false);
            ImGui::Separator();

            if (ImGui::BeginMenu("Create Dump", m_isAdmin)) {
                if (ImGui::MenuItem("Mini Dump")) {
                    std::string path = PromptSaveFile("Mini Dump (*.dmp)\0*.dmp\0", "dmp");
                    if (!path.empty()) m_debugger.CreateDump(p->pid, path, false);
                }
                if (ImGui::MenuItem("Full Dump")) {
                    std::string path = PromptSaveFile("Full Dump (*.dmp)\0*.dmp\0", "dmp");
                    if (!path.empty()) m_debugger.CreateDump(p->pid, path, true);
                }
                ImGui::EndMenu();
            }

            if (ImGui::MenuItem("Kill")) { m_pidToKillCandidate = p->pid; m_openKillPopup = true; }
            ImGui::EndPopup();
        }

        ImGui::TableSetColumnIndex(2); ImGui::TextDisabled("%s", p->user.empty() ? "-" : p->user.c_str());
        ImGui::TableSetColumnIndex(3);
        double displayCpu = (overrideCpu >= 0.0) ? overrideCpu : p->cpuPercent;
        if (displayCpu > 0.1) ImGui::TextColored(ImVec4(1, 1, 1, 1), "%.1f %%", displayCpu); else ImGui::TextDisabled("-");
        ImGui::TableSetColumnIndex(4); ImGui::Text("%.1f MB", p->memoryUsageBytes / (1024.0 * 1024.0));
        ImGui::TableSetColumnIndex(5);
        if (p->diskReadRate > 0.01) ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "%.1f MB/s", p->diskReadRate); else ImGui::TextDisabled("-");
        ImGui::TableSetColumnIndex(6);
        if (p->diskWriteRate > 0.01) ImGui::TextColored(ImVec4(1.0f, 0.4f, 0.4f, 1.0f), "%.1f MB/s", p->diskWriteRate); else ImGui::TextDisabled("-");
        ImGui::TableSetColumnIndex(7);
        if (p->networkConnections > 0) { ImGui::TextColored(ImVec4(0.4f, 0.8f, 1.0f, 1.0f), "%d", p->networkConnections); if (ImGui::IsItemHovered()) ImGui::SetTooltip("Active TCP"); }
        else ImGui::TextDisabled("-");
        ImGui::TableSetColumnIndex(8); ImGui::Text("%d", p->threadCount);
        ImGui::TableSetColumnIndex(9); ImGui::Text("%d", p->parentPid);
        ImGui::TableSetColumnIndex(10); ImGui::Text("%d", p->priority);
        ImGui::PopID();
        return open;
    }

    void ProcessTableView::HandleKillPopup() {
        if (m_openKillPopup) ImGui::OpenPopup("Kill Process?");
        if (ImGui::BeginPopupModal("Kill Process?", NULL, ImGuiWindowFlags_AlwaysAutoResize)) {
            ImGui::Text("Terminate PID %d?", m_pidToKillCandidate);
            if (ImGui::Button("Yes")) {
                m_model.Kill(m_pidToKillCandidate);
                ImGui::CloseCurrentPopup();
                m_openKillPopup = false;
            }
            ImGui::SameLine();
            if (ImGui::Button("No")) { ImGui::CloseCurrentPopup(); m_openKillPopup = false; }
            ImGui::EndPopup();
        }
    }

    void ProcessTableView::DrawHandleSearchWindow() {
        ImGui::OpenPopup("Find Handle or DLL");
        if (ImGui::BeginPopupModal("Find Handle or DLL", &m_showHandleSearch, ImGuiWindowFlags_AlwaysAutoResize)) {
            ImGui::Text("Search for a file name, directory, or mutex locked by any process.");
            bool triggerSearch = ImGui::InputText("Query", m_handleSearchQuery, 256, ImGuiInputTextFlags_EnterReturnsTrue);
            ImGui::SameLine();
            if (ImGui::Button("Search") || triggerSearch) {
                if (strlen(m_handleSearchQuery) > 0) {
                    m_searchingGlobalHandles = true;
                    m_globalSearchResults.clear();
                    m_futureGlobalSearch = std::async(std::launch::async, [this]() {
                        return m_debugger.FindHandlesForResource(m_handleSearchQuery);
                        });
                }
            }

            ImGui::Separator();
            if (m_searchingGlobalHandles) {
                if (m_futureGlobalSearch.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
                    m_globalSearchResults = m_futureGlobalSearch.get();
                    m_searchingGlobalHandles = false;
                }
                else {
                    ImGui::TextDisabled("Searching system handles...");
                    ImGui::ProgressBar(-1.0f * (float)ImGui::GetTime(), ImVec2(400, 0), "Scanning...");
                }
            }

            if (ImGui::BeginChild("HandleResults", ImVec2(500, 300), true)) {
                if (ImGui::BeginTable("GResTable", 3, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg | ImGuiTableFlags_Resizable)) {
                    ImGui::TableSetupColumn("Process", ImGuiTableColumnFlags_WidthFixed, 150);
                    ImGui::TableSetupColumn("PID", ImGuiTableColumnFlags_WidthFixed, 50);
                    ImGui::TableSetupColumn("Resource Name", ImGuiTableColumnFlags_WidthStretch);
                    ImGui::TableHeadersRow();
                    for (const auto& res : m_globalSearchResults) {
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0); ImGui::Text("PID %d", res.pid);
                        ImGui::TableSetColumnIndex(1); ImGui::Text("%d", res.pid);
                        ImGui::TableSetColumnIndex(2); ImGui::Text("%s", res.name.c_str());
                    }
                    ImGui::EndTable();
                }
            }
            ImGui::EndChild();
            if (ImGui::Button("Close")) m_showHandleSearch = false;
            ImGui::EndPopup();
        }
    }
}