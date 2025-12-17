#include "SecurityComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include "../../../Engine/Core/Utils.h"
#include <slpublic.h>
#include <windows.h> 

#pragma comment(lib, "Slwga.lib") 

namespace Features::HardwareTool::Components {

    // Helper: Read a DWORD (int) from the Registry
    int ReadRegInt(HKEY hRoot, const char* subKey, const char* valName) {
        HKEY hKey;
        // Open the key with READ permissions
        if (RegOpenKeyExA(hRoot, subKey, 0, KEY_READ, &hKey) == ERROR_SUCCESS) {
            DWORD data = 0;
            DWORD size = sizeof(data);
            if (RegQueryValueExA(hKey, valName, NULL, NULL, (LPBYTE)&data, &size) == ERROR_SUCCESS) {
                RegCloseKey(hKey);
                return (int)data;
            }
            RegCloseKey(hKey);
        }
        return -1; // Return -1 if key/value not found or access denied
    }

    void SecurityComponent::Initialize() {
        // No one-time init needed
    }

    void SecurityComponent::Update(HardwareData& data) {
        // Optimization: Stop if we've already successfully fetched the license status (assuming other static data is also done)
        if (data.Security.GenuineStatus != "Unknown") return;

        using namespace Engine::Core;

        // 1. UAC Status
        int uacVal = ReadRegInt(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System", "EnableLUA");
        data.Security.UacEnabled = (uacVal == 1);

        // 2. Secure Boot Status
        int secureBootVal = ReadRegInt(HKEY_LOCAL_MACHINE, "SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State", "UEFISecureBootEnabled");
        data.Security.SecureBootEnabled = (secureBootVal == 1);

        // 3. Antivirus Status
        WmiWrapper wmiSec(L"ROOT\\SecurityCenter2");

        data.Security.AntivirusName = "None";
        data.Security.AntivirusStatus = "Disabled";

        wmiSec.ExecQuery(L"SELECT displayName, productState FROM AntivirusProduct", [&](IWbemClassObject* obj) {
            std::string name = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"displayName"));
            long long state = WmiWrapper::GetInt(obj, L"productState");

            // Check the 12th bit (0x1000) for Enabled status
            bool isEnabled = (state & 0x1000) != 0;

            if (isEnabled || data.Security.AntivirusStatus != "Enabled") {
                data.Security.AntivirusName = name;
                data.Security.AntivirusStatus = isEnabled ? "Enabled" : "Disabled";
            }
            });

        // 4. [FIX] Real-Time Protection Status
        // The registry value 'DisableRealtimeMonitoring' is 1 if disabled. 
        // If it is 0 or the key is missing, Real-Time Protection is active.
        int rtp = ReadRegInt(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows Defender\\Real-Time Protection", "DisableRealtimeMonitoring");

        // If rtp is 1, it's explicitly disabled. Otherwise (0 or -1), it's enabled.
        data.Security.DefenderRealTime = (rtp != 1);

        // 5. Genuine License
        SL_GENUINE_STATE slState;
        GUID appId = { 0x55c92734, 0xd682, 0x4d71, { 0x98, 0x3e, 0xd6, 0xec, 0x3f, 0x16, 0x05, 0x9f } };
        if (SUCCEEDED(SLIsGenuineLocal(&appId, &slState, nullptr))) {
            data.Security.GenuineStatus = (slState == SL_GEN_STATE_IS_GENUINE) ? "Genuine" : "Not Genuine/Offline";
        }
    }
}