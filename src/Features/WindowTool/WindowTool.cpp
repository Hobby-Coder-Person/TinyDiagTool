#include <vector>
#include <string>
#include <algorithm>
#include "../../Engine/Framework/IDiagnosticTool.h"
#include "../../Engine/Framework/ToolRegistry.h"
#include "WindowScanner.h"
#include "imgui.h"

using namespace Engine::Framework;
using namespace Features::WindowTool;

class WindowToolImpl : public IDiagnosticTool {
private:
    std::vector<WindowEntry> m_windows;
    ImGuiTextFilter m_filter;

    // View State
    bool m_showDebugger = false;
    HWND m_selectedHwnd = nullptr;
    WindowEntry m_selectedEntry;
    int m_editX = 0, m_editY = 0, m_editW = 0, m_editH = 0;

    // Editor Options
    bool m_showHidden = false;
    bool m_liveUpdate = true;

    // Multi-monitor cache
    struct MonitorRect { RECT rect; bool isPrimary; };
    std::vector<MonitorRect> m_monitors;
    RECT m_virtualBounds = { 0, 0, 0, 0 };

public:
    WindowToolImpl() { Refresh(); }

    std::string GetName() const override { return "Window Manager"; }
    ToolCategory GetCategory() const override { return ToolCategory::Tools; }

    void Draw() override {
        if (m_showDebugger) {
            DrawDebugger();
        }
        else {
            DrawWindowList();
        }
    }

private:
    void Refresh() {
        m_windows = WindowScanner::Scan();
        RefreshMonitors();
    }

