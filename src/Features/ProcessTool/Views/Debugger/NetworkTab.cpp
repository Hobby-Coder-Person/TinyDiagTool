#include "NetworkTab.h"

namespace Features::ProcessTool::Views::Debugger {
    void NetworkTab::OnOpen(DWORD pid) {
        m_pid = pid;
        m_debugNet.clear();
        m_loadingNet = false;
        // [FIX] Reset initial load flag
        m_initialLoadDone = false;
    }

    void NetworkTab::Cleanup() {
        m_debugNet.clear();
        m_debugNet.shrink_to_fit();
    }

    void NetworkTab::Refresh(ProcessDebugger& debugger) {
        if (!m_loadingNet) {
            m_loadingNet = true;
            m_futureNet = std::async(std::launch::async, [&debugger, pid = m_pid]() {
                return debugger.GetProcessConnections(pid);
                });
        }
    }

    void NetworkTab::Draw(ProcessDebugger& debugger) {
        // [FIX] Only auto-refresh if we haven't loaded yet. 
        // Previously: Checked if (m_debugNet.empty()), causing infinite loops if result was 0 items.
        if (!m_initialLoadDone && !m_loadingNet && !m_futureNet.valid()) {
            Refresh(debugger);
        }

        if (m_loadingNet && m_futureNet.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
            m_debugNet = m_futureNet.get();
            m_loadingNet = false;
            // [FIX] Mark load as complete so we don't auto-retry
            m_initialLoadDone = true;
        }

        if (m_loadingNet) {
            ImGui::TextDisabled("Scanning network...");
            ImGui::ProgressBar(-1.0f * (float)ImGui::GetTime(), ImVec2(-1, 0), "Scanning...");
            return;
        }

        if (ImGui::Button("Refresh")) Refresh(debugger);
        ImGui::SameLine();
        ImGui::Text("%zu Connections", m_debugNet.size());

        if (ImGui::BeginTable("NetTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg | ImGuiTableFlags_Resizable)) {
            ImGui::TableSetupColumn("Protocol", ImGuiTableColumnFlags_WidthFixed, 60);
            ImGui::TableSetupColumn("Local Address", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Remote Address", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("State", ImGuiTableColumnFlags_WidthFixed, 100);
            ImGui::TableHeadersRow();

            for (const auto& net : m_debugNet) {
                ImGui::TableNextRow();
                ImGui::TableSetColumnIndex(0); ImGui::Text("%s", net.Protocol.c_str());
                ImGui::TableSetColumnIndex(1); ImGui::Text("%s", net.LocalAddress.c_str());
                ImGui::TableSetColumnIndex(2); ImGui::Text("%s", net.RemoteAddress.c_str());
                ImGui::TableSetColumnIndex(3);
                if (net.State == "ESTABLISHED") ImGui::TextColored(ImVec4(0, 1, 0, 1), "%s", net.State.c_str());
                else ImGui::Text("%s", net.State.c_str());
            }
            ImGui::EndTable();
        }
    }
}