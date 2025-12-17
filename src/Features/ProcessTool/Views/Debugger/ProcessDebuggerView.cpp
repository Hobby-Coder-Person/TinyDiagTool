#include "ProcessDebuggerView.h"
#include "HandlesTab.h"
#include "ModulesTab.h"
#include "NetworkTab.h"
#include "MemoryTab.h"
#include "imgui.h"

namespace Features::ProcessTool::Views::Debugger {

    ProcessDebuggerView::ProcessDebuggerView(ProcessDebugger& debugger) : m_debugger(debugger) {
        m_tabs.push_back(std::make_unique<HandlesTab>());
        m_tabs.push_back(std::make_unique<ModulesTab>());
        m_tabs.push_back(std::make_unique<NetworkTab>());
        m_tabs.push_back(std::make_unique<MemoryTab>());
    }

    void ProcessDebuggerView::Open(DWORD pid, const std::string& name) {
        m_selectedPid = pid;
        m_selectedName = name;
        m_isOpen = true;
        for (auto& tab : m_tabs) {
            tab->OnOpen(pid);
        }
    }

    void ProcessDebuggerView::Close() {
        m_isOpen = false;
        for (auto& tab : m_tabs) {
            tab->Cleanup();
        }
    }

    void ProcessDebuggerView::Draw() {
        if (ImGui::Button("<- Back", ImVec2(80, 0))) { Close(); return; }

        ImGui::SameLine();
        ImGui::TextColored(ImVec4(0, 1, 1, 1), "DEBUGGING: %s", m_selectedName.c_str());
        ImGui::SameLine();
        ImGui::TextDisabled("(PID: %d)", m_selectedPid);
        ImGui::Separator();

        if (ImGui::BeginTabBar("DbgTabs")) {
            for (auto& tab : m_tabs) {
                if (ImGui::BeginTabItem(tab->GetTitle().c_str())) {
                    tab->Draw(m_debugger);
                    ImGui::EndTabItem();
                }
            }
            ImGui::EndTabBar();
        }
    }
}