    void DrawWindowList() {
        if (ImGui::Button("Refresh")) Refresh();
        ImGui::SameLine();
        ImGui::Checkbox("Show Hidden Windows", &m_showHidden);
        ImGui::SameLine();
        m_filter.Draw("Search", 200);
        ImGui::Separator();

        if (ImGui::BeginTable("WinTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_Resizable | ImGuiTableFlags_ScrollY | ImGuiTableFlags_RowBg)) {
            ImGui::TableSetupColumn("Title", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Process", ImGuiTableColumnFlags_WidthFixed, 150);
            ImGui::TableSetupColumn("PID", ImGuiTableColumnFlags_WidthFixed, 60);
            ImGui::TableSetupColumn("Visible", ImGuiTableColumnFlags_WidthFixed, 60);
            ImGui::TableHeadersRow();

            for (const auto& win : m_windows) {
                if (!m_showHidden && !win.isVisible) continue;
                if (!m_filter.PassFilter(win.title.c_str()) && !m_filter.PassFilter(win.processName.c_str())) continue;

                ImGui::PushID((void*)win.hwnd);
                ImGui::TableNextRow();

                ImGui::TableSetColumnIndex(0);
                if (ImGui::Selectable(win.title.empty() ? "<No Title>" : win.title.c_str(), false, ImGuiSelectableFlags_SpanAllColumns)) {
                    OpenDebugger(win);
                }

                ImGui::TableSetColumnIndex(1); ImGui::Text("%s", win.processName.c_str());
                ImGui::TableSetColumnIndex(2); ImGui::Text("%d", win.pid);
                ImGui::TableSetColumnIndex(3);
                if (win.isVisible) ImGui::TextColored(ImVec4(0, 1, 0, 1), "Yes");
                else ImGui::TextDisabled("No");

                ImGui::PopID();
            }
            ImGui::EndTable();
        }
    }

    void OpenDebugger(const WindowEntry& win) {
        m_selectedHwnd = win.hwnd;
        m_selectedEntry = win;
        m_editX = win.rect.left;
        m_editY = win.rect.top;
        m_editW = win.rect.right - win.rect.left;
        m_editH = win.rect.bottom - win.rect.top;
        m_showDebugger = true;
        WindowScanner::Flash(win.hwnd);
    }

    void DrawDebugger() {
        if (ImGui::Button("<- Back to List")) {
            m_showDebugger = false;
            Refresh();
        }
        ImGui::SameLine();
        ImGui::TextColored(ImVec4(0, 1, 1, 1), "Manipulating: %s", m_selectedEntry.title.c_str());
        ImGui::Separator();

        if (!::IsWindow(m_selectedHwnd)) {
            ImGui::TextColored(ImVec4(1, 0, 0, 1), "Window handle is no longer valid. It may have been closed.");
            return;
        }

        // --- 1. Canvas Editor ---
        ImGui::Checkbox("Live Update", &m_liveUpdate);
        ImGui::SameLine();
        ImGui::TextDisabled("(Applies to Canvas and Sliders)");
        ImGui::Text("Virtual Desktop Preview");
        DrawCanvas();

        ImGui::Spacing();
        ImGui::Separator();

        // --- 2. Controls Grid ---
        if (ImGui::BeginTable("CtrlLayout", 2)) {
            ImGui::TableNextRow();

            // Left Column: Geometry
            ImGui::TableSetColumnIndex(0);
            ImGui::TextDisabled("Geometry & Position");

            bool geomChanged = false;
            geomChanged |= ImGui::DragInt("X", &m_editX);
            geomChanged |= ImGui::DragInt("Y", &m_editY);
            geomChanged |= ImGui::DragInt("W", &m_editW);
            geomChanged |= ImGui::DragInt("H", &m_editH);

            if (geomChanged && m_liveUpdate) {
                WindowScanner::SetWindowRect(m_selectedHwnd, m_editX, m_editY, m_editW, m_editH);
            }

            if (ImGui::Button("Apply Geometry", ImVec2(-1, 0))) {
                WindowScanner::SetWindowRect(m_selectedHwnd, m_editX, m_editY, m_editW, m_editH);
            }

            if (ImGui::Button("Center on Current Screen", ImVec2(-1, 0))) {
                RECT currentRect = { m_editX, m_editY, m_editX + m_editW, m_editY + m_editH };
                HMONITOR hMon = ::MonitorFromRect(&currentRect, MONITOR_DEFAULTTONEAREST);
                MONITORINFO mi = { sizeof(mi) };
                if (::GetMonitorInfo(hMon, &mi)) {
                    int workW = mi.rcWork.right - mi.rcWork.left;
                    int workH = mi.rcWork.bottom - mi.rcWork.top;
                    m_editX = mi.rcWork.left + (workW - m_editW) / 2;
                    m_editY = mi.rcWork.top + (workH - m_editH) / 2;
                    WindowScanner::SetWindowRect(m_selectedHwnd, m_editX, m_editY, m_editW, m_editH);
                }
            }

            // Right Column: Style, State & Actions
            ImGui::TableSetColumnIndex(1);
            ImGui::TextDisabled("Window State");

            bool top = m_selectedEntry.isTopMost;
            if (ImGui::Checkbox("Always On Top", &top)) {
                m_selectedEntry.isTopMost = top;
                WindowScanner::SetTopMost(m_selectedHwnd, top);
            }

            // [NEW] Ghost Mode
            LONG_PTR exStyle = ::GetWindowLongPtr(m_selectedHwnd, GWL_EXSTYLE);
            bool isGhost = (exStyle & WS_EX_TRANSPARENT) != 0;
            if (ImGui::Checkbox("Ghost Mode (Click-Thru)", &isGhost)) {
                WindowScanner::SetGhostMode(m_selectedHwnd, isGhost);
            }
            if (ImGui::IsItemHovered()) ImGui::SetTooltip("Makes the window ignore mouse interaction.\nAllows you to click objects behind it.");

            int alpha = m_selectedEntry.opacity;
            if (ImGui::SliderInt("Opacity", &alpha, 20, 255)) {
                m_selectedEntry.opacity = alpha;
                WindowScanner::SetOpacity(m_selectedHwnd, alpha);
            }

            float halfW = (ImGui::GetContentRegionAvail().x - 10.0f) / 2.0f;
            if (ImGui::Button("Strip Borders", ImVec2(halfW, 0))) {
                WindowScanner::RemoveBorders(m_selectedHwnd);
            }
            ImGui::SameLine();
            if (ImGui::Button("Restore Borders", ImVec2(halfW, 0))) {
                WindowScanner::RestoreBorders(m_selectedHwnd);
            }

            ImGui::Spacing();
            ImGui::TextDisabled("Actions");

            float btnW = (ImGui::GetContentRegionAvail().x - 10.0f) / 3.0f;
            if (ImGui::Button("Show", ImVec2(btnW, 0))) WindowScanner::SetWindowState(m_selectedHwnd, SW_SHOW);
            ImGui::SameLine();
            if (ImGui::Button("Hide", ImVec2(btnW, 0))) WindowScanner::SetWindowState(m_selectedHwnd, SW_HIDE);
            ImGui::SameLine();
            if (ImGui::Button("Restore", ImVec2(btnW, 0))) WindowScanner::SetWindowState(m_selectedHwnd, SW_RESTORE);

            if (ImGui::Button("Minimize", ImVec2(btnW, 0))) WindowScanner::SetWindowState(m_selectedHwnd, SW_MINIMIZE);
            ImGui::SameLine();
            if (ImGui::Button("Maximize", ImVec2(btnW, 0))) WindowScanner::SetWindowState(m_selectedHwnd, SW_MAXIMIZE);
            ImGui::SameLine();

            ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.6f, 0.2f, 0.2f, 1));
            if (ImGui::Button("Close", ImVec2(btnW, 0))) {
                WindowScanner::Close(m_selectedHwnd);
                m_showDebugger = false;
                Refresh();
            }
            ImGui::PopStyleColor();

            ImGui::EndTable();
        }
    }

