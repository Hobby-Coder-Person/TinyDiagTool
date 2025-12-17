#pragma once
#include <string>
#include <vector>
#include "../../Win32/NtApiDefs.h"
#include "../ProcessDebugger.h"

namespace Features::ProcessTool::Scanners {
    class SecurityScanner {
    public:
        // Returns alert string (e.g. "[RWX CODE]")
        static std::string ScanProcess(DWORD pid, ProcessDebugger& debugger);
        static std::string AnalyzeThreads(DWORD pid, PSYSTEM_PROCESS_INFORMATION pInfo, ProcessDebugger& debugger);
        static std::string CheckParentHierarchy(const std::string& name, const std::string& parent);
    };
}