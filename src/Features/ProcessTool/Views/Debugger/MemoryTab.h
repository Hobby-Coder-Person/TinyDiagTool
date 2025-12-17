#pragma once
#include "IDebuggerTab.h"
#include "../../MemoryEditor.h"
#include "imgui.h"

namespace Features::ProcessTool::Views::Debugger {

    // Helper struct for ImGui callback
    struct InputTextCallback_UserData {
        std::string* Str;
        ImGuiInputTextCallback ChainCallback;
        void* ChainCallbackUserData;
    };

    class MemoryTab : public IDebuggerTab {
    private:
        DWORD m_pid = 0;
        MemoryEditor m_hexEditor;

        std::vector<ProcessMemoryRegion> m_debugMemory;
        std::vector<StringMatch> m_stringResults;

        std::future<std::vector<ProcessMemoryRegion>> m_futureMemory;
        std::future<std::vector<StringMatch>> m_futureStrings;

        std::atomic<bool> m_loadingMemory{ false };
        std::atomic<bool> m_scanningStrings{ false };

        int m_minStringLen = 5;
        char m_stringSearchBuf[256] = { 0 };
        bool m_allowStringEditing = false;

    public:
        std::string GetTitle() const override { return "Memory"; }
        void OnOpen(DWORD pid) override;
        void Draw(ProcessDebugger& debugger) override;
        void Cleanup() override;

        // Static helpers required by your .cpp
        static int InputTextCallback(ImGuiInputTextCallbackData* data);
        static bool InputTextString(const char* label, std::string* str, ImGuiInputTextFlags flags = 0);
    };
}