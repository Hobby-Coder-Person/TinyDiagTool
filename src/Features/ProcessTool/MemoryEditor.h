#pragma once
#include <vector>
#include <string>
#include <sstream>
#include <iomanip>
#include <algorithm>
#include <cmath>
#include "imgui.h"
#include "ProcessDebugger.h"

namespace Features::ProcessTool {

    class MemoryEditor {
    private:
        bool m_open = false;
        DWORD m_currentPid = 0;
        PVOID m_baseAddress = nullptr;
        size_t m_regionSize = 0;

        // Settings
        int m_cols = 16;
        bool m_showAscii = true;
        bool m_showHex = true;
        bool m_showInspector = true;

        // Navigation & Selection
        PVOID m_selectedAddr = nullptr;
        char m_gotoBuf[32] = { 0 };

        // Search
        char m_searchBuf[64] = { 0 };
        std::string m_statusMsg;

        // Data Cache
        std::vector<BYTE> m_lineBuffer;
        BYTE m_inspectorBuf[8] = { 0 };

    public:
        MemoryEditor() {
            m_lineBuffer.resize(m_cols);
        }

        void Open(DWORD pid, PVOID baseAddress, size_t size) {
            m_currentPid = pid;
            m_baseAddress = baseAddress;
            m_regionSize = size;
            m_open = true;
            m_selectedAddr = baseAddress;
            memset(m_gotoBuf, 0, sizeof(m_gotoBuf));

            if (m_lineBuffer.size() != m_cols) m_lineBuffer.resize(m_cols);
        }

        // [FIX] Added 'embed' to support inline rendering
        void Draw(ProcessDebugger* debugger, bool embed = false) {
            if (!m_open) return;

            // [FIX] Unique ID is CRITICAL when embedding to prevent tab switching/UI collisions
            std::string title = "Memory Editor##" + std::to_string(m_currentPid) + "_" + std::to_string((uintptr_t)m_baseAddress);

            bool beginSuccess = false;

            if (embed) {
                // Merged mode: Push ID so inputs don't conflict with parent window
                ImGui::PushID(title.c_str());

                ImGui::Separator();
                ImGui::TextColored(ImVec4(0, 1, 1, 1), "Hex Editor: 0x%p (%s)", m_baseAddress, FormatSize(m_regionSize).c_str());
                ImGui::SameLine();
                if (ImGui::Button("Close View")) m_open = false;

                // Embed mode always succeeds as long as m_open is true
                beginSuccess = true;
            }
            else {
                // Popup mode
                ImGui::SetNextWindowSize(ImVec2(900, 500), ImGuiCond_FirstUseEver);
                beginSuccess = ImGui::Begin(title.c_str(), &m_open);
            }

            if (beginSuccess) {
                if (!embed) {
                    DrawHeader(debugger);
                    ImGui::Separator();
                }
                else {
                    // Minimal header for embedded view
                    ImGui::Checkbox("Inspector", &m_showInspector);
                    ImGui::SameLine();
                    DrawGoto();
                }

                // [FIX] Use Table for Layout. This handles resizing automatically.
                if (ImGui::BeginTable("HexLayout", m_showInspector ? 2 : 1, ImGuiTableFlags_Resizable | ImGuiTableFlags_BordersInnerV)) {

                    ImGui::TableSetupColumn("HexView", ImGuiTableColumnFlags_WidthStretch);
                    if (m_showInspector) {
                        ImGui::TableSetupColumn("Inspector", ImGuiTableColumnFlags_WidthFixed, 250.0f);
                    }

                    ImGui::TableNextRow();
                    ImGui::TableSetColumnIndex(0);

                    // [CRITICAL FIX] 
                    // 1. ImGuiListClipper REQUIRES a bounded height to work (it crashes/lags if height is infinite).
                    // 2. AlwaysVerticalScrollbar prevents the width oscillation (flickering).
                    // 3. Size is calculated to fill the remaining space in the tab/window.
                    float height = embed ? ImGui::GetContentRegionAvail().y : 0.0f; // 0.0f in popup means "Fill Window"

                    // If embedded and height is weirdly small (e.g. inside a table cell), give it a min height
                    if (embed && height < 100) height = 400.0f;

                    ImGui::BeginChild("HexContent", ImVec2(0, height), false, ImGuiWindowFlags_AlwaysVerticalScrollbar);
                    DrawHexView(debugger);
                    ImGui::EndChild();

                    if (m_showInspector) {
                        ImGui::TableSetColumnIndex(1);
                        // Inspector fills same height as Hex View
                        ImGui::BeginChild("InspectorContent", ImVec2(0, height), false);
                        DrawInspector(debugger);
                        ImGui::EndChild();
                    }

                    ImGui::EndTable();
                }
            }

            if (embed) {
                ImGui::PopID();
            }
            else {
                ImGui::End();
            }
        }

