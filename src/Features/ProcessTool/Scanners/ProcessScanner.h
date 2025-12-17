#pragma once
#include <vector>
#include <string>
#include <algorithm>
#include <unordered_map>
#include "../../Win32/Win32Defines.h"
#include "../../Win32/NtApiDefs.h"
#include "../../Engine/Core/Utils.h"
#include "../ProcessDebugger.h"

// New Scanners
#include "NetworkScanner.h"
#include "SecurityScanner.h"

namespace Features::ProcessTool::Scanners {

    struct ProcessInfo {
        DWORD pid = 0;
        DWORD parentPid = 0;
        LONG priority = 0;
        std::string name;
        DWORD threadCount = 0;
        SIZE_T memoryUsageBytes = 0;
        double cpuPercent = 0.0;
        ULONGLONG diskBytesRead = 0;
        ULONGLONG diskBytesWrite = 0;
        double diskReadRate = 0.0;
        double diskWriteRate = 0.0;
        int networkConnections = 0;
        std::string user;
        std::string commandLine;
        std::string fullPath;
        std::string parentName;
    };

    struct GlobalStats {
        double cpuUsagePercent = 0.0;
        SIZE_T usedMemory = 0;
        SIZE_T totalMemory = 0;
    };

    const ULONG SystemProcessInformation = 5;

    class ProcessScanner {
    private:
        struct CpuHistory {
            ULONGLONG totalTime = 0;
            ULONGLONG timestamp = 0;
            bool valid = false;
        };

        struct IoHistory {
            ULONGLONG lastRead = 0;
            ULONGLONG lastWrite = 0;
            ULONGLONG timestamp = 0;
            bool valid = false;
        };

        struct ProcessContext {
            CpuHistory cpuHistory;
            IoHistory ioHistory;
            bool visited;
            std::string cachedName;
            std::string cachedUser;
            std::string cachedCommandLine;
            std::string cachedFullPath;
            std::string securityAlert;
            bool staticDataFetched;

            ProcessContext() : visited(false), staticDataFetched(false),
                cpuHistory{ 0, 0, false }, ioHistory{ 0, 0, 0, false } {
            }
        };

        std::unordered_map<DWORD, ProcessContext> m_contexts;
        std::vector<ProcessInfo> m_resultsBuffer;
        std::vector<BYTE> m_buffer;

        PNtQuerySystemInformation _NtQuerySystemInformation = nullptr;
        PNtQueryInformationProcess _NtQueryInformationProcess = nullptr;

        ProcessDebugger m_debugger;

        ULONGLONG m_lastSysIdle = 0;
        ULONGLONG m_lastSysKernel = 0;
        ULONGLONG m_lastSysUser = 0;
        double m_currentGlobalCpu = 0.0;
        int m_numProcessors = 1;

    public:
        ProcessScanner() {
            SYSTEM_INFO sysInfo;
            ::GetNativeSystemInfo(&sysInfo);
            m_numProcessors = sysInfo.dwNumberOfProcessors;
            if (m_numProcessors < 1) m_numProcessors = 1;
            m_buffer.resize(128 * 1024);
            InitNtApi();
        }

