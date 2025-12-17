#include "MemoryTab.h"

namespace Features::ProcessTool::Views::Debugger {

    // Helper functions implementation
    int MemoryTab::InputTextCallback(ImGuiInputTextCallbackData* data) {
        InputTextCallback_UserData* user_data = (InputTextCallback_UserData*)data->UserData;
        if (data->EventFlag == ImGuiInputTextFlags_CallbackResize) {
            std::string* str = user_data->Str;
            IM_ASSERT(data->Buf == str->c_str());
            str->resize(data->BufTextLen);
            data->Buf = (char*)str->c_str();
        }
        else if (user_data->ChainCallback) {
            data->UserData = user_data->ChainCallbackUserData;
            return user_data->ChainCallback(data);
        }
        return 0;
    }

    bool MemoryTab::InputTextString(const char* label, std::string* str, ImGuiInputTextFlags flags) {
        InputTextCallback_UserData cb_user_data;
        cb_user_data.Str = str;
        cb_user_data.ChainCallback = NULL;
        cb_user_data.ChainCallbackUserData = NULL;
        return ImGui::InputText(label, (char*)str->c_str(), str->capacity() + 1, flags | ImGuiInputTextFlags_CallbackResize, InputTextCallback, &cb_user_data);
    }

    void MemoryTab::OnOpen(DWORD pid) {
        m_pid = pid;
        m_debugMemory.clear();
        m_stringResults.clear();
        m_loadingMemory = false;
        m_scanningStrings = false;
    }

    void MemoryTab::Cleanup() {
        m_debugMemory.clear();
        m_stringResults.clear();
        m_debugMemory.shrink_to_fit();
        m_stringResults.shrink_to_fit();
    }