    private:
        void DrawGoto() {
            ImGui::SetNextItemWidth(100);
            if (ImGui::InputTextWithHint("##goto", "Go to Addr", m_gotoBuf, 32, ImGuiInputTextFlags_CharsHexadecimal | ImGuiInputTextFlags_EnterReturnsTrue)) {
                unsigned long long addr = 0;
                if (sscanf_s(m_gotoBuf, "%llx", &addr) == 1) {
                    PVOID target = (PVOID)addr;
                    if (target < m_baseAddress) target = m_baseAddress;
                    if (target > (BYTE*)m_baseAddress + m_regionSize) target = (BYTE*)m_baseAddress + m_regionSize;

                    size_t offset = (BYTE*)target - (BYTE*)m_baseAddress;
                    float scrollY = (float)(offset / m_cols) * ImGui::GetTextLineHeightWithSpacing();

                    // [FIX] Ensure we target the child window for scrolling
                    // Since we are inside BeginChild("HexContent") usually, we might need deferral, 
                    // but SetScrollY works on current window.
                    // However, DrawGoto is called *before* BeginChild in the embedded layout. 
                    // We simply set the selected address and let the user scroll manually or use logic inside HexView.
                    // For now, simpler to jump selection.
                    m_selectedAddr = target;
                }
            }
        }

        void DrawHeader(ProcessDebugger* debugger) {
            ImGui::TextDisabled("Region: 0x%p - 0x%p (%s)",
                m_baseAddress,
                (BYTE*)m_baseAddress + m_regionSize,
                FormatSize(m_regionSize).c_str());

            ImGui::SameLine();
            ImGui::Checkbox("Inspector", &m_showInspector);

            ImGui::SameLine();
            DrawGoto();

            if (!m_statusMsg.empty()) {
                ImGui::SameLine();
                ImGui::TextColored(ImVec4(1, 1, 0, 1), "%s", m_statusMsg.c_str());
            }
        }

        void DrawHexView(ProcessDebugger* debugger) {
            size_t totalLines = (m_regionSize + m_cols - 1) / m_cols;
            ImGuiListClipper clipper;
            clipper.Begin((int)totalLines);

            while (clipper.Step()) {
                for (int line_i = clipper.DisplayStart; line_i < clipper.DisplayEnd; line_i++) {
                    size_t offset = (size_t)line_i * m_cols;
                    PVOID rowPtr = (BYTE*)m_baseAddress + offset;
                    size_t bytesToRead = (offset + m_cols > m_regionSize) ? (m_regionSize - offset) : m_cols;

                    if (debugger->ReadMemoryChunk(m_currentPid, rowPtr, bytesToRead, m_lineBuffer.data())) {
                        DrawLine(offset, rowPtr, m_lineBuffer.data(), bytesToRead);
                    }
                    else {
                        ImGui::TextDisabled("%016llX  ?? ?? ?? (Read Failed)", (unsigned long long)(uintptr_t)rowPtr);
                    }
                }
            }
            clipper.End();

            // Auto-scroll to selection if requested (rudimentary)
            if (m_selectedAddr) {
                // Implementation for auto-scroll would go here if needed
            }
        }

