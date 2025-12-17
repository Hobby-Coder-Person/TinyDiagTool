#include "../../Engine/Framework/IDiagnosticTool.h"
#include "../../Engine/Framework/ToolRegistry.h"
#include "InputManager.h"
#include "imgui.h"
#include <string>
#include <algorithm>

using namespace Engine::Framework;

namespace Features::InputTool {

    class InputView : public IDiagnosticTool {
        enum class HotkeyMode { None, SettingRecord, SettingPlayback, SettingReverse };
        HotkeyMode m_hotkeyMode = HotkeyMode::None;

        // Key Binding State
        bool m_bindingSource = false;
        bool m_bindingTarget = false;
        DWORD m_bindSourceKey = 0;
        DWORD m_bindTargetKey = 0;

        std::string FormatHotkey(const std::vector<DWORD>& keys) {
            if (keys.empty()) return "None";
            std::string str = "";
            for (size_t i = 0; i < keys.size(); i++) {
                if (keys[i] == VK_LWIN) str += "WIN";
                else if (keys[i] == VK_RWIN) str += "R-WIN";
                else {
                    char name[32] = { 0 };
                    UINT scanCode = MapVirtualKey(keys[i], MAPVK_VK_TO_VSC);
                    if (GetKeyNameTextA(scanCode << 16, name, 32)) str += name;
                    else str += std::to_string(keys[i]);
                }
                if (i < keys.size() - 1) str += " + ";
            }
            return str;
        }

        std::string GetKeyName(DWORD vk) {
            if (vk == 0) return "[Select]";
            char name[32] = { 0 };
            UINT scanCode = MapVirtualKey(vk, MAPVK_VK_TO_VSC);
            if (GetKeyNameTextA(scanCode << 16, name, 32)) return std::string(name);
            return "0x" + std::to_string(vk);
        }

    public:
        ~InputView() override {
            InputManager::Get().Shutdown();
        }

        void Init(AppContext* ctx) override {
            InputManager::Get().SetWindowHandle((HWND)ctx->mainHwnd);
        }

        std::string GetName() const override { return "Input Macro & Monitor"; }
        ToolCategory GetCategory() const override { return ToolCategory::Tools; }

        void Draw() override {
            auto& manager = InputManager::Get();
            bool monitoring = manager.IsMonitoring();

            ImGui::TextColored(ImVec4(1, 0.8f, 0, 1), "Global Hooks");
            if (ImGui::Checkbox("Enable Input Monitoring", &monitoring)) {
                manager.EnableMonitoring(monitoring);
            }
            ImGui::SameLine();
            ImGui::TextDisabled("(Required for Hotkeys)");

            ImGui::SameLine();
            ImGui::TextDisabled("|");
            ImGui::SameLine();

            bool rawMode = manager.IsRawInputMode();
            if (ImGui::Checkbox("Raw Input (FPS)", &rawMode)) {
                manager.SetRawInputMode(rawMode);
            }
            if (ImGui::IsItemHovered()) {
                ImGui::SetTooltip("Use Hardware Deltas. Required for games like Minecraft.");
            }

            ImGui::Separator();

            ImGui::TextColored(ImVec4(0, 1, 1, 1), "Window Synchronization");
            bool relWin = manager.IsWindowRelative();
            if (ImGui::Checkbox("Relative to Window", &relWin)) {
                manager.SetWindowRelative(relWin);
            }
            if (ImGui::IsItemHovered()) ImGui::SetTooltip("Adjusts click coordinates based on window movement.");

            ImGui::SameLine();
            bool restore = manager.IsRestoreWindow();
            if (ImGui::Checkbox("Restore Environment", &restore)) {
                manager.SetRestoreWindow(restore);
            }
            if (ImGui::IsItemHovered()) ImGui::SetTooltip("Restores window positions and Z-Order.");

            ImGui::Separator();

            // --- Key Binder Logic ---
            auto pressed = manager.GetPressedKeys();
            if ((m_bindingSource || m_bindingTarget) && !pressed.empty()) {
                DWORD key = *pressed.begin(); // Take first key
                if (m_bindingSource) m_bindSourceKey = key;
                else if (m_bindingTarget) m_bindTargetKey = key;

                m_bindingSource = false;
                m_bindingTarget = false;
            }

            // --- Hotkeys ---
            if (!monitoring) {
                ImGui::TextDisabled("Enable Monitoring to see live input.");
                m_hotkeyMode = HotkeyMode::None;
            }
            else {
                // Live Input Display
                ImGui::TextColored(ImVec4(0, 1, 1, 1), "Live State");
                POINT pt = manager.GetMousePos();
                ImGui::BulletText("Cursor: (%ld, %ld)", pt.x, pt.y);
                ImGui::Text("Keys:"); ImGui::SameLine();

                if (pressed.empty()) ImGui::TextDisabled("[None]");
                else {
                    for (DWORD vk : pressed) {
                        ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0, 0.5f, 0, 1));
                        ImGui::Button(GetKeyName(vk).c_str());
                        ImGui::PopStyleColor();
                        ImGui::SameLine();
                    }
                    ImGui::NewLine();
                }

                // Global Hotkey Setting
                if (m_hotkeyMode != HotkeyMode::None && !pressed.empty()) {
                    std::vector<DWORD> newHot(pressed.begin(), pressed.end());
                    if (m_hotkeyMode == HotkeyMode::SettingRecord) manager.SetRecordHotkey(newHot);
                    else if (m_hotkeyMode == HotkeyMode::SettingPlayback) manager.SetPlaybackHotkey(newHot);
                    else if (m_hotkeyMode == HotkeyMode::SettingReverse) manager.SetReverseHotkey(newHot);
                }
            }
            ImGui::Separator();

