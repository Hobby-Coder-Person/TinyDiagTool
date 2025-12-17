#pragma once
#include <vector>
#include <string>
#include <filesystem>
#include <thread>
#include <future>
#include <atomic>
#include <algorithm> 
#include <cctype> 
#include "../../Win32/Win32Defines.h"
#include "../../Win32/NtApiDefs.h"
#include "../../Engine/Core/Utils.h"

// Network headers
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <tcpestats.h>
#include <psapi.h> 

// DbgHelp for MiniDumps
#include <dbghelp.h>
#pragma comment(lib, "dbghelp.lib")

#pragma comment(lib, "Psapi.lib")
#pragma comment(lib, "iphlpapi.lib")
#pragma comment(lib, "ws2_32.lib")

namespace Features::ProcessTool {

    struct HandleInfo {
        std::string type;
        std::string name;
        USHORT value = 0;
        DWORD pid = 0;
    };

    struct NetworkConnectionInfo {
        std::string LocalAddress;
        std::string RemoteAddress;
        std::string State;
        std::string Protocol;
    };

    struct ProcessMemoryRegion {
        PVOID BaseAddress = nullptr;
        SIZE_T RegionSize = 0;
        DWORD Protect = 0;
        DWORD State = 0;
        DWORD Type = 0;
        std::string ProtectionStr;
    };

    struct StringMatch {
        PVOID Address;
        std::string Value;
    };

    struct ModuleRange {
        PVOID Start;
        SIZE_T Size;
        std::string Name;
        PVOID End() const { return (BYTE*)Start + Size; }
    };

    const ULONG SystemHandleInformation = 16;
    const ULONG ObjectNameInformation = 1;

    class ProcessDebugger {
    private:
        PNtQuerySystemInformation _NtQuerySystemInformation = nullptr;
        PNtQueryObject _NtQueryObject = nullptr;
        PNtSuspendProcess _NtSuspendProcess = nullptr;
        PNtResumeProcess _NtResumeProcess = nullptr;
        PNtQueryInformationProcess _NtQueryInformationProcess = nullptr;
        bool _ApiInitialized = false;

    public:
        ProcessDebugger() {
            InitNativeApi();
        }

        void InitNativeApi() {
            if (_ApiInitialized) return;
            HMODULE hNtDll = ::GetModuleHandleW(L"ntdll.dll");
            if (hNtDll) {
                _NtQuerySystemInformation = reinterpret_cast<PNtQuerySystemInformation>(::GetProcAddress(hNtDll, "NtQuerySystemInformation"));
                _NtQueryObject = reinterpret_cast<PNtQueryObject>(::GetProcAddress(hNtDll, "NtQueryObject"));
                _NtSuspendProcess = reinterpret_cast<PNtSuspendProcess>(::GetProcAddress(hNtDll, "NtSuspendProcess"));
                _NtResumeProcess = reinterpret_cast<PNtResumeProcess>(::GetProcAddress(hNtDll, "NtResumeProcess"));
                _NtQueryInformationProcess = reinterpret_cast<PNtQueryInformationProcess>(::GetProcAddress(hNtDll, "NtQueryInformationProcess"));
            }
            _ApiInitialized = true;
        }

        bool ReadMemoryChunk(DWORD pid, PVOID address, size_t size, void* buffer) {
            HANDLE hProcess = ::OpenProcess(PROCESS_VM_READ, FALSE, pid);
            if (!hProcess) return false;

            SIZE_T bytesRead = 0;
            BOOL result = ::ReadProcessMemory(hProcess, address, buffer, size, &bytesRead);

            ::CloseHandle(hProcess);
            return (result && bytesRead == size);
        }

        bool WriteMemory(DWORD pid, PVOID address, const void* buffer, size_t size) {
            HANDLE hProcess = ::OpenProcess(PROCESS_VM_WRITE | PROCESS_VM_OPERATION, FALSE, pid);
            if (!hProcess) return false;

            SIZE_T bytesWritten = 0;
            BOOL result = ::WriteProcessMemory(hProcess, address, buffer, size, &bytesWritten);

            ::CloseHandle(hProcess);
            return (result && bytesWritten == size);
        }

        bool GetMemoryInfo(DWORD pid, PVOID address, MEMORY_BASIC_INFORMATION& mbi) {
            HANDLE hProcess = ::OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, pid);
            if (!hProcess) return false;

