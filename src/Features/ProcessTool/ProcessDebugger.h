#pragma once
#include <vector>
#include <string>
#include <filesystem>
#include "../../Win32/Win32Defines.h"
#include "../../Win32/NtApiDefs.h" // - Refactored to use shared defs
#include "../../Engine/Core/Utils.h"

#pragma comment(lib, "Psapi.lib")

namespace Features::ProcessTool {

    // High-level structures for the UI (kept separate from raw NT structs)
    struct WindowInfo {
        HWND hwnd;
        std::string title;
        bool isVisible;
    };

    struct HandleInfo {
        std::string type;
        std::string name;
        USHORT value;
    };

    // Definitions for NtQuerySystemInformation/NtQueryObject
    // (Note: The structs themselves are now in NtApiDefs.h)
    const ULONG SystemHandleInformation = 16;
    const ULONG ObjectNameInformation = 1;

    class ProcessDebugger {
    private:
        // Function pointers using types from NtApiDefs.h
        PNtQuerySystemInformation _NtQuerySystemInformation = nullptr;
        PNtQueryObject _NtQueryObject = nullptr;
        PNtSuspendProcess _NtSuspendProcess = nullptr;
        PNtResumeProcess _NtResumeProcess = nullptr;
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
            }
            _ApiInitialized = true;
        }

        bool SetProcessFrozen(DWORD pid, bool freeze) {
            if (pid == ::GetCurrentProcessId()) {
                Engine::Core::Logger::Error("Safety: Cannot suspend self.");
                return false;
            }

            if (freeze && !_NtSuspendProcess) return false;
            if (!freeze && !_NtResumeProcess) return false;

            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(
                ::OpenProcess(PROCESS_SUSPEND_RESUME, FALSE, pid)
            );
            // Fallback
            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) {
                hProcess = Win32::MakeScopedHandle(::OpenProcess(PROCESS_ALL_ACCESS, FALSE, pid));
            }

            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) {
                Engine::Core::Logger::Error("Failed to open process %d", pid);
                return false;
            }

            NTSTATUS status = freeze ? _NtSuspendProcess(hProcess.get()) : _NtResumeProcess(hProcess.get());
            if (status == STATUS_SUCCESS) {
                Engine::Core::Logger::Info("Process %d %s", pid, freeze ? "Suspended" : "Resumed");
                return true;
            }
            return false;
        }

        std::vector<std::string> GetModules(DWORD pid) {
            std::vector<std::string> modules;
            Win32::ScopedHandle hProcess = Win32::MakeScopedHandle(
                ::OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid)
            );

            if (!hProcess || hProcess.get() == INVALID_HANDLE_VALUE) {
                hProcess = Win32::MakeScopedHandle(
                    ::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid)
                );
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
            std::vector<HandleInfo> results;
            if (!_NtQuerySystemInformation || !_NtQueryObject) return results;

            ULONG size = 0x10000;
            std::vector<BYTE> buffer(size);
            while (_NtQuerySystemInformation(SystemHandleInformation, buffer.data(), size, &size) == STATUS_INFO_LENGTH_MISMATCH) {
                size *= 2;
                buffer.resize(size);
            }

            auto* handleInfo = reinterpret_cast<SYSTEM_HANDLE_INFORMATION*>(buffer.data());

            Win32::ScopedHandle hTargetProcess = Win32::MakeScopedHandle(
                ::OpenProcess(PROCESS_DUP_HANDLE, FALSE, pid)
            );
            if (!hTargetProcess || hTargetProcess.get() == INVALID_HANDLE_VALUE) return results;

            for (ULONG i = 0; i < handleInfo->NumberOfHandles; i++) {
                auto& entry = handleInfo->Handles[i];
                if (entry.UniqueProcessId != pid) continue;
                // Skip problematic handles that hang NtQueryObject
                if (entry.GrantedAccess == 0x0012019F) continue;

                HANDLE hDup = nullptr;
                if (::DuplicateHandle(hTargetProcess.get(), (HANDLE)(uintptr_t)entry.HandleValue,
                    ::GetCurrentProcess(), &hDup, 0, FALSE, DUPLICATE_SAME_ACCESS)) {

                    Win32::ScopedHandle hDupScoped = Win32::MakeScopedHandle(hDup);

                    ULONG nameSize = 0x1000;
                    std::vector<BYTE> nameBuffer(nameSize);
                    NTSTATUS status = SafeQueryName(_NtQueryObject, hDup, nameBuffer.data(), nameSize, &nameSize);

                    if (status == STATUS_SUCCESS) {
                        auto* pName = reinterpret_cast<OBJECT_NAME_INFORMATION*>(nameBuffer.data());
                        if (pName->Name.Buffer && pName->Name.Length > 0) {
                            std::wstring wName(pName->Name.Buffer, pName->Name.Length / 2);
                            results.push_back({ "Handle", Engine::Core::StringUtils::WideToUtf8(wName), entry.HandleValue });
                        }
                    }
                }
            }
            return results;
        }

        // Static helpers for Windows (no process handle needed)
        static void SetWindowRect(HWND hwnd, int x, int y, int w, int h) {
            if (::IsWindow(hwnd)) {
                ::SetWindowPos(hwnd, nullptr, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }

        static void SetWindowState(HWND hwnd, int cmd) {
            if (::IsWindow(hwnd)) ::ShowWindowAsync(hwnd, cmd);
        }

        static void SetAlwaysOnTop(HWND hwnd, bool enable) {
            if (::IsWindow(hwnd)) {
                ::SetWindowPos(hwnd, enable ? HWND_TOPMOST : HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }

        static std::vector<WindowInfo> GetWindows(DWORD pid) {
            std::vector<WindowInfo> windows;
            struct EnumData { DWORD targetPid; std::vector<WindowInfo>* list; };
            EnumData data = { pid, &windows };

            ::EnumWindows([](HWND hwnd, LPARAM lParam) -> BOOL {
                auto* pData = reinterpret_cast<EnumData*>(lParam);
                DWORD winPid;
                ::GetWindowThreadProcessId(hwnd, &winPid);
                if (winPid == pData->targetPid) {
                    bool visible = ::IsWindowVisible(hwnd);
                    std::string title;
                    char buf[256];
                    if (GetWindowTextA(hwnd, buf, 256)) title = buf;

                    if (visible || !title.empty()) {
                        pData->list->push_back({ hwnd, title, visible });
                    }
                }
                return TRUE;
                }, (LPARAM)&data);
            return windows;
        }

    private:
        static NTSTATUS SafeQueryName(PNtQueryObject func, HANDLE h, void* buffer, ULONG size, ULONG* retSize) {
            __try {
                return func(h, ObjectNameInformation, buffer, size, retSize);
            }
            __except (EXCEPTION_EXECUTE_HANDLER) {
                return STATUS_ACCESS_VIOLATION;
            }
        }
    };
}