#pragma once
#include <string>
#include <Windows.h>
#include "../../ProcessDebugger.h"
#include "imgui.h"

namespace Features::ProcessTool::Views::Debugger {
    class IDebuggerTab {
    public:
        virtual ~IDebuggerTab() = default;
        virtual std::string GetTitle() const = 0;
        virtual void OnOpen(DWORD pid) = 0;
        virtual void Draw(ProcessDebugger& debugger) = 0;
        virtual void Cleanup() {}
    };
}