            bool success = (::VirtualQueryEx(hProcess, address, &mbi, sizeof(mbi)) != 0);
            ::CloseHandle(hProcess);
            return success;
        }

        std::vector<StringMatch> ScanStrings(DWORD pid, const std::string& filter = "", size_t minLength = 4) {
            std::vector<StringMatch> results;
            HANDLE hProcess = ::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid);
            if (!hProcess) return results;

            std::vector<ProcessMemoryRegion> regions = ScanMemory(pid);

            const size_t CHUNK_SIZE = 64 * 1024;
            std::vector<BYTE> buffer(CHUNK_SIZE);

            std::string lowerFilter = filter;
            std::transform(lowerFilter.begin(), lowerFilter.end(), lowerFilter.begin(), ::tolower);
            bool useFilter = !lowerFilter.empty();

            for (const auto& region : regions) {
                if (region.State != MEM_COMMIT) continue;
                if (region.Protect == PAGE_NOACCESS || region.Protect & PAGE_GUARD) continue;

                BYTE* currentPtr = (BYTE*)region.BaseAddress;
                BYTE* endPtr = currentPtr + region.RegionSize;

                while (currentPtr < endPtr) {
                    // [FIX] Wrapped std::min in parentheses to prevent macro expansion error C2589
                    size_t readSize = (std::min)((size_t)(endPtr - currentPtr), CHUNK_SIZE);
                    SIZE_T bytesRead = 0;

                    if (::ReadProcessMemory(hProcess, currentPtr, buffer.data(), readSize, &bytesRead) && bytesRead > 0) {

                        size_t strStartIdx = 0;
                        bool inString = false;

                        for (size_t i = 0; i < bytesRead; i++) {
                            bool isPrintable = std::isprint(static_cast<unsigned char>(buffer[i]));

                            if (isPrintable) {
                                if (!inString) {
                                    inString = true;
                                    strStartIdx = i;
                                }
                            }
                            else {
                                if (inString) {
                                    inString = false;
                                    size_t len = i - strStartIdx;

                                    if (len >= minLength) {
                                        bool match = true;

                                        if (useFilter) {
                                            if (len < lowerFilter.size()) {
                                                match = false;
                                            }
                                            else {
                                                bool found = false;
                                                for (size_t k = 0; k <= len - lowerFilter.size(); ++k) {
                                                    bool subMatch = true;
                                                    for (size_t j = 0; j < lowerFilter.size(); ++j) {
                                                        if (std::tolower(static_cast<unsigned char>(buffer[strStartIdx + k + j])) != lowerFilter[j]) {
                                                            subMatch = false;
                                                            break;
                                                        }
                                                    }
                                                    if (subMatch) {
                                                        found = true;
                                                        break;
                                                    }
                                                }
                                                match = found;
                                            }
                                        }

                                        if (match) {
                                            std::string foundStr((char*)&buffer[strStartIdx], len);
                                            results.push_back({ currentPtr + strStartIdx, std::move(foundStr) });
                                        }
                                    }
                                }
                            }
                        }

                        if (inString) {
                            size_t len = bytesRead - strStartIdx;
                            if (len >= minLength) {
                                bool match = true;
                                if (useFilter) {
                                    if (len < lowerFilter.size()) match = false;
                                    else {
                                        bool found = false;
                                        for (size_t k = 0; k <= len - lowerFilter.size(); ++k) {
                                            bool subMatch = true;
                                            for (size_t j = 0; j < lowerFilter.size(); ++j) {
                                                if (std::tolower(static_cast<unsigned char>(buffer[strStartIdx + k + j])) != lowerFilter[j]) {
                                                    subMatch = false;
                                                    break;
                                                }
                                            }
                                            if (subMatch) { found = true; break; }
                                        }
                                        match = found;
                                    }
                                }

                                if (match) {
                                    std::string foundStr((char*)&buffer[strStartIdx], len);
                                    results.push_back({ currentPtr + strStartIdx, std::move(foundStr) });
                                }
                            }
                        }
                    }
                    currentPtr += readSize;
                }
            }
            ::CloseHandle(hProcess);
            return results;
        }

        bool CreateDump(DWORD pid, const std::string& outputPath, bool fullMem) {
            HANDLE hFile = ::CreateFileA(outputPath.c_str(), GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
            if (hFile == INVALID_HANDLE_VALUE) return false;

            HANDLE hProcess = ::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid);
            if (!hProcess) {
                ::CloseHandle(hFile);
                return false;
            }

            MINIDUMP_TYPE dumpType = fullMem ? MiniDumpWithFullMemory : MiniDumpNormal;
            BOOL result = ::MiniDumpWriteDump(hProcess, pid, hFile, dumpType, NULL, NULL, NULL);

            ::CloseHandle(hProcess);
            ::CloseHandle(hFile);
            return (result == TRUE);
        }

        std::vector<ProcessMemoryRegion> ScanMemory(DWORD pid) {
            std::vector<ProcessMemoryRegion> regions;
            HANDLE hProcess = ::OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, pid);
            if (!hProcess) return regions;

            MEMORY_BASIC_INFORMATION mbi = { 0 };
            unsigned char* addr = 0;

            while (::VirtualQueryEx(hProcess, addr, &mbi, sizeof(mbi))) {
                ProcessMemoryRegion info;
                info.BaseAddress = mbi.BaseAddress;
                info.RegionSize = mbi.RegionSize;
                info.Protect = mbi.Protect;
                info.State = mbi.State;
                info.Type = mbi.Type;

                bool isPrivate = (mbi.Type == MEM_PRIVATE);
                bool isExecutable = (mbi.Protect == PAGE_EXECUTE_READ || mbi.Protect == PAGE_EXECUTE_READWRITE);
                bool isRWX = (mbi.Protect == PAGE_EXECUTE_READWRITE);

                if (isPrivate && isExecutable) {
                    if (isRWX) info.ProtectionStr = "[!!] PRIVATE RWX (Shellcode?)";
                    else info.ProtectionStr = "[!] PRIVATE RX (Reflective DLL?)";
                }
                else if (isRWX) info.ProtectionStr = "RWX (Suspicious)";
                else if (mbi.Protect == PAGE_EXECUTE_READ) info.ProtectionStr = "RX (Code)";
                else if (mbi.Protect == PAGE_READWRITE) info.ProtectionStr = "RW (Data)";
                else if (mbi.Protect == PAGE_READONLY) info.ProtectionStr = "R (ReadOnly)";
                else if (mbi.Protect == PAGE_NOACCESS) info.ProtectionStr = "NA";
                else info.ProtectionStr = "Other";

                if (mbi.State == MEM_COMMIT) regions.push_back(info);
                addr += mbi.RegionSize;
            }

            ::CloseHandle(hProcess);
            return regions;
        }

        std::vector<std::string> GetProcessPrivileges(DWORD pid) {
            std::vector<std::string> privs;
            HANDLE hProcess = ::OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, pid);
            if (!hProcess) return privs;

            HANDLE hToken;
            if (::OpenProcessToken(hProcess, TOKEN_QUERY, &hToken)) {
                DWORD len = 0;
                ::GetTokenInformation(hToken, TokenPrivileges, nullptr, 0, &len);

                if (GetLastError() == ERROR_INSUFFICIENT_BUFFER) {
                    std::vector<BYTE> buffer(len);
                    if (::GetTokenInformation(hToken, TokenPrivileges, buffer.data(), len, &len)) {
                        auto* pPrivs = reinterpret_cast<TOKEN_PRIVILEGES*>(buffer.data());
                        for (DWORD i = 0; i < pPrivs->PrivilegeCount; i++) {
                            char name[256];
                            DWORD nameLen = sizeof(name);
                            if (::LookupPrivilegeNameA(NULL, &pPrivs->Privileges[i].Luid, name, &nameLen)) {
                                std::string sName = name;
                                std::string status = (pPrivs->Privileges[i].Attributes & SE_PRIVILEGE_ENABLED) ? "(Enabled)" : "(Disabled)";
                                privs.push_back(sName + " " + status);
                            }
                        }
                    }
                }
                ::CloseHandle(hToken);
            }
            ::CloseHandle(hProcess);
            return privs;
        }

        std::vector<std::string> GetSuspiciousModules(DWORD pid) {
            std::vector<std::string> suspicious;
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid));
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) {
                hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid));
            }
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) return suspicious;

            HMODULE hMods[1024];
            DWORD cbNeeded;
            if (::EnumProcessModules(hProcess.get(), hMods, sizeof(hMods), &cbNeeded)) {
                for (unsigned int i = 0; i < (cbNeeded / sizeof(HMODULE)); i++) {
                    char szModName[MAX_PATH];
                    if (::GetModuleFileNameExA(hProcess.get(), hMods[i], szModName, sizeof(szModName))) {
                        std::string path = szModName;
                        std::string lowerPath = path;
                        std::transform(lowerPath.begin(), lowerPath.end(), lowerPath.begin(), ::tolower);

                        bool isSuspicious = false;
                        if (lowerPath.find("\\appdata\\") != std::string::npos) isSuspicious = true;
                        if (lowerPath.find("\\temp\\") != std::string::npos) isSuspicious = true;
                        if (lowerPath.find("\\users\\public\\") != std::string::npos) isSuspicious = true;

                        if (isSuspicious) suspicious.push_back(path);
                    }
                }
            }
            return suspicious;
        }

        std::vector<ModuleRange> GetModuleRanges(DWORD pid) {
            std::vector<ModuleRange> ranges;
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid));

            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) {
                hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid));
            }
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) return ranges;

            HMODULE hMods[1024];
            DWORD cbNeeded;
            if (::EnumProcessModulesEx(hProcess.get(), hMods, sizeof(hMods), &cbNeeded, LIST_MODULES_ALL)) {
                for (unsigned int i = 0; i < (cbNeeded / sizeof(HMODULE)); i++) {
                    MODULEINFO modInfo;
                    if (::GetModuleInformation(hProcess.get(), hMods[i], &modInfo, sizeof(modInfo))) {
                        char szModName[MAX_PATH];
                        std::string name = "<Unknown>";
                        if (::GetModuleFileNameExA(hProcess.get(), hMods[i], szModName, sizeof(szModName))) {
                            name = szModName;
                        }
                        ranges.push_back({ modInfo.lpBaseOfDll, modInfo.SizeOfImage, name });
                    }
                }
            }
            return ranges;
        }

        std::vector<std::pair<std::string, std::string>> GetEnvironment(DWORD pid) {
            std::vector<std::pair<std::string, std::string>> envVars;
            if (!_NtQueryInformationProcess) return envVars;

            HANDLE hProcess = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid);
            if (!hProcess) return envVars;

            PROCESS_BASIC_INFORMATION pbi = { 0 };
            ULONG len;
            NTSTATUS status = _NtQueryInformationProcess(hProcess, ProcessBasicInformation, &pbi, sizeof(pbi), &len);

            if (status == STATUS_SUCCESS && pbi.PebBaseAddress) {
                PVOID paramsAddress = nullptr;
                SIZE_T bytesRead;
                if (ReadProcessMemory(hProcess, (char*)pbi.PebBaseAddress + 0x20, &paramsAddress, sizeof(paramsAddress), &bytesRead) && paramsAddress) {
                    PVOID envBlock = nullptr;
                    if (ReadProcessMemory(hProcess, (char*)paramsAddress + 0x80, &envBlock, sizeof(envBlock), &bytesRead) && envBlock) {
                        const int MAX_ENV_SIZE = 64 * 1024;
                        std::vector<WCHAR> buffer(MAX_ENV_SIZE);
                        if (ReadProcessMemory(hProcess, envBlock, buffer.data(), MAX_ENV_SIZE * sizeof(WCHAR), &bytesRead)) {
                            WCHAR* ptr = buffer.data();
                            while (*ptr) {
                                std::wstring line(ptr);
                                if (line.empty()) break;
                                std::string lineUtf8 = Engine::Core::StringUtils::WideToUtf8(line);
                                size_t eqPos = lineUtf8.find('=');
                                if (eqPos != std::string::npos && eqPos > 0) {
                                    envVars.push_back({ lineUtf8.substr(0, eqPos), lineUtf8.substr(eqPos + 1) });
                                }
                                ptr += line.length() + 1;
                            }
                        }
                    }
                }
            }
            CloseHandle(hProcess);
            return envVars;
        }

        bool SetProcessFrozen(DWORD pid, bool freeze) {
            if (pid == ::GetCurrentProcessId()) return false;
            if (freeze && !_NtSuspendProcess) return false;
            if (!freeze && !_NtResumeProcess) return false;

            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_SUSPEND_RESUME, FALSE, pid));
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) return false;

            NTSTATUS status = freeze ? _NtSuspendProcess(hProcess.get()) : _NtResumeProcess(hProcess.get());
            return (status == STATUS_SUCCESS);
        }

        bool CloseRemoteHandle(DWORD pid, HANDLE handleValue) {
            HANDLE hProcess = ::OpenProcess(PROCESS_DUP_HANDLE, FALSE, pid);
            if (!hProcess) return false;

            HANDLE hDup = nullptr;
            bool success = ::DuplicateHandle(hProcess, handleValue, ::GetCurrentProcess(), &hDup, 0, FALSE, DUPLICATE_CLOSE_SOURCE);

            if (success) ::CloseHandle(hDup);
            ::CloseHandle(hProcess);
            return success;
        }

        bool SetPriority(DWORD pid, DWORD priorityClass) {
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_SET_INFORMATION, FALSE, pid));
            if (hProcess && hProcess.get() != INVALID_HANDLE_VALUE) {
                return ::SetPriorityClass(hProcess.get(), priorityClass);
            }
            return false;
        }

        bool SetAffinity(DWORD pid, DWORD_PTR mask) {
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_SET_INFORMATION, FALSE, pid));
            if (hProcess && hProcess.get() != INVALID_HANDLE_VALUE) {
                return ::SetProcessAffinityMask(hProcess.get(), mask);
            }
            return false;
        }

        std::vector<std::string> GetModules(DWORD pid) {
            std::vector<std::string> modules;
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid));
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) {
                hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid));
            }
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) return modules;

            HMODULE hMods[1024];
            DWORD cbNeeded;
            if (::EnumProcessModules(hProcess.get(), hMods, sizeof(hMods), &cbNeeded)) {
                for (unsigned int i = 0; i < (cbNeeded / sizeof(HMODULE)); i++) {
                    char szModName[MAX_PATH];
                    if (::GetModuleFileNameExA(hProcess.get(), hMods[i], szModName, sizeof(szModName))) {
                        modules.emplace_back(szModName);
                    }
                }
            }
            return modules;
        }

        std::vector<HandleInfo> GetHandles(DWORD pid) {
            return ScanHandles(pid, "");
        }

        std::vector<HandleInfo> FindHandlesForResource(const std::string& subString) {
            return ScanHandles(0, subString);
        }

        std::vector<NetworkConnectionInfo> GetProcessConnections(DWORD pid) {
            std::vector<NetworkConnectionInfo> results;
            ULONG size = sizeof(MIB_TCPTABLE_OWNER_PID);

#pragma warning(push)
#pragma warning(disable: 28020) 
            if (GetExtendedTcpTable(NULL, &size, FALSE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) == ERROR_INSUFFICIENT_BUFFER) {
                std::vector<BYTE> buf(size);
                if (GetExtendedTcpTable(buf.data(), &size, FALSE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) == NO_ERROR) {
                    auto* table = reinterpret_cast<PMIB_TCPTABLE_OWNER_PID>(buf.data());
                    for (DWORD i = 0; i < table->dwNumEntries; i++) {
                        if (table->table[i].dwOwningPid == pid) results.push_back(FormatTcp4(table->table[i]));
                    }
                }
            }

            size = sizeof(MIB_UDPTABLE_OWNER_PID);
            if (GetExtendedUdpTable(NULL, &size, FALSE, AF_INET, UDP_TABLE_OWNER_PID, 0) == ERROR_INSUFFICIENT_BUFFER) {
                std::vector<BYTE> buf(size);
                if (GetExtendedUdpTable(buf.data(), &size, FALSE, AF_INET, UDP_TABLE_OWNER_PID, 0) == NO_ERROR) {
                    auto* table = reinterpret_cast<PMIB_UDPTABLE_OWNER_PID>(buf.data());
                    for (DWORD i = 0; i < table->dwNumEntries; i++) {
                        if (table->table[i].dwOwningPid == pid) results.push_back(FormatUdp4(table->table[i]));
                    }
                }
            }
#pragma warning(pop)
            return results;
        }

    private:
        std::vector<HandleInfo> ScanHandles(DWORD targetPid, const std::string& nameFilter) {
            std::vector<HandleInfo> results;
            if (!_NtQuerySystemInformation || !_NtQueryObject) return results;

            ULONG size = 0x10000;
            std::vector<BYTE> buffer(size);
            while (_NtQuerySystemInformation(SystemHandleInformation, buffer.data(), size, &size) == STATUS_INFO_LENGTH_MISMATCH) {
                size *= 2;
                buffer.resize(size);
            }

            auto* handleInfo = reinterpret_cast<SYSTEM_HANDLE_INFORMATION*>(buffer.data());
            std::string filterLower = nameFilter;
            std::transform(filterLower.begin(), filterLower.end(), filterLower.begin(), ::tolower);
            bool hasFilter = !filterLower.empty();

            for (ULONG i = 0; i < handleInfo->NumberOfHandles; i++) {
                auto& entry = handleInfo->Handles[i];
                if (targetPid != 0 && entry.UniqueProcessId != targetPid) continue;

                HANDLE hProcess = ::OpenProcess(PROCESS_DUP_HANDLE, FALSE, entry.UniqueProcessId);
                if (!hProcess) continue;

                HANDLE hDup = nullptr;
                if (::DuplicateHandle(hProcess, (HANDLE)(uintptr_t)entry.HandleValue, ::GetCurrentProcess(), &hDup, 0, FALSE, DUPLICATE_SAME_ACCESS)) {
                    std::wstring wName = QueryObjectNameWithTimeout(hDup);

                    if (!wName.empty()) {
                        std::string name = Engine::Core::StringUtils::WideToUtf8(wName);
                        if (hasFilter) {
                            std::string nameLower = name;
                            std::transform(nameLower.begin(), nameLower.end(), nameLower.begin(), ::tolower);
                            if (nameLower.find(filterLower) == std::string::npos) {
                                ::CloseHandle(hDup);
                                ::CloseHandle(hProcess);
                                continue;
                            }
                        }
                        results.push_back({ "Unknown", name, entry.HandleValue, (DWORD)entry.UniqueProcessId });
                    }
                    ::CloseHandle(hDup);
                }
                ::CloseHandle(hProcess);
            }
            return results;
        }

        NetworkConnectionInfo FormatTcp4(const MIB_TCPROW_OWNER_PID& row) {
            char local[32], remote[32];
            inet_ntop(AF_INET, &row.dwLocalAddr, local, sizeof(local));
            inet_ntop(AF_INET, &row.dwRemoteAddr, remote, sizeof(remote));
            std::string state;
            switch (row.dwState) {
            case MIB_TCP_STATE_ESTAB: state = "ESTABLISHED"; break;
            case MIB_TCP_STATE_SYN_SENT: state = "SYN_SENT"; break;
            case MIB_TCP_STATE_SYN_RCVD: state = "SYN_RCVD"; break;
            case MIB_TCP_STATE_FIN_WAIT1: state = "FIN_WAIT1"; break;
            case MIB_TCP_STATE_FIN_WAIT2: state = "FIN_WAIT2"; break;
            case MIB_TCP_STATE_TIME_WAIT: state = "TIME_WAIT"; break;
            case MIB_TCP_STATE_CLOSED: state = "CLOSED"; break;
            case MIB_TCP_STATE_LISTEN: state = "LISTEN"; break;
            default: state = "UNKNOWN"; break;
            }
            return { std::string(local) + ":" + std::to_string(ntohs((u_short)row.dwLocalPort)), std::string(remote) + ":" + std::to_string(ntohs((u_short)row.dwRemotePort)), state, "TCP" };
        }

        NetworkConnectionInfo FormatUdp4(const MIB_UDPROW_OWNER_PID& row) {
            char local[32];
            inet_ntop(AF_INET, &row.dwLocalAddr, local, sizeof(local));
            return { std::string(local) + ":" + std::to_string(ntohs((u_short)row.dwLocalPort)), "*.*", "N/A", "UDP" };
        }

        std::wstring QueryObjectNameWithTimeout(HANDLE hDup) {
            struct SharedState {
                std::wstring result;
                bool done = false;
                std::mutex mtx;
                std::condition_variable cv;
            };
            auto state = std::make_shared<SharedState>();

            auto func = [this, hDup, state]() {
                ULONG nameSize = 0x2000;
                std::vector<BYTE> nameBuffer(nameSize);
                ULONG retSize = 0;
                NTSTATUS status = _NtQueryObject(hDup, ObjectNameInformation, nameBuffer.data(), nameSize, &retSize);
                std::lock_guard<std::mutex> lock(state->mtx);
                if (status == STATUS_SUCCESS) {
                    auto* pName = reinterpret_cast<OBJECT_NAME_INFORMATION*>(nameBuffer.data());
                    if (pName->Name.Buffer && pName->Name.Length > 0) {
                        state->result = std::wstring(pName->Name.Buffer, pName->Name.Length / sizeof(WCHAR));
                    }
                }
                state->done = true;
                state->cv.notify_one();
                };

            std::thread(func).detach();
            std::unique_lock<std::mutex> lock(state->mtx);
            if (state->cv.wait_for(lock, std::chrono::milliseconds(50), [&] { return state->done; })) {
                return state->result;
            }
            return L"";
        }
    };
}