            ImGui::TextColored(ImVec4(0, 1, 1, 1), "Configuration");

            // Rec/Play/Rev Hotkey Buttons
            auto DrawHotKeyBtn = [&](const char* label, const std::string& keyStr, HotkeyMode mode) {
                if (m_hotkeyMode == mode) {
                    ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(1, 0, 0, 1));
                    if (ImGui::Button((std::string("Press Keys...##") + label).c_str())) m_hotkeyMode = HotkeyMode::None;
                    ImGui::PopStyleColor();
                }
                else {
                    if (ImGui::Button((label + std::string(": ") + keyStr).c_str())) {
                        m_hotkeyMode = mode;
                        manager.EnableMonitoring(true);
                    }
                }
                };

            DrawHotKeyBtn("Record", FormatHotkey(manager.GetRecordHotkey()), HotkeyMode::SettingRecord);
            ImGui::SameLine();
            DrawHotKeyBtn("Playback", FormatHotkey(manager.GetPlaybackHotkey()), HotkeyMode::SettingPlayback);
            ImGui::SameLine();
            DrawHotKeyBtn("Reverse", FormatHotkey(manager.GetReverseHotkey()), HotkeyMode::SettingReverse);

            ImGui::Spacing();
            ImGui::Separator();

            // --- REVERSE KEY MAPPING UI ---
            ImGui::TextColored(ImVec4(0, 1, 1, 1), "Reverse Key Mapping");
            ImGui::TextDisabled("Remap keys during reverse playback (e.g., W -> S)");

            auto map = manager.GetReverseMappings();
            if (ImGui::BeginTable("KeyMapTable", 3, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg | ImGuiTableFlags_SizingFixedFit)) {
                ImGui::TableSetupColumn("Original Key", ImGuiTableColumnFlags_WidthStretch);
                ImGui::TableSetupColumn("Replay As", ImGuiTableColumnFlags_WidthStretch);
                ImGui::TableSetupColumn("Action", ImGuiTableColumnFlags_WidthFixed, 60);
                ImGui::TableHeadersRow();

                for (auto& pair : map) {
                    ImGui::TableNextRow();
                    ImGui::TableSetColumnIndex(0); ImGui::Text("%s", GetKeyName(pair.first).c_str());
                    ImGui::TableSetColumnIndex(1); ImGui::Text("%s", GetKeyName(pair.second).c_str());
                    ImGui::TableSetColumnIndex(2);
                    ImGui::PushID((int)pair.first);
                    if (ImGui::Button("Del")) manager.RemoveReverseMapping(pair.first);
                    ImGui::PopID();
                }

                // Add New Row
                ImGui::TableNextRow();
                ImGui::TableSetColumnIndex(0);
                if (m_bindingSource) {
                    ImGui::Button("Press Key...##Src");
                }
                else {
                    if (ImGui::Button((GetKeyName(m_bindSourceKey) + "##Src").c_str())) {
                        m_bindingSource = true; m_bindingTarget = false;
                        manager.EnableMonitoring(true);
                    }
                }

                ImGui::TableSetColumnIndex(1);
                if (m_bindingTarget) {
                    ImGui::Button("Press Key...##Dst");
                }
                else {
                    if (ImGui::Button((GetKeyName(m_bindTargetKey) + "##Dst").c_str())) {
                        m_bindingTarget = true; m_bindingSource = false;
                        manager.EnableMonitoring(true);
                    }
                }

                ImGui::TableSetColumnIndex(2);
                ImGui::BeginDisabled(m_bindSourceKey == 0 || m_bindTargetKey == 0);
                if (ImGui::Button("Add")) {
                    manager.AddReverseMapping(m_bindSourceKey, m_bindTargetKey);
                    m_bindSourceKey = 0; m_bindTargetKey = 0;
                }
                ImGui::EndDisabled();

                ImGui::EndTable();
            }
            ImGui::Separator();


            ImGui::TextColored(ImVec4(0, 1, 1, 1), "Actions");
            bool recording = manager.IsRecording();
            bool playing = manager.IsPlaying();

            if (recording) {
                ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.8f, 0, 0, 1));
                if (ImGui::Button("STOP RECORDING", ImVec2(-1, 50))) manager.StopRecording();
                ImGui::PopStyleColor();
                ImGui::TextColored(ImVec4(1, 0.5f, 0.5f, 1), "Events: %zu", manager.GetEventCount());
                if (manager.IsRawInputMode()) { ImGui::SameLine(); ImGui::TextColored(ImVec4(0, 1, 1, 1), "[RAW]"); }
            }
            else if (playing) {
                ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0, 0.6f, 0, 1));
                if (ImGui::Button("STOP PLAYBACK", ImVec2(-1, 50))) manager.StopPlayback();
                ImGui::PopStyleColor();
            }
            else {
                float w = 150.0f;
                if (ImGui::Button("Record", ImVec2(w, 40))) manager.StartRecording();
                ImGui::SameLine();

                ImGui::BeginDisabled(manager.GetEventCount() == 0);
                char playLabel[64];
                sprintf_s(playLabel, "Play (%zu)", manager.GetEventCount());
                if (ImGui::Button(playLabel, ImVec2(w, 40))) manager.Playback(false);
                ImGui::SameLine();
                if (ImGui::Button("Run Reverse", ImVec2(w, 40))) manager.Playback(true);
                ImGui::EndDisabled();
            }
        }
    };

    std::unique_ptr<IDiagnosticTool> CreateInputTool() {
        return std::make_unique<InputView>();
    }
}