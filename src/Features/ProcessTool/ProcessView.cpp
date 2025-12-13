#include <vector>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <functional>
#include <algorithm>

#include "../../Engine/Framework/IDiagnosticTool.h"
#include "../../Engine/Framework/ToolRegistry.h"
#include "../../Win32/Security.h"
#include "ProcessModel.h"
#include "ProcessDebugger.h"
#include "imgui.h"

using namespace Engine::Framework;
using namespace Features::ProcessTool;

class ProcessToolImpl : public IDiagnosticTool {
private:
    ProcessModel m_model;
    ProcessDebugger m_debugger;
    ImGuiTextFilter m_filter;

    bool m_autoRefresh = true;
    bool m_showFlatView = false;
    float m_refreshTimer = 0.0f;
    bool m_isAdmin = false; // Cache admin status

    // Debugger / Inspector State
    bool m_showDebugger = false;
    DWORD m_selectedPid = 0;
    std::string m_selectedName;
    std::vector<std::string> m_debugModules;
    std::vector<WindowInfo> m_debugWindows;
    std::vector<HandleInfo> m_debugHandles;

    // Popups
    DWORD m_pidToKillCandidate = 0;
    bool m_openKillPopup = false;

    AppContext* m_context = nullptr;

public:
    ProcessToolImpl() {
        m_model.Refresh();
        m_isAdmin = Win32::Security::IsRunAsAdmin();
    }

    void Init(AppContext* ctx) override {
        m_context = ctx;
    }

    std::string GetName() const override { return "Process Explorer"; }
    ToolCategory GetCategory() const override { return ToolCategory::Views; }

    void Draw() override {
        // --- Admin Warning Banner ---
        if (!m_isAdmin) {
            ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(1, 0, 0, 1));
            // Height 30 to fit the button, NoScrollbar to keep it clean
            if (ImGui::BeginChild("AdminWarn", ImVec2(0, 32), true, ImGuiWindowFlags_NoScrollbar)) {
                ImGui::AlignTextToFramePadding();
                ImGui::TextColored(ImVec4(1, 0.5f, 0.5f, 1), "WARNING: Running without Administrator privileges. Some processes may be hidden or unkillable.");
                ImGui::SameLine();
                // Right align the button
                float buttonWidth = 130.0f;
                ImGui::SameLine(ImGui::GetWindowWidth() - buttonWidth - 10);
                if (ImGui::Button("Restart as Admin", ImVec2(buttonWidth, 0))) {
                    Win32::Security::RestartAsAdmin(NULL);
                }
            }
            ImGui::EndChild();
            ImGui::PopStyleColor();
        }

        HandleKillPopup();

        if (m_showDebugger) {
            DrawDebugger();
        }
        else {
            DrawProcessTable();
        }
    }

