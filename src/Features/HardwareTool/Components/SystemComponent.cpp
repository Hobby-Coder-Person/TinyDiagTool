#include "SystemComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include "../../../Engine/Core/Utils.h"
#include <windows.h>

// Standard typedefs
typedef LONG(WINAPI* RtlGetVersionType)(PRTL_OSVERSIONINFOW);

namespace Features::HardwareTool::Components {
    void SystemComponent::Initialize() {}

    void SystemComponent::Update(HardwareData& data) {
        using namespace Engine::Core;

        data.OS.UptimeSeconds = (long long)(::GetTickCount64() / 1000);

        if (data.OS.Name.empty()) {
            WmiWrapper wmi(L"ROOT\\CIMV2");

            data.OS.Name = GetStr(wmi, L"Win32_OperatingSystem", L"Caption");
            data.OS.Architecture = GetStr(wmi, L"Win32_OperatingSystem", L"OSArchitecture");
            data.OS.BootDevice = GetStr(wmi, L"Win32_OperatingSystem", L"BootDevice");

            DWORD revision = 0;
            DWORD size = sizeof(revision);
            if (RegGetValueW(HKEY_LOCAL_MACHINE, L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", L"UBR", RRF_RT_REG_DWORD, NULL, &revision, &size) != ERROR_SUCCESS) {
                revision = 0;
            }

            // [FIX] Safer GetProcAddress
            HMODULE hNtDll = GetModuleHandleW(L"ntdll.dll");
            if (hNtDll) {
                RtlGetVersionType pRtlGetVersion = reinterpret_cast<RtlGetVersionType>(GetProcAddress(hNtDll, "RtlGetVersion"));
                if (pRtlGetVersion) {
                    RTL_OSVERSIONINFOW version = { 0 };
                    version.dwOSVersionInfoSize = sizeof(version);
                    pRtlGetVersion(&version);

                    char buildBuf[64];
                    sprintf_s(buildBuf, "%lu.%lu", version.dwBuildNumber, revision);
                    data.OS.BuildNumber = std::string(buildBuf);
                }
            }

            if (data.OS.BuildNumber.empty()) {
                data.OS.BuildNumber = GetStr(wmi, L"Win32_OperatingSystem", L"BuildNumber");
            }

            data.OS.Version = ReadRegString(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", "DisplayVersion");

            data.Mobo.Manufacturer = GetStr(wmi, L"Win32_BaseBoard", L"Manufacturer");
            data.Mobo.Product = GetStr(wmi, L"Win32_BaseBoard", L"Product");
            data.Mobo.Version = GetStr(wmi, L"Win32_BaseBoard", L"Version");
            data.Mobo.SerialNumber = GetStr(wmi, L"Win32_BaseBoard", L"SerialNumber");
        }

        data.OS.FastStartup = ReadRegBool(HKEY_LOCAL_MACHINE, "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power", "HiberbootEnabled");
        data.OS.PendingReboot = CheckPendingReboot();
    }

    std::string SystemComponent::GetStr(Engine::Core::WmiWrapper& wmi, const std::wstring& cls, const std::wstring& field) {
        auto res = wmi.QueryStrings(cls, field);
        return res.empty() ? "" : res[0];
    }

    std::string SystemComponent::ReadRegString(HKEY hRoot, const char* subKey, const char* valName) {
        HKEY hKey;
        char value[256] = { 0 };
        DWORD size = sizeof(value);
        if (RegOpenKeyExA(hRoot, subKey, 0, KEY_READ, &hKey) == ERROR_SUCCESS) {
            RegQueryValueExA(hKey, valName, NULL, NULL, (LPBYTE)&value, &size);
            RegCloseKey(hKey);
        }
        return value;
    }

    bool SystemComponent::ReadRegBool(HKEY hRoot, const char* subKey, const char* valName) {
        HKEY hKey;
        if (RegOpenKeyExA(hRoot, subKey, 0, KEY_READ, &hKey) == ERROR_SUCCESS) {
            DWORD data = 0, size = sizeof(data);
            if (RegQueryValueExA(hKey, valName, NULL, NULL, (LPBYTE)&data, &size) == ERROR_SUCCESS) {
                RegCloseKey(hKey);
                return data == 1;
            }
            RegCloseKey(hKey);
        }
        return false;
    }

    bool SystemComponent::CheckPendingReboot() {
        HKEY hKey = nullptr;
        if (RegOpenKeyExA(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending", 0, KEY_READ, &hKey) == ERROR_SUCCESS) {
            RegCloseKey(hKey);
            return true;
        }
        if (RegOpenKeyExA(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired", 0, KEY_READ, &hKey) == ERROR_SUCCESS) {
            RegCloseKey(hKey);
            return true;
        }
        return false;
    }
}