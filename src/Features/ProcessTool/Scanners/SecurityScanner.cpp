#include "SecurityScanner.h"
#include <algorithm>

namespace Features::ProcessTool::Scanners {

    std::string SecurityScanner::ScanProcess(DWORD pid, ProcessDebugger& debugger) {
        std::vector<std::string> suspiciousMods = debugger.GetSuspiciousModules(pid);
        return suspiciousMods.empty() ? "" : "[SUSPICIOUS MODULES]";
    }

    std::string SecurityScanner::AnalyzeThreads(DWORD pid, PSYSTEM_PROCESS_INFORMATION pInfo, ProcessDebugger& debugger) {
        if (pInfo->NumberOfThreads == 0) return "";

        std::string alerts = "";
        std::vector<ModuleRange> modules = debugger.GetModuleRanges(pid);

        if (!modules.empty()) {
            for (ULONG i = 0; i < pInfo->NumberOfThreads; i++) {
                PVOID startAddr = pInfo->Threads[i].StartAddress;
                bool isBacked = false;
                for (const auto& mod : modules) {
                    if (startAddr >= mod.Start && startAddr < mod.End()) { isBacked = true; break; }
                }

                if (!isBacked) {
                    MEMORY_BASIC_INFORMATION mbi = { 0 };
                    if (debugger.GetMemoryInfo(pid, startAddr, mbi)) {
                        if (mbi.Type == MEM_IMAGE || mbi.Type == MEM_MAPPED) continue;
                        if (mbi.Type == MEM_PRIVATE) {
                            if (mbi.Protect == PAGE_EXECUTE_READWRITE) {
                                if (alerts.find("RWX") == std::string::npos) alerts += "[RWX CODE] ";
                            }
                            else if (mbi.Protect == PAGE_EXECUTE_READ) {
                                if (alerts.find("RX") == std::string::npos) alerts += "[UNBACKED RX] ";
                            }
                        }
                    }
                }
            }
        }
        return alerts;
    }

    std::string SecurityScanner::CheckParentHierarchy(const std::string& name, const std::string& parent) {
        std::string lowerName = name;
        std::transform(lowerName.begin(), lowerName.end(), lowerName.begin(), ::tolower);
        std::string lowerParent = parent;
        std::transform(lowerParent.begin(), lowerParent.end(), lowerParent.begin(), ::tolower);

        if (lowerName == "svchost.exe" && lowerParent != "services.exe") return " [SUSP PARENT]";
        if (lowerName == "lsass.exe" && lowerParent != "wininit.exe") return " [SUSP PARENT]";
        if (lowerName == "services.exe" && lowerParent != "wininit.exe") return " [SUSP PARENT]";
        return "";
    }
}