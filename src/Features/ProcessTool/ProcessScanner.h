#pragma once
#include <vector>
#include <string>
#include <algorithm>
#include <unordered_map>
#include "../../Win32/Win32Defines.h"
#include "../../Win32/NtApiDefs.h" // Uses the shared definitions
#include "../../Engine/Core/Utils.h"

namespace Features::ProcessTool {

    struct ProcessInfo {
        DWORD pid;
        DWORD parentPid;
        LONG priority;
        std::string name;
        DWORD threadCount;
        SIZE_T memoryUsageBytes;
        double cpuPercent;
    };

    struct GlobalStats {
        double cpuUsagePercent;
        SIZE_T usedMemory;
        SIZE_T totalMemory;
    };

    const ULONG SystemProcessInformation = 5;

    class ProcessScanner {
    private:
        struct CpuHistory {
            ULONGLONG totalTime;
            ULONGLONG timestamp;
            bool valid;
        };

        struct ProcessContext {
            CpuHistory cpuHistory;
            bool visited;
            std::string cachedName; // Cache name to avoid re-parsing

            ProcessContext() : visited(false), cpuHistory{ 0, 0, false } {}
        };

        std::unordered_map<DWORD, ProcessContext> m_contexts;
        std::vector<ProcessInfo> m_resultsBuffer;
        std::vector<BYTE> m_buffer;

        PNtQuerySystemInformation _NtQuerySystemInformation = nullptr;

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

                // --- CHANGE: Hide System Idle Process (PID 0) ---
                if (pid == 0) {
                    // IMPORTANT: We must still advance the pointer before skipping!
                    if (pInfo->NextEntryOffset == 0) break;
                    pPtr += pInfo->NextEntryOffset;
                    continue;
                }

                // Get or create context
                auto& ctx = m_contexts[pid];
                ctx.visited = true;

                // Name Optimization
                if (ctx.cachedName.empty()) {
                    if (pInfo->ImageName.Buffer && pInfo->ImageName.Length > 0) {
                        std::wstring wName(pInfo->ImageName.Buffer, pInfo->ImageName.Length / sizeof(WCHAR));
                        ctx.cachedName = Engine::Core::StringUtils::WideToUtf8(wName);
                    }
                    else {
                        // PID 0 is handled above, so this handles PID 4 or others
                        ctx.cachedName = (pid == 4) ? "System" : "<Unknown>";
                    }
                }

                ULONGLONG procTime = pInfo->KernelTime.QuadPart + pInfo->UserTime.QuadPart;
                double cpu = CalculateCpuUsage(ctx, procTime, currentWallClock);

                m_resultsBuffer.push_back({
                    pid,
                    (DWORD)(uintptr_t)pInfo->InheritedFromUniqueProcessId,
                    (LONG)pInfo->BasePriority,
                    ctx.cachedName,
                    (DWORD)pInfo->NumberOfThreads,
                    pInfo->WorkingSetSize,
                    cpu
                    });

                if (pInfo->NextEntryOffset == 0) break;
                pPtr += pInfo->NextEntryOffset;
            }

            // Cleanup
            auto it = m_contexts.begin();
            while (it != m_contexts.end()) {
                if (!it->second.visited) it = m_contexts.erase(it);
                else ++it;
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
                    ::GetProcAddress(hNtDll, "NtQuerySystemInformation")
                    );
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
    };
}