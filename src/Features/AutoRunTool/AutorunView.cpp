#include "../../Engine/Framework/IDiagnosticTool.h"
#include "../../Engine/Framework/ToolRegistry.h"
#include "../../Win32/Security.h" 
#include "AutorunScanner.h"
#include "imgui.h"

using namespace Engine::Framework;

namespace Features::AutorunTool {

    class AutorunView : public IDiagnosticTool {
        std::vector<std::shared_ptr<PersistenceEntry>> m_entries;
        ImGuiTextFilter m_filter;
        bool m_hideMicrosoft = true;
        bool m_isAdmin = false;

    public:
        AutorunView() {
            // Check Admin Status on init
            m_isAdmin = Win32::Security::IsRunAsAdmin();
            Refresh();
        }

        std::string GetName() const override { return "Autoruns"; }
        ToolCategory GetCategory() const override { return ToolCategory::Tools; }

        void Draw() override {
            // --- Warning Banner & Restart Button ---
            if (!m_isAdmin) {
                // Yellow warning text
                ImGui::PushStyleColor(ImGuiCol_Text, ImVec4(1.0f, 0.8f, 0.2f, 1.0f));
                ImGui::Text("WARNING: Running in Read-Only Mode.");
                ImGui::PopStyleColor();

                ImGui::SameLine();
                ImGui::TextDisabled("|");
                ImGui::SameLine();

                // Restart Button
                if (ImGui::Button("Restart as Admin")) {
                    // Pass nullptr (no parent window) to restart
                    Win32::Security::RestartAsAdmin(nullptr);
                }

                ImGui::TextDisabled("You must be elevated to disable or delete autorun entries.");
                ImGui::Separator();
            }

            // --- Top Bar ---
            if (ImGui::Button("Refresh")) Refresh();
            ImGui::SameLine();
            ImGui::Checkbox("Hide Microsoft", &m_hideMicrosoft);
            ImGui::SameLine();
            m_filter.Draw("Filter", 200);

            // --- Table ---
            if (ImGui::BeginTable("AutorunTable", 6, ImGuiTableFlags_Borders | ImGuiTableFlags_Resizable | ImGuiTableFlags_Sortable | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY)) {

                ImGui::TableSetupColumn("On", ImGuiTableColumnFlags_WidthFixed, 30);
                ImGui::TableSetupColumn("Risk", ImGuiTableColumnFlags_WidthFixed, 40);
                ImGui::TableSetupColumn("Entry Name", ImGuiTableColumnFlags_WidthFixed, 150);
                ImGui::TableSetupColumn("Publisher", ImGuiTableColumnFlags_WidthFixed, 150);
                ImGui::TableSetupColumn("Image Path", ImGuiTableColumnFlags_WidthStretch);
                ImGui::TableSetupColumn("Location", ImGuiTableColumnFlags_WidthFixed, 100);
                ImGui::TableHeadersRow();

                for (auto& entry : m_entries) {
                    if (!m_filter.PassFilter(entry->name.c_str()) && !m_filter.PassFilter(entry->path.c_str()))
                        continue;

                    if (m_hideMicrosoft && entry->publisher.find("Microsoft") != std::string::npos && entry->signatureStatus == "Verified")
                        continue;

                    ImGui::PushID(entry.get());
                    ImGui::TableNextRow();

                    // 1. Checkbox (Enable/Disable)
                    ImGui::TableSetColumnIndex(0);
                    bool enabled = entry->isEnabled;

                    // Disable checkbox interaction if not admin
                    if (!m_isAdmin) ImGui::BeginDisabled();
                    if (ImGui::Checkbox("##enabled", &enabled)) {
                        entry->Toggle();
                    }
                    if (!m_isAdmin) ImGui::EndDisabled();

                    // 2. Risk Score
                    ImGui::TableSetColumnIndex(1);
                    int risk = entry->GetRiskScore();
                    ImVec4 color = (risk > 70) ? ImVec4(1, 0.2f, 0.2f, 1) : (risk > 30) ? ImVec4(1, 0.8f, 0.2f, 1) : ImVec4(0.2f, 1, 0.2f, 1);
                    ImGui::TextColored(color, "%d", risk);

                    // 3. Name
                    ImGui::TableSetColumnIndex(2);
                    ImGui::Text("%s", entry->name.c_str());

                    // 4. Publisher
                    ImGui::TableSetColumnIndex(3);
                    if (entry->signatureStatus == "Verified") ImGui::TextColored(ImVec4(0.5f, 1.0f, 1.0f, 1.0f), "%s", entry->publisher.c_str());
                    else if (entry->signatureStatus == "Unsigned") ImGui::TextColored(ImVec4(1.0f, 0.5f, 0.5f, 1.0f), "(Unsigned)");
                    else ImGui::TextDisabled("%s", entry->signatureStatus.c_str());

                    // 5. Path
                    ImGui::TableSetColumnIndex(4);
                    ImGui::TextWrapped("%s", entry->path.c_str());

                    // 6. Location
                    ImGui::TableSetColumnIndex(5);
                    ImGui::TextDisabled("%s", entry->location.c_str());

                    // --- Context Menu ---
                    if (ImGui::BeginPopupContextItem("Actions")) {
                        if (ImGui::MenuItem("Open File Location")) entry->OpenFileLocation();
                        if (ImGui::MenuItem("Search Online")) entry->SearchOnline();
                        ImGui::Separator();

                        if (!m_isAdmin) ImGui::BeginDisabled();
                        if (ImGui::MenuItem("Delete Entry")) {
                            entry->Delete();
                            Refresh();
                            ImGui::CloseCurrentPopup();
                        }
                        if (!m_isAdmin) ImGui::EndDisabled();

                        ImGui::EndPopup();
                    }

                    ImGui::PopID();
                }
                ImGui::EndTable();
            }
        }

        void Refresh() {
            m_entries = AutorunScanner::Scan();
        }
    };

    std::unique_ptr<IDiagnosticTool> CreateAutorunTool() {
        return std::make_unique<AutorunView>();
    }
}