        void DrawLine(size_t offset, PVOID addr, const BYTE* data, size_t size) {
            ImGui::TextColored(ImVec4(0.5f, 0.5f, 1.0f, 1.0f), "%016llX:", (unsigned long long)(uintptr_t)addr);
            if (ImGui::IsItemClicked()) m_selectedAddr = addr;

            ImGui::SameLine();

            for (size_t i = 0; i < m_cols; i++) {
                if (i < size) {
                    PVOID byteAddr = (BYTE*)addr + i;
                    if (byteAddr == m_selectedAddr) {
                        ImGui::PushStyleColor(ImGuiCol_Text, ImVec4(1, 1, 0, 1));
                        ImGui::Text("%02X", data[i]);
                        ImGui::PopStyleColor();
                    }
                    else {
                        ImGui::TextColored(ImVec4(0.8f, 0.8f, 0.8f, 1.0f), "%02X", data[i]);
                    }
                    if (ImGui::IsItemClicked()) m_selectedAddr = byteAddr;
                }
                else {
                    ImGui::Text("  ");
                }
                ImGui::SameLine();
            }

            ImGui::Text("| ");
            ImGui::SameLine();

            for (size_t i = 0; i < size; i++) {
                char c = (char)data[i];
                if (c < 32 || c >= 126) c = '.';
                if ((BYTE*)addr + i == m_selectedAddr) ImGui::TextColored(ImVec4(1, 1, 0, 1), "%c", c);
                else ImGui::Text("%c", c);
                ImGui::SameLine();
            }
            ImGui::NewLine();
        }

        void DrawInspector(ProcessDebugger* debugger) {
            ImGui::Text("Inspector");
            ImGui::Separator();

            if (!m_selectedAddr) {
                ImGui::TextDisabled("Select a byte...");
                return;
            }

            ImGui::Text("Address: 0x%p", m_selectedAddr);
            ImGui::Separator();

            if (debugger->ReadMemoryChunk(m_currentPid, m_selectedAddr, 8, m_inspectorBuf)) {
                auto DrawInput = [&](const char* label, ImGuiDataType type, void* dataPtr, size_t size) {
                    ImGui::SetNextItemWidth(120);
                    // Push ID to allow multiple inputs with same label (if ever needed)
                    ImGui::PushID(label);
                    if (ImGui::InputScalar(label, type, dataPtr)) {
                        if (debugger->WriteMemory(m_currentPid, m_selectedAddr, dataPtr, size)) m_statusMsg = "Written!";
                        else m_statusMsg = "Write Failed";
                    }
                    ImGui::PopID();
                    };

                DrawInput("Int8", ImGuiDataType_S8, &m_inspectorBuf[0], 1);
                DrawInput("UInt8", ImGuiDataType_U8, &m_inspectorBuf[0], 1);
                DrawInput("Int16", ImGuiDataType_S16, m_inspectorBuf, 2);
                DrawInput("UInt16", ImGuiDataType_U16, m_inspectorBuf, 2);
                DrawInput("Int32", ImGuiDataType_S32, m_inspectorBuf, 4);
                DrawInput("UInt32", ImGuiDataType_U32, m_inspectorBuf, 4);
                DrawInput("Float", ImGuiDataType_Float, m_inspectorBuf, 4);
                DrawInput("Int64", ImGuiDataType_S64, m_inspectorBuf, 8);
                DrawInput("UInt64", ImGuiDataType_U64, m_inspectorBuf, 8);
                DrawInput("Double", ImGuiDataType_Double, m_inspectorBuf, 8);
            }
            else {
                ImGui::TextColored(ImVec4(1, 0, 0, 1), "Read Failed");
            }

            ImGui::Separator();
            if (ImGui::Button("Copy Address", ImVec2(-1, 0))) {
                std::stringstream ss; ss << "0x" << std::hex << (uintptr_t)m_selectedAddr;
                ImGui::SetClipboardText(ss.str().c_str());
            }
        }

        std::string FormatSize(size_t bytes) {
            if (bytes > 1024 * 1024) { char buf[32]; sprintf_s(buf, "%.2f MB", bytes / (1024.0 * 1024.0)); return buf; }
            if (bytes > 1024) { char buf[32]; sprintf_s(buf, "%.2f KB", bytes / 1024.0); return buf; }
            return std::to_string(bytes) + " B";
        }
    };
}