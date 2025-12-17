#include "ModulesTab.h"
#include <sstream>
#include <algorithm> // Required for std::transform
#include <cctype>    // Required for ::tolower

namespace Features::ProcessTool::Views::Debugger {

    void ModulesTab::OnOpen(DWORD pid) {
        m_pid = pid;
        m_debugModules.clear();
        m_loadingModules = false;
    }

    void ModulesTab::Cleanup() {
        m_debugModules.clear();
        m_debugModules.shrink_to_fit();
    }

    void ModulesTab::Refresh(ProcessDebugger& debugger) {
        if (!m_loadingModules) {
            m_loadingModules = true;
            m_futureModules = std::async(std::launch::async, [&debugger, pid = m_pid]() {
                return debugger.GetModules(pid);
                });
        }
    }

    void ModulesTab::Draw(ProcessDebugger& debugger) {
        if (m_debugModules.empty() && !m_loadingModules && !m_futureModules.valid()) Refresh(debugger);

        if (m_loadingModules && m_futureModules.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
            m_debugModules = m_futureModules.get();
            m_loadingModules = false;
        }

        if (m_loadingModules) {
            ImGui::TextDisabled("Scanning modules...");
            ImGui::ProgressBar(-1.0f * (float)ImGui::GetTime(), ImVec2(-1, 0), "Scanning...");
            return;
        }

        if (ImGui::Button("Refresh")) Refresh(debugger);
        ImGui::SameLine();
        if (ImGui::Button("Copy List")) {
            std::stringstream ss;
            ss << "Module Name\tFull Path\n";
            for (const auto& m : m_debugModules) {
                if (m_moduleFilter.PassFilter(m.c_str())) ss << m << "\n";
            }
            CopyToClipboard(ss.str());
        }
        ImGui::SameLine();
        m_moduleFilter.Draw("Filter Modules", 200);

        if (ImGui::BeginTable("ModTable", 2, ImGuiTableFlags_Borders | ImGuiTableFlags_Resizable | ImGuiTableFlags_ScrollY | ImGuiTableFlags_RowBg)) {
            ImGui::TableSetupColumn("Module Name", ImGuiTableColumnFlags_WidthFixed, 150);
            ImGui::TableSetupColumn("Full Path", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableHeadersRow();

            for (const auto& m : m_debugModules) {
                if (!m_moduleFilter.PassFilter(m.c_str())) continue;
                std::string fullPath = m;
                std::string name = fullPath;
                size_t lastSlash = fullPath.find_last_of("/\\");
                if (lastSlash != std::string::npos) name = fullPath.substr(lastSlash + 1);

                // [NEW] Check for suspicious paths
                std::string lowerPath = fullPath;
                std::transform(lowerPath.begin(), lowerPath.end(), lowerPath.begin(), ::tolower);

                bool isSuspicious = false;
                if (lowerPath.find("\\appdata\\") != std::string::npos) isSuspicious = true;
                else if (lowerPath.find("\\temp\\") != std::string::npos) isSuspicious = true;
                else if (lowerPath.find("\\users\\public\\") != std::string::npos) isSuspicious = true;

                ImGui::TableNextRow();
                ImGui::TableSetColumnIndex(0);

                // Highlight Name
                if (isSuspicious) {
                    ImGui::TextColored(ImVec4(1.0f, 0.4f, 0.4f, 1.0f), "%s", name.c_str());
                    if (ImGui::IsItemHovered()) ImGui::SetTooltip("Suspicious: Module loaded from user-writable directory.");
                }
                else {
                    ImGui::TextUnformatted(name.c_str());
                }

                ImGui::TableSetColumnIndex(1);

                // Highlight Path
                if (isSuspicious) {
                    ImGui::TextColored(ImVec4(1.0f, 0.6f, 0.6f, 1.0f), "%s", fullPath.c_str());
                }
                else {
                    ImGui::TextDisabled("%s", fullPath.c_str());
                }
            }
            ImGui::EndTable();
        }
    }

    void ModulesTab::CopyToClipboard(const std::string& data) {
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