    void RefreshMonitors() {
        m_monitors.clear();
        m_virtualBounds = { 0,0,0,0 };
        ::EnumDisplayMonitors(nullptr, nullptr, [](HMONITOR hMon, HDC, LPRECT pRect, LPARAM pData) -> BOOL {
            auto* self = (WindowToolImpl*)pData;
            MONITORINFO mi = { sizeof(mi) };
            ::GetMonitorInfo(hMon, &mi);
            self->m_monitors.push_back({ *pRect, (bool)(mi.dwFlags & MONITORINFOF_PRIMARY) });

            RECT& b = self->m_virtualBounds;
            if (self->m_monitors.size() == 1) b = *pRect;
            else {
                b.left = (std::min)(b.left, pRect->left);
                b.top = (std::min)(b.top, pRect->top);
                b.right = (std::max)(b.right, pRect->right);
                b.bottom = (std::max)(b.bottom, pRect->bottom);
            }
            return TRUE;
            }, (LPARAM)this);
    }

    void DrawCanvas() {
        ImDrawList* draw_list = ImGui::GetWindowDrawList();
        ImVec2 p = ImGui::GetCursorScreenPos();
        float availW = ImGui::GetContentRegionAvail().x;

        float vW = (float)(m_virtualBounds.right - m_virtualBounds.left);
        float vH = (float)(m_virtualBounds.bottom - m_virtualBounds.top);
        if (vW <= 0) vW = 1920; if (vH <= 0) vH = 1080;

        float aspect = vH / vW;
        float canvasH = availW * aspect;

        if (canvasH > 350.0f) {
            canvasH = 350.0f;
            availW = canvasH / aspect;
        }

        float scale = availW / vW;

        draw_list->AddRectFilled(p, ImVec2(p.x + availW, p.y + canvasH), IM_COL32(30, 30, 30, 255));

        for (const auto& mon : m_monitors) {
            float mx = p.x + (mon.rect.left - m_virtualBounds.left) * scale;
            float my = p.y + (mon.rect.top - m_virtualBounds.top) * scale;
            float mw = (mon.rect.right - mon.rect.left) * scale;
            float mh = (mon.rect.bottom - mon.rect.top) * scale;

            draw_list->AddRectFilled(ImVec2(mx, my), ImVec2(mx + mw, my + mh), IM_COL32(40, 40, 45, 255));
            draw_list->AddRect(ImVec2(mx, my), ImVec2(mx + mw, my + mh), IM_COL32(100, 100, 100, 255));
            if (mon.isPrimary) draw_list->AddText(ImVec2(mx + 5, my + 5), IM_COL32(255, 255, 0, 255), "Primary");
        }

        draw_list->AddText(ImVec2(p.x + 5, p.y + canvasH - 20), IM_COL32(100, 100, 100, 255), "Virtual Desktop Space");

        float wx = p.x + (m_editX - m_virtualBounds.left) * scale;
        float wy = p.y + (m_editY - m_virtualBounds.top) * scale;
        float ww = m_editW * scale;
        float wh = m_editH * scale;

        ImVec2 rMin = ImVec2(wx, wy);
        ImVec2 rMax = ImVec2(wx + ww, wy + wh);

        draw_list->AddRectFilled(rMin, rMax, IM_COL32(0, 120, 215, 150));
        draw_list->AddRect(rMin, rMax, IM_COL32(0, 150, 255, 255));

        float handleSize = 10.0f;
        ImVec2 hMin = ImVec2(rMax.x - handleSize, rMax.y - handleSize);
        draw_list->AddRectFilled(hMin, rMax, IM_COL32(255, 255, 0, 200));

        ImGui::InvisibleButton("CanvasBtn", ImVec2(availW, canvasH));
        bool isActive = ImGui::IsItemActive();
        bool isHovered = ImGui::IsItemHovered();

        static int dragMode = 0;
        static ImVec2 lastMouse = ImVec2(0, 0);

        if (isActive) {
            ImVec2 mouse = ImGui::GetMousePos();
            if (ImGui::IsMouseClicked(ImGuiMouseButton_Left)) {
                if (mouse.x >= hMin.x && mouse.y >= hMin.y && mouse.x <= rMax.x && mouse.y <= rMax.y) dragMode = 2;
                else if (mouse.x >= rMin.x && mouse.y >= rMin.y && mouse.x <= rMax.x && mouse.y <= rMax.y) dragMode = 1;
                else dragMode = 0;
                lastMouse = mouse;
            }

            if (ImGui::IsMouseDragging(ImGuiMouseButton_Left, 0.0f) && dragMode != 0) {
                float dx = mouse.x - lastMouse.x;
                float dy = mouse.y - lastMouse.y;
                int sdx = (int)(dx / scale);
                int sdy = (int)(dy / scale);

                if (dragMode == 1) {
                    m_editX += sdx;
                    m_editY += sdy;
                }
                else if (dragMode == 2) {
                    m_editW += sdx;
                    m_editH += sdy;
                    if (m_editW < 10) m_editW = 10;
                    if (m_editH < 10) m_editH = 10;
                }
                lastMouse = mouse;

                if (m_liveUpdate && ::IsWindow(m_selectedHwnd)) {
                    WindowScanner::SetWindowRect(m_selectedHwnd, m_editX, m_editY, m_editW, m_editH);
                }
            }
        }
        else {
            dragMode = 0;
        }

        if (isHovered && dragMode == 0) {
            ImVec2 mouse = ImGui::GetMousePos();
            if (mouse.x >= hMin.x && mouse.y >= hMin.y && mouse.x <= rMax.x && mouse.y <= rMax.y)
                ImGui::SetTooltip("Resize");
            else if (mouse.x >= rMin.x && mouse.y >= rMin.y && mouse.x <= rMax.x && mouse.y <= rMax.y)
                ImGui::SetTooltip("Drag to Move");
        }
    }
};

namespace Features::WindowTool {
    std::unique_ptr<IDiagnosticTool> CreateWindowTool() {
        return std::make_unique<WindowToolImpl>();
    }
}