private:
    void DrawProcessTable() {
        DrawToolbar();

        GlobalStats stats = m_model.GetGlobalStats();
        ImGuiTableFlags flags = ImGuiTableFlags_RowBg | ImGuiTableFlags_Borders |
            ImGuiTableFlags_ScrollY | ImGuiTableFlags_Resizable |
            ImGuiTableFlags_Sortable | ImGuiTableFlags_Reorderable;

        if (ImGui::BeginTable("ProcTable", 7, flags)) {
            SetupTableColumns(stats);

            if (ImGuiTableSortSpecs* sorts = ImGui::TableGetSortSpecs()) {
                if (sorts->SpecsDirty) {
                    m_model.Sort((SortColumn)sorts->Specs->ColumnUserID, sorts->Specs->SortDirection == ImGuiSortDirection_Ascending);
                    sorts->SpecsDirty = false;
                }
            }

            const auto& data = m_model.GetData();
            bool flat = m_showFlatView || m_filter.IsActive();

            if (flat) {
                for (const auto& p : data) {
                    if (m_filter.PassFilter(p.name.c_str())) DrawRow(&p, false);
                }
            }
            else {
                DrawTreeHierarchy(data);
            }
            ImGui::EndTable();
        }
    }

    void DrawToolbar() {
        if (ImGui::Button("Refresh") || (m_autoRefresh && CheckAutoRefresh())) {
            m_model.Refresh();
        }
        ImGui::SameLine();
        ImGui::Checkbox("Auto (1s)", &m_autoRefresh);
        ImGui::SameLine();
        ImGui::Checkbox("Flat View", &m_showFlatView);
        ImGui::SameLine();
        m_filter.Draw("Search", 150);

        // Removed the old [Non-Admin] text here since we have the banner now.

        ImGui::Separator();
    }

    void SetupTableColumns(const GlobalStats& stats) {
        ImGui::TableSetupColumn("PID", ImGuiTableColumnFlags_WidthFixed, 60.0f, (int)SortColumn::PID);
        ImGui::TableSetupColumn("Name", ImGuiTableColumnFlags_WidthStretch | ImGuiTableColumnFlags_DefaultSort, 0.0f, (int)SortColumn::Name);

        char cpuHeader[64];
        snprintf(cpuHeader, 64, "CPU (%.0f%%)###CPU", stats.cpuUsagePercent);
        ImGui::TableSetupColumn(cpuHeader, ImGuiTableColumnFlags_WidthFixed, 80.0f, (int)SortColumn::CPU);

        char memHeader[64];
        snprintf(memHeader, 64, "Mem (%.1f GB)###MEM", stats.usedMemory / (1024.0 * 1024.0 * 1024.0));
        ImGui::TableSetupColumn(memHeader, ImGuiTableColumnFlags_WidthFixed, 120.0f, (int)SortColumn::Memory);

        ImGui::TableSetupColumn("Threads", ImGuiTableColumnFlags_WidthFixed, 60.0f, (int)SortColumn::Threads);
        ImGui::TableSetupColumn("PPID", ImGuiTableColumnFlags_WidthFixed, 60.0f, (int)SortColumn::ParentPID);
        ImGui::TableSetupColumn("Pri", ImGuiTableColumnFlags_WidthFixed, 40.0f, (int)SortColumn::Priority);
        ImGui::TableHeadersRow();
    }

    void DrawTreeHierarchy(const std::vector<ProcessInfo>& data) {
        std::unordered_map<DWORD, std::vector<const ProcessInfo*>> children;
        std::vector<const ProcessInfo*> roots;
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

        std::function<void(const ProcessInfo*)> RenderNode = [&](const ProcessInfo* p) {
            bool hasKids = !children[p->pid].empty();
            bool open = DrawRow(p, true, hasKids);
            if (open && hasKids) {
                for (auto* child : children[p->pid]) RenderNode(child);
                ImGui::TreePop();
            }
            };

        for (auto* root : roots) RenderNode(root);
    }

    bool DrawRow(const ProcessInfo* p, bool isTree, bool hasChildren = false) {
        ImGui::PushID(p->pid);
        ImGui::TableNextRow();

        ImGui::TableSetColumnIndex(0);
        ImGui::Text("%d", p->pid);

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

        if (ImGui::BeginPopupContextItem()) {
            if (ImGui::MenuItem("Inspect")) SwitchToDebugger(p->pid, p->name);

            // Disable Kill if not admin for protected processes, though we can't easily check 'protected' here efficiently without opening it.
            // We'll leave it open but the Kill action itself will fail gracefully in the model.
            if (ImGui::MenuItem("Kill")) { m_pidToKillCandidate = p->pid; m_openKillPopup = true; }
            ImGui::EndPopup();
        }

        ImGui::TableSetColumnIndex(2);
        if (p->cpuPercent > 0.1) ImGui::Text("%.1f %%", p->cpuPercent);
        else ImGui::TextDisabled("-");

        ImGui::TableSetColumnIndex(3);
        ImGui::Text("%.1f MB", p->memoryUsageBytes / (1024.0 * 1024.0));

        ImGui::TableSetColumnIndex(4); ImGui::Text("%d", p->threadCount);
        ImGui::TableSetColumnIndex(5); ImGui::Text("%d", p->parentPid);
        ImGui::TableSetColumnIndex(6); ImGui::Text("%d", p->priority);

        ImGui::PopID();
        return open;
    }

    void DrawDebugger() {
        if (ImGui::Button("Back")) { m_showDebugger = false; }
        ImGui::SameLine(); ImGui::Text("Inspecting: %s (%d)", m_selectedName.c_str(), m_selectedPid);

        ImGui::Separator();

        if (ImGui::BeginTabBar("DbgTabs")) {
            // --- Modules Tab ---
            if (ImGui::BeginTabItem("Modules")) {
                if (ImGui::Button("Refresh")) m_debugModules = m_debugger.GetModules(m_selectedPid);
                if (ImGui::BeginChild("ModList", ImVec2(0, 0), true)) {
                    for (auto& m : m_debugModules) ImGui::TextUnformatted(m.c_str());
                }
                ImGui::EndChild();
                ImGui::EndTabItem();
            }

            // --- Handles Tab ---
            if (ImGui::BeginTabItem("Handles")) {
                if (ImGui::Button("Refresh")) m_debugHandles = m_debugger.GetHandles(m_selectedPid);
                if (ImGui::BeginTable("HndTbl", 3, ImGuiTableFlags_Borders | ImGuiTableFlags_Resizable | ImGuiTableFlags_ScrollY)) {
                    ImGui::TableSetupColumn("Value"); ImGui::TableSetupColumn("Type"); ImGui::TableSetupColumn("Name");
                    ImGui::TableHeadersRow();
                    for (auto& h : m_debugHandles) {
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0); ImGui::Text("0x%X", h.value);
                        ImGui::TableSetColumnIndex(1); ImGui::Text("%s", h.type.c_str());
                        ImGui::TableSetColumnIndex(2); ImGui::Text("%s", h.name.c_str());
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            // --- Windows Tab ---
            if (ImGui::BeginTabItem("Windows")) {
                if (ImGui::Button("Refresh")) m_debugWindows = ProcessDebugger::GetWindows(m_selectedPid);
                ImGui::SameLine(); ImGui::TextDisabled("Controls allow editing remote windows.");

                ImGui::Separator();

                if (ImGui::BeginChild("WinList", ImVec2(0, 0), true)) {
                    for (size_t i = 0; i < m_debugWindows.size(); i++) {
                        auto& win = m_debugWindows[i];
                        char label[128]; snprintf(label, 128, "[0x%p] %s###win%zu", win.hwnd, win.title.empty() ? "<No Title>" : win.title.c_str(), i);

                        if (ImGui::TreeNode(label)) {
                            RECT rc; ::GetWindowRect(win.hwnd, &rc);
                            int pos[2] = { (int)rc.left, (int)rc.top };
                            int size[2] = { (int)(rc.right - rc.left), (int)(rc.bottom - rc.top) };

                            ImGui::Text("Geometry:");
                            if (ImGui::DragInt2("Pos", pos)) ProcessDebugger::SetWindowRect(win.hwnd, pos[0], pos[1], size[0], size[1]);
                            if (ImGui::DragInt2("Size", size)) ProcessDebugger::SetWindowRect(win.hwnd, pos[0], pos[1], size[0], size[1]);

                            ImGui::Separator();
                            if (ImGui::Button("Show")) ProcessDebugger::SetWindowState(win.hwnd, SW_SHOW); ImGui::SameLine();
                            if (ImGui::Button("Hide")) ProcessDebugger::SetWindowState(win.hwnd, SW_HIDE); ImGui::SameLine();
                            if (ImGui::Button("Max")) ProcessDebugger::SetWindowState(win.hwnd, SW_MAXIMIZE); ImGui::SameLine();
                            if (ImGui::Button("Min")) ProcessDebugger::SetWindowState(win.hwnd, SW_MINIMIZE);

                            ImGui::Separator();
                            LONG_PTR ex = ::GetWindowLongPtrW(win.hwnd, GWL_EXSTYLE);
                            bool top = (ex & WS_EX_TOPMOST) != 0;
                            if (ImGui::Checkbox("Always On Top", &top)) ProcessDebugger::SetAlwaysOnTop(win.hwnd, top);

                            ImGui::TreePop();
                        }
                    }
                }
                ImGui::EndChild();
                ImGui::EndTabItem();
            }

            ImGui::EndTabBar();
        }
    }

    void SwitchToDebugger(DWORD pid, const std::string& name) {
        m_selectedPid = pid;
        m_selectedName = name;
        m_showDebugger = true;
        // Pre-fetch
        m_debugModules = m_debugger.GetModules(pid);
        m_debugWindows = ProcessDebugger::GetWindows(pid);
    }

    void HandleKillPopup() {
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

    bool CheckAutoRefresh() {
        m_refreshTimer += ImGui::GetIO().DeltaTime;
        if (m_refreshTimer > 1.0f) { m_refreshTimer = 0.0f; return true; }
        return false;
    }
};

namespace Features::ProcessTool {
    std::unique_ptr<IDiagnosticTool> CreateProcessTool() {
        return std::make_unique<ProcessToolImpl>();
    }
}