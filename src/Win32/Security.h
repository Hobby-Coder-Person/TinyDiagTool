#pragma once
#include "Win32Defines.h" // Use the new definition, NOT ScopedHandle.h
#include <iostream>
#include <shellapi.h>

namespace Win32 {

    class Security {
    public:
        static bool EnableDebugPrivilege() {
            HANDLE hTokenRaw = nullptr;
            if (!::OpenProcessToken(::GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &hTokenRaw))
                return false;

            ScopedHandle hToken = MakeScopedHandle(hTokenRaw);

            LUID luid;
            if (!::LookupPrivilegeValueW(nullptr, SE_DEBUG_NAME, &luid)) {
                return false;
            }

            TOKEN_PRIVILEGES tp;
            tp.PrivilegeCount = 1;
            tp.Privileges[0].Luid = luid;
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;

            // FIX: Use .get() to pass the raw handle to Win32 API
            if (!::AdjustTokenPrivileges(hToken.get(), FALSE, &tp, sizeof(TOKEN_PRIVILEGES), nullptr, nullptr)) {
                return false;
            }

            return (::GetLastError() != ERROR_NOT_ALL_ASSIGNED);
        }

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
    };
}