        const std::vector<ProcessInfo>& Scan() {
            m_resultsBuffer.clear();
            UpdateGlobalCpu();

            // Delegate Network Scanning
            std::unordered_map<DWORD, int> netMap = NetworkScanner::GetNetworkMap();

            if (!_NtQuerySystemInformation) return m_resultsBuffer;

            ULONG returnLength = 0;
            NTSTATUS status = _NtQuerySystemInformation(SystemProcessInformation, m_buffer.data(), (ULONG)m_buffer.size(), &returnLength);

            while (status == STATUS_INFO_LENGTH_MISMATCH) {
                m_buffer.resize(m_buffer.size() * 2);
                status = _NtQuerySystemInformation(SystemProcessInformation, m_buffer.data(), (ULONG)m_buffer.size(), &returnLength);
            }

            if (status != STATUS_SUCCESS) return m_resultsBuffer;

            for (auto& kv : m_contexts) kv.second.visited = false;

            ULONGLONG currentWallClock = GetSystemTimeAsUInt64();
            BYTE* pPtr = m_buffer.data();

            while (true) {
                auto* pInfo = reinterpret_cast<PSYSTEM_PROCESS_INFORMATION>(pPtr);
                DWORD pid = (DWORD)(uintptr_t)pInfo->UniqueProcessId;

                if (pid == 0) {
                    if (pInfo->NextEntryOffset == 0) break;
                    pPtr += pInfo->NextEntryOffset;
                    continue;
                }

                auto& ctx = m_contexts[pid];
                ctx.visited = true;

                if (ctx.cachedName.empty()) {
                    if (pInfo->ImageName.Buffer && pInfo->ImageName.Length > 0) {
                        std::wstring wName(pInfo->ImageName.Buffer, pInfo->ImageName.Length / sizeof(WCHAR));
                        ctx.cachedName = Engine::Core::StringUtils::WideToUtf8(wName);
                    }
                    else {
                        ctx.cachedName = (pid == 4) ? "System" : "<Unknown>";
                    }
                }

                if (!ctx.staticDataFetched && pid != 0 && pid != 4) {
                    FetchStaticData(pid, ctx, pInfo);
                    ctx.staticDataFetched = true;
                }

                ULONGLONG procTime = pInfo->KernelTime.QuadPart + pInfo->UserTime.QuadPart;
                double cpu = CalculateCpuUsage(ctx, procTime, currentWallClock);

                ULONGLONG readBytes = pInfo->ReadTransferCount.QuadPart;
                ULONGLONG writeBytes = pInfo->WriteTransferCount.QuadPart;
                double readRate = 0.0, writeRate = 0.0;
                CalculateIoRate(ctx, readBytes, writeBytes, currentWallClock, readRate, writeRate);

                std::string displayName = ctx.cachedName;
                if (!ctx.securityAlert.empty()) {
                    displayName += " " + ctx.securityAlert;
                }

                // Network Heuristic
                int connCount = netMap[pid];
                if (connCount > 0) {
                    std::string lower = ctx.cachedName;
                    std::transform(lower.begin(), lower.end(), lower.begin(), ::tolower);
                    if (lower == "notepad.exe" || lower == "calc.exe" || lower == "mspaint.exe" || lower == "taskmgr.exe") {
                        displayName += " [UNEXPECTED NETWORK]";
                    }
                }

                m_resultsBuffer.push_back({
                    pid,
                    (DWORD)(uintptr_t)pInfo->InheritedFromUniqueProcessId,
                    (LONG)pInfo->BasePriority,
                    displayName,
                    (DWORD)pInfo->NumberOfThreads,
                    pInfo->WorkingSetSize,
                    cpu,
                    readBytes,
                    writeBytes,
                    readRate,
                    writeRate,
                    connCount,
                    ctx.cachedUser,
                    ctx.cachedCommandLine,
                    ctx.cachedFullPath,
                    ""
                    });

                if (pInfo->NextEntryOffset == 0) break;
                pPtr += pInfo->NextEntryOffset;
            }

            // Cleanup old contexts
            auto it = m_contexts.begin();
            while (it != m_contexts.end()) {
                if (!it->second.visited) it = m_contexts.erase(it);
                else ++it;
            }

            // Post-Processing for Parents
            std::unordered_map<DWORD, std::string> pidToName;
            for (const auto& proc : m_resultsBuffer) pidToName[proc.pid] = proc.name;

            for (auto& proc : m_resultsBuffer) {
                if (pidToName.count(proc.parentPid)) proc.parentName = pidToName[proc.parentPid];
                else proc.parentName = "<Non-Existent>";

                // Delegate Parent Hierarchy Check
                proc.name += SecurityScanner::CheckParentHierarchy(proc.name, proc.parentName);
            }

            return m_resultsBuffer;
        }

