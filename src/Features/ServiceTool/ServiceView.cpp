#include "../../Engine/Framework/IDiagnosticTool.h"
#include "../../Engine/Framework/ToolRegistry.h"
#include "../../Win32/Security.h" // Needed for IsRunAsAdmin
#include "ServiceScanner.h"
#include "ServiceController.h"
#include "imgui.h"

using namespace Engine::Framework;

namespace Features::ServiceTool {

    class ServiceView : public IDiagnosticTool {
        std::vector<ServiceEntry> m_services;
        ImGuiTextFilter m_filter;
        ServiceController m_controller;
        AppContext* m_context = nullptr;
        bool m_isAdmin = false;

    public:
        ServiceView() {
            Refresh();
            m_isAdmin = Win32::Security::IsRunAsAdmin();
        }

        void Init(AppContext* ctx) override {
            m_context = ctx;
        }

        std::string GetName() const override { return "Service Manager"; }
        ToolCategory GetCategory() const override { return ToolCategory::Views; }

        void Draw() override {
            // --- 1. Admin Warning Banner ---
            if (!m_isAdmin) {
                ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(1, 0, 0, 1));
                ImGui::BeginChild("AdminWarn", ImVec2(0, 30), true, ImGuiWindowFlags_NoScrollbar);
                ImGui::TextColored(ImVec4(1, 0.5f, 0.5f, 1), "WARNING: Running without Administrator privileges. Service control is disabled.");
                ImGui::SameLine();
                if (ImGui::Button("Restart as Admin")) {
                    // Requires an HWND, we can get it from a global or pass it in Context. 
                    // For now, passing NULL relies on current active window behavior or might fail silently.
                    // Ideally, pass m_hwnd via AppContext.
                    Win32::Security::RestartAsAdmin(NULL);
                }
                ImGui::EndChild();
                ImGui::PopStyleColor();
            }

            if (ImGui::Button("Refresh")) Refresh();
            ImGui::SameLine();
            m_filter.Draw("Filter", 180);

            if (ImGui::BeginTable("Services", 4, ImGuiTableFlags_RowBg | ImGuiTableFlags_Resizable | ImGuiTableFlags_Sortable | ImGuiTableFlags_ScrollY)) {
                ImGui::TableSetupColumn("Name");
                ImGui::TableSetupColumn("Display Name");
                ImGui::TableSetupColumn("Status");
                ImGui::TableSetupColumn("Startup");
                ImGui::TableHeadersRow();

                for (const auto& s : m_services) {
                    if (!m_filter.PassFilter(s.name.c_str()) && !m_filter.PassFilter(s.displayName.c_str())) continue;

                    ImGui::PushID(s.name.c_str());
                    ImGui::TableNextRow();

                    ImGui::TableSetColumnIndex(0);
                    ImGui::Selectable(s.name.c_str(), false, ImGuiSelectableFlags_SpanAllColumns);

                    // --- 2. Context Menu with Permissions Check ---
                    if (ImGui::BeginPopupContextItem()) {
                        if (!m_isAdmin) {
                            ImGui::TextDisabled("Requires Admin Rights");
                            ImGui::Separator();
                        }

                        // Start/Stop
                        ImGui::BeginDisabled(!m_isAdmin);
                        if (ImGui::MenuItem("Start Service", nullptr, false, s.status != "Running")) {
                            m_controller.RequestStart(s.name);
                        }
                        if (ImGui::MenuItem("Stop Service", nullptr, false, s.status == "Running")) {
                            m_controller.RequestStop(s.name);
                        }
                        ImGui::EndDisabled();

                        ImGui::Separator();

                        // --- 3. Startup Type Submenu ---
                        if (ImGui::BeginMenu("Startup Type", m_isAdmin)) {
                            if (ImGui::MenuItem("Automatic", nullptr, s.startupType == "Automatic"))
                                m_controller.RequestStartupChange(s.name, SERVICE_AUTO_START);

                            if (ImGui::MenuItem("Manual", nullptr, s.startupType == "Manual"))
                                m_controller.RequestStartupChange(s.name, SERVICE_DEMAND_START);

                            if (ImGui::MenuItem("Disabled", nullptr, s.startupType == "Disabled"))
                                m_controller.RequestStartupChange(s.name, SERVICE_DISABLED);

                            ImGui::EndMenu();
                        }

                        ImGui::EndPopup();
                    }

                    ImGui::TableSetColumnIndex(1); ImGui::Text("%s", s.displayName.c_str());

                    ImGui::TableSetColumnIndex(2);
                    if (s.status == "Running") ImGui::TextColored(ImVec4(0, 1, 0, 1), "Running");
                    else if (s.status == "Stopped") ImGui::TextDisabled("Stopped");
                    else ImGui::Text("%s", s.status.c_str());

                    ImGui::TableSetColumnIndex(3); ImGui::Text("%s", s.startupType.c_str());

                    ImGui::PopID();
                }
                ImGui::EndTable();
            }
        }

        void Refresh() {
            m_services = ServiceScanner::Scan();
        }
    };

    std::unique_ptr<IDiagnosticTool> CreateServiceTool() {
        return std::make_unique<ServiceView>();
    }
}