#include "HandlesTab.h"
#include <sstream>

namespace Features::ProcessTool::Views::Debugger {

    void HandlesTab::OnOpen(DWORD pid) {
        m_pid = pid;
        m_debugHandles.clear();
        m_loadingHandles = false;
        // Trigger auto refresh on open is handled in Draw if needed, or we can trigger here
        // But we need the debugger instance. We'll set flag to load in Draw.
        m_debugHandles.clear();
    }

    void HandlesTab::Cleanup() {
        m_debugHandles.clear();
        m_debugHandles.shrink_to_fit();
    }

    void HandlesTab::Refresh(ProcessDebugger& debugger) {
        if (!m_loadingHandles) {
            m_loadingHandles = true;
            m_futureHandles = std::async(std::launch::async, [&debugger, pid = m_pid]() {
                return debugger.GetHandles(pid);
                });
        }
    }

    void HandlesTab::Draw(ProcessDebugger& debugger) {
        // Initial load check
        if (m_debugHandles.empty() && !m_loadingHandles && m_futureHandles.valid() == false) {
            Refresh(debugger);
        }

        if (m_loadingHandles && m_futureHandles.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
            m_debugHandles = m_futureHandles.get();
            m_loadingHandles = false;
        }

        if (m_loadingHandles) {
            ImGui::TextColored(ImVec4(1, 0.8f, 0, 1), "Scanning handles...");
            ImGui::ProgressBar(-1.0f * (float)ImGui::GetTime(), ImVec2(-1, 0), "Scanning...");
            return;
        }

        if (ImGui::Button("Refresh")) Refresh(debugger);
        ImGui::SameLine();
        if (ImGui::Button("Copy List")) {
            std::stringstream ss;
            ss << "Value\tType\tName\n";
            for (const auto& h : m_debugHandles) {
                if (m_handleFilter.PassFilter(h.name.c_str())) {
                    ss << "0x" << std::hex << h.value << "\t" << h.type << "\t" << h.name << "\n";
                }
            }
            CopyToClipboard(ss.str());
        }
        ImGui::SameLine();
        m_handleFilter.Draw("Filter Handles", 200);

        if (ImGui::BeginTable("HndTbl", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_Resizable | ImGuiTableFlags_ScrollY | ImGuiTableFlags_RowBg)) {
            ImGui::TableSetupColumn("Value", ImGuiTableColumnFlags_WidthFixed, 80);
            ImGui::TableSetupColumn("Type", ImGuiTableColumnFlags_WidthFixed, 120);
            ImGui::TableSetupColumn("Name", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Action", ImGuiTableColumnFlags_WidthFixed, 60);
            ImGui::TableHeadersRow();

            for (const auto& h : m_debugHandles) {
                if (!m_handleFilter.PassFilter(h.name.c_str()) && !m_handleFilter.PassFilter(h.type.c_str()))
                    continue;

                ImGui::TableNextRow();
                ImGui::TableSetColumnIndex(0); ImGui::Text("0x%X", h.value);
                ImGui::TableSetColumnIndex(1); ImGui::Text("%s", h.type.c_str());
                ImGui::TableSetColumnIndex(2); ImGui::Text("%s", h.name.c_str());
                ImGui::TableSetColumnIndex(3);
                ImGui::PushID(h.value);
                if (ImGui::Button("Close")) {
                    if (debugger.CloseRemoteHandle(m_pid, (HANDLE)(uintptr_t)h.value)) {
                        Refresh(debugger);
                    }
                }
                if (ImGui::IsItemHovered()) ImGui::SetTooltip("Force close handle");
                ImGui::PopID();
            }
            ImGui::EndTable();
        }
    }

    void HandlesTab::CopyToClipboard(const std::string& data) {
        if (OpenClipboard(nullptr)) {
            EmptyClipboard();
            HGLOBAL hg = GlobalAlloc(GMEM_MOVEABLE, data.size() + 1);
            if (hg) {
                void* ptr = GlobalLock(hg);
                if (ptr) { memcpy(ptr, data.c_str(), data.size() + 1); GlobalUnlock(hg); SetClipboardData(CF_TEXT, hg); }
                else GlobalFree(hg);
            }
            CloseClipboard();
        }
    }
}