        GlobalStats GetGlobalStats() {
            GlobalStats stats = { 0 };
            stats.cpuUsagePercent = m_currentGlobalCpu;
            MEMORYSTATUSEX memInfo;
            memInfo.dwLength = sizeof(MEMORYSTATUSEX);
            if (::GlobalMemoryStatusEx(&memInfo)) {
                stats.totalMemory = memInfo.ullTotalPhys;
                stats.usedMemory = memInfo.ullTotalPhys - memInfo.ullAvailPhys;
            }
            return stats;
        }

        bool Kill(DWORD pid) {
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(
                ::OpenProcess(PROCESS_TERMINATE, FALSE, pid)
            );
            return (hProcess && ::TerminateProcess(hProcess.get(), 1));
        }

    private:
        void InitNtApi() {
            HMODULE hNtDll = ::GetModuleHandleW(L"ntdll.dll");
            if (hNtDll) {
                _NtQuerySystemInformation = reinterpret_cast<PNtQuerySystemInformation>(
                    ::GetProcAddress(hNtDll, "NtQuerySystemInformation"));
                _NtQueryInformationProcess = reinterpret_cast<PNtQueryInformationProcess>(
                    ::GetProcAddress(hNtDll, "NtQueryInformationProcess"));
            }
        }

        void FetchStaticData(DWORD pid, ProcessContext& ctx, PSYSTEM_PROCESS_INFORMATION pInfo) {
            HANDLE hProcess = ::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid);
            if (!hProcess) hProcess = ::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);

            if (hProcess) {
                wchar_t buffer[MAX_PATH];
                DWORD size = MAX_PATH;
                if (::QueryFullProcessImageNameW(hProcess, 0, buffer, &size)) {
                    ctx.cachedFullPath = Engine::Core::StringUtils::WideToUtf8(buffer);
                }

                HANDLE hToken = nullptr;
                if (::OpenProcessToken(hProcess, TOKEN_QUERY, &hToken)) {
                    DWORD len = 0;
                    ::GetTokenInformation(hToken, TokenUser, nullptr, 0, &len);
                    if (GetLastError() == ERROR_INSUFFICIENT_BUFFER) {
                        std::vector<BYTE> tokenBuf(len);
                        if (::GetTokenInformation(hToken, TokenUser, tokenBuf.data(), len, &len)) {
                            PTOKEN_USER pTokenUser = (PTOKEN_USER)tokenBuf.data();
                            SID_NAME_USE sidUse;
                            char name[256] = { 0 };
                            char domain[256] = { 0 };
                            DWORD nameLen = sizeof(name);
                            DWORD domainLen = sizeof(domain);
                            if (::LookupAccountSidA(NULL, pTokenUser->User.Sid, name, &nameLen, domain, &domainLen, &sidUse)) {
                                ctx.cachedUser = std::string(domain) + "\\" + std::string(name);
                            }
                        }
                    }
                    ::CloseHandle(hToken);
                }

                if (_NtQueryInformationProcess) {
                    ULONG retLen = 0;
                    std::vector<BYTE> cmdBuf(2048);
                    NTSTATUS status = _NtQueryInformationProcess(hProcess, ProcessCommandLineInformation, cmdBuf.data(), (ULONG)cmdBuf.size(), &retLen);
                    if (status == STATUS_INFO_LENGTH_MISMATCH || status == 0xC0000023) {
                        cmdBuf.resize(retLen + 2);
                        status = _NtQueryInformationProcess(hProcess, ProcessCommandLineInformation, cmdBuf.data(), (ULONG)cmdBuf.size(), &retLen);
                    }
                    if (status == STATUS_SUCCESS) {
                        PPROCESS_COMMAND_LINE_INFORMATION pCmd = (PPROCESS_COMMAND_LINE_INFORMATION)cmdBuf.data();
                        if (pCmd->CommandLine.Buffer && pCmd->CommandLine.Length > 0) {
                            std::wstring wCmd(pCmd->CommandLine.Buffer, pCmd->CommandLine.Length / sizeof(WCHAR));
                            ctx.cachedCommandLine = Engine::Core::StringUtils::WideToUtf8(wCmd);
                        }
                    }
                }
                ::CloseHandle(hProcess);

                // Delegate DLL Forensics
                std::string modAlert = SecurityScanner::ScanProcess(pid, m_debugger);
                if (!modAlert.empty()) ctx.securityAlert = modAlert;
            }