    void MemoryTab::Draw(ProcessDebugger& debugger) {
        // [FIX] EMBEDDED MODE
        // We pass 'true' to embed the hex editor inside this tab.
        // The HexEditor now handles its own height/scrolling safely.
        m_hexEditor.Draw(&debugger, true);

        // Async Loading Handling
        if (m_loadingMemory && m_futureMemory.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
            m_debugMemory = m_futureMemory.get();
            m_loadingMemory = false;
        }

        if (m_loadingMemory) {
            ImGui::Separator();
            ImGui::TextDisabled("Scanning memory regions...");
            ImGui::ProgressBar(-1.0f * (float)ImGui::GetTime(), ImVec2(-1, 0), "Scanning...");
            return;
        }

        if (m_scanningStrings) {
            ImGui::Separator();
            ImGui::TextColored(ImVec4(1, 1, 0, 1), "Scanning strings...");
            ImGui::ProgressBar(-1.0f * (float)ImGui::GetTime(), ImVec2(-1, 0), "Hunting...");
            if (m_futureStrings.wait_for(std::chrono::seconds(0)) == std::future_status::ready) {
                m_stringResults = m_futureStrings.get();
                m_scanningStrings = false;
            }
        }
        else {
            ImGui::Separator();
            if (ImGui::Button("Scan Memory")) {
                m_loadingMemory = true;
                m_futureMemory = std::async(std::launch::async, [&debugger, pid = m_pid]() { return debugger.ScanMemory(pid); });
            }
            ImGui::SameLine();
            ImGui::Text("|"); ImGui::SameLine();

            ImGui::PushItemWidth(120);
            bool enterPressed = ImGui::InputText("Filter", m_stringSearchBuf, 256, ImGuiInputTextFlags_EnterReturnsTrue);
            if (ImGui::IsItemHovered()) ImGui::SetTooltip("Enter text to filter");
            ImGui::PopItemWidth();
            ImGui::SameLine();

            ImGui::PushItemWidth(60);
            ImGui::InputInt("Min Len", &m_minStringLen, 1, 10);
            ImGui::PopItemWidth();
            ImGui::SameLine();

            if (ImGui::Button("Find Strings") || enterPressed) {
                m_scanningStrings = true;
                std::string filterStr = m_stringSearchBuf;
                size_t len = (size_t)m_minStringLen;
                m_futureStrings = std::async(std::launch::async, [&debugger, pid = m_pid, filterStr, len]() {
                    return debugger.ScanStrings(pid, filterStr, len);
                    });
            }
        }

        ImGui::Separator();

        // [FIX] Explicit size for TabBar to prevent layout shifts from eating it
        if (ImGui::BeginTabBar("MemSubTabs")) {
            if (ImGui::BeginTabItem("Regions")) {
                ImGui::Text("%zu Committed Regions", m_debugMemory.size());
                if (ImGui::BeginTable("MemTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg | ImGuiTableFlags_Resizable | ImGuiTableFlags_ScrollY)) {
                    ImGui::TableSetupColumn("Action", ImGuiTableColumnFlags_WidthFixed, 50);
                    ImGui::TableSetupColumn("Address", ImGuiTableColumnFlags_WidthFixed, 120);
                    ImGui::TableSetupColumn("Size", ImGuiTableColumnFlags_WidthFixed, 100);
                    ImGui::TableSetupColumn("Protection", ImGuiTableColumnFlags_WidthStretch);
                    ImGui::TableHeadersRow();

                    for (const auto& mem : m_debugMemory) {
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0);
                        ImGui::PushID(mem.BaseAddress);
                        if (ImGui::Button("Hex")) {
                            m_hexEditor.Open(m_pid, mem.BaseAddress, mem.RegionSize);
                        }
                        ImGui::PopID();

                        ImGui::TableSetColumnIndex(1); ImGui::Text("0x%p", mem.BaseAddress);
                        ImGui::TableSetColumnIndex(2);
                        if (mem.RegionSize > 1024 * 1024) ImGui::Text("%.1f MB", mem.RegionSize / (1024.0 * 1024.0));
                        else ImGui::Text("%.0f KB", mem.RegionSize / 1024.0);

                        ImGui::TableSetColumnIndex(3);
                        if (mem.ProtectionStr.find("RWX") != std::string::npos) ImGui::TextColored(ImVec4(1, 0, 0, 1), "%s", mem.ProtectionStr.c_str());
                        else if (mem.ProtectionStr.find("RX") != std::string::npos) ImGui::TextColored(ImVec4(0.4f, 1, 0.4f, 1), "%s", mem.ProtectionStr.c_str());
                        else ImGui::Text("%s", mem.ProtectionStr.c_str());
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            if (ImGui::BeginTabItem("Strings")) {
                ImGui::Text("Found %zu strings", m_stringResults.size());
                ImGui::SameLine();
                ImGui::Checkbox("Allow Editing", &m_allowStringEditing);
                ImGui::SameLine();
                if (ImGui::Button("Clear Results")) {
                    m_stringResults.clear();
                    m_stringResults.shrink_to_fit();
                }

                if (ImGui::BeginTable("StrTable", 2, ImGuiTableFlags_Borders | ImGuiTableFlags_ScrollY | ImGuiTableFlags_Resizable)) {
                    ImGui::TableSetupColumn("Address", ImGuiTableColumnFlags_WidthFixed, 120);
                    ImGui::TableSetupColumn("String Value", ImGuiTableColumnFlags_WidthStretch);
                    ImGui::TableHeadersRow();

                    ImGuiListClipper clipper;
                    clipper.Begin((int)m_stringResults.size());
                    while (clipper.Step()) {
                        for (int i = clipper.DisplayStart; i < clipper.DisplayEnd; i++) {
                            auto& res = m_stringResults[i];
                            ImGui::TableNextRow();

                            ImGui::TableSetColumnIndex(0);
                            ImGui::PushID(res.Address);
                            char addrBuf[32];
                            snprintf(addrBuf, 32, "0x%p", res.Address);
                            ImGui::PushItemWidth(-1);
                            ImGui::InputText("##addr", addrBuf, 32, ImGuiInputTextFlags_ReadOnly | ImGuiInputTextFlags_NoHorizontalScroll);
                            ImGui::PopItemWidth();
                            ImGui::PopID();

                            ImGui::TableSetColumnIndex(1);
                            ImGui::PushID(i);
                            ImGui::PushItemWidth(-1);
                            ImGuiInputTextFlags inputFlags = ImGuiInputTextFlags_NoHorizontalScroll;
                            if (!m_allowStringEditing) inputFlags |= ImGuiInputTextFlags_ReadOnly;
                            else inputFlags |= ImGuiInputTextFlags_EnterReturnsTrue;

                            if (InputTextString("##val", &res.Value, inputFlags)) {
                                if (m_allowStringEditing) {
                                    debugger.WriteMemory(m_pid, res.Address, res.Value.c_str(), res.Value.size() + 1);
                                }
                            }
                            ImGui::PopItemWidth();
                            ImGui::PopID();
                        }
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }
            ImGui::EndTabBar();
        }
    }
}