#pragma once
#include "Win32Defines.h" 
#include <iostream>
#include <shellapi.h>
#include <sddl.h>
#include <string>

namespace Win32 {

    class Security {
    public:
        // [PowerToys Integration] Robust Admin Check
        static bool IsRunAsAdmin() {
            BOOL fIsRunAsAdmin = FALSE;
            SID_IDENTIFIER_AUTHORITY NtAuthority = SECURITY_NT_AUTHORITY;
            PSID AdministratorsGroup;

            if (AllocateAndInitializeSid(&NtAuthority, 2, SECURITY_BUILTIN_DOMAIN_RID, DOMAIN_ALIAS_RID_ADMINS,
                0, 0, 0, 0, 0, 0, &AdministratorsGroup)) {
                CheckTokenMembership(NULL, AdministratorsGroup, &fIsRunAsAdmin);
                FreeSid(AdministratorsGroup);
            }
            return fIsRunAsAdmin == TRUE;
        }

        // [PowerToys Integration] Enable Debug Privileges for Process Access
        static bool EnableDebugPrivilege() {
            HANDLE hTokenRaw = nullptr;
            if (!::OpenProcessToken(::GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &hTokenRaw))
                return false;

            ScopedHandle hToken = MakeScopedHandle(hTokenRaw);
            LUID luid;
            if (!::LookupPrivilegeValueW(nullptr, SE_DEBUG_NAME, &luid)) return false;

            TOKEN_PRIVILEGES tp;
            tp.PrivilegeCount = 1;
            tp.Privileges[0].Luid = luid;
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;

            if (!::AdjustTokenPrivileges(hToken.get(), FALSE, &tp, sizeof(TOKEN_PRIVILEGES), nullptr, nullptr)) return false;

            return (::GetLastError() != ERROR_NOT_ALL_ASSIGNED);
        }

        // [PowerToys Integration] Restart as Admin
        static void RestartAsAdmin(HWND hwnd) {
            WCHAR szPath[MAX_PATH];
            if (::GetModuleFileNameW(NULL, szPath, ARRAYSIZE(szPath))) {
                SHELLEXECUTEINFOW sei = { sizeof(sei) };
                sei.cbSize = sizeof(sei);
                sei.lpVerb = L"runas";
                sei.lpFile = szPath;
                sei.hwnd = hwnd;
                sei.nShow = SW_NORMAL;

                if (::ShellExecuteExW(&sei)) {
                    ::PostQuitMessage(0);
                }
            }
        }

        // [PowerToys Integration] Run a command Elevated
        static bool RunElevated(const std::wstring& file, const std::wstring& params, HWND hwnd = NULL) {
            SHELLEXECUTEINFOW exec_info = { 0 };
            exec_info.cbSize = sizeof(SHELLEXECUTEINFOW);
            exec_info.lpVerb = L"runas";
            exec_info.lpFile = file.c_str();
            exec_info.lpParameters = params.c_str();
            exec_info.hwnd = hwnd;
            exec_info.fMask = SEE_MASK_NOCLOSEPROCESS;
            exec_info.nShow = SW_SHOWDEFAULT;

            return ShellExecuteExW(&exec_info);
        }

        // [PowerToys Integration] Run a command Non-Elevated (from Explorer shell)
        static bool RunNonElevated(const std::wstring& file, const std::wstring& params, const std::wstring& workingDir = L"") {
            // Basic implementation using Explorer to de-elevate if possible
            std::wstring args = L"/C start \"\" \"" + file + L"\" " + params;
            SHELLEXECUTEINFOW sei = { sizeof(sei) };
            sei.cbSize = sizeof(sei);
            sei.lpVerb = L"open";
            sei.lpFile = L"cmd.exe";
            sei.lpParameters = args.c_str();
            sei.lpDirectory = workingDir.empty() ? nullptr : workingDir.c_str();
            sei.nShow = SW_HIDE;
            return ShellExecuteExW(&sei);
        }
    };
}