            // Delegate Thread Analysis
            std::string threadAlert = SecurityScanner::AnalyzeThreads(pid, pInfo, m_debugger);
            if (!threadAlert.empty()) {
                if (!ctx.securityAlert.empty()) ctx.securityAlert += " ";
                ctx.securityAlert += threadAlert;
            }
        }

        ULONGLONG GetSystemTimeAsUInt64() {
            FILETIME ft; ::GetSystemTimeAsFileTime(&ft);
            return (static_cast<ULONGLONG>(ft.dwHighDateTime) << 32) | ft.dwLowDateTime;
        }

        ULONGLONG FileTimeToULL(const FILETIME& ft) {
            return (static_cast<ULONGLONG>(ft.dwHighDateTime) << 32) | ft.dwLowDateTime;
        }

        void UpdateGlobalCpu() {
            FILETIME ftIdle, ftKernel, ftUser;
            if (::GetSystemTimes(&ftIdle, &ftKernel, &ftUser)) {
                ULONGLONG idle = FileTimeToULL(ftIdle);
                ULONGLONG kernel = FileTimeToULL(ftKernel);
                ULONGLONG user = FileTimeToULL(ftUser);
                if (m_lastSysKernel != 0) {
                    ULONGLONG totalSys = (kernel - m_lastSysKernel) + (user - m_lastSysUser);
                    ULONGLONG deltaIdle = idle - m_lastSysIdle;
                    if (totalSys > 0) {
                        m_currentGlobalCpu = ((totalSys - deltaIdle) * 100.0) / (double)totalSys;
                        m_currentGlobalCpu = std::clamp(m_currentGlobalCpu, 0.0, 100.0);
                    }
                }
                m_lastSysIdle = idle; m_lastSysKernel = kernel; m_lastSysUser = user;
            }
        }

        double CalculateCpuUsage(ProcessContext& ctx, ULONGLONG totalProcTime, ULONGLONG currentWallClock) {
            double usage = 0.0;
            if (ctx.cpuHistory.valid) {
                ULONGLONG procDelta = totalProcTime - ctx.cpuHistory.totalTime;
                ULONGLONG timeDelta = currentWallClock - ctx.cpuHistory.timestamp;
                if (timeDelta > 100000) {
                    usage = (100.0 * procDelta) / (double)(timeDelta * m_numProcessors);
                    ctx.cpuHistory.totalTime = totalProcTime;
                    ctx.cpuHistory.timestamp = currentWallClock;
                }
            }
            else {
                ctx.cpuHistory.totalTime = totalProcTime;
                ctx.cpuHistory.timestamp = currentWallClock;
                ctx.cpuHistory.valid = true;
            }
            return std::clamp(usage, 0.0, 100.0);
        }

        void CalculateIoRate(ProcessContext& ctx, ULONGLONG read, ULONGLONG write, ULONGLONG now, double& outReadMB, double& outWriteMB) {
            if (ctx.ioHistory.valid) {
                ULONGLONG timeDelta = now - ctx.ioHistory.timestamp;
                if (timeDelta > 0) {
                    double seconds = (double)timeDelta / 10000000.0;
                    if (seconds > 0.0) {
                        outReadMB = (double)(read - ctx.ioHistory.lastRead) / (1024.0 * 1024.0) / seconds;
                        outWriteMB = (double)(write - ctx.ioHistory.lastWrite) / (1024.0 * 1024.0) / seconds;
                    }
                }
                ctx.ioHistory.lastRead = read;
                ctx.ioHistory.lastWrite = write;
                ctx.ioHistory.timestamp = now;
            }
            else {
                ctx.ioHistory.lastRead = read;
                ctx.ioHistory.lastWrite = write;
                ctx.ioHistory.timestamp = now;
                ctx.ioHistory.valid = true;
                outReadMB = 0.0;
                outWriteMB = 0.0;
            }
        }
    };
}