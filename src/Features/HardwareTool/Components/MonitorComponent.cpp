#include "MonitorComponent.h"
#include <string>
#include <algorithm>

namespace Features::HardwareTool::Components {

    void MonitorComponent::Initialize() {}

    void MonitorComponent::Update(HardwareData& data) {
        // Clear previous data
        std::vector<MonitorInfo> monitors;

        // Use Win32 EnumDisplayMonitors (PowerToys approach)
        EnumDisplayMonitors(NULL, NULL, MonitorEnumProc, (LPARAM)&monitors);

        data.Monitors = monitors;
    }

    BOOL CALLBACK MonitorComponent::MonitorEnumProc(HMONITOR hMonitor, HDC hdcMonitor, LPRECT lprcMonitor, LPARAM dwData) {
        auto* list = reinterpret_cast<std::vector<MonitorInfo>*>(dwData);
        MonitorComponent self;
        self.ProbeMonitor(hMonitor, *list);
        return TRUE;
    }

    void MonitorComponent::ProbeMonitor(HMONITOR hMonitor, std::vector<MonitorInfo>& list) {
        MonitorInfo info;
        MONITORINFOEXW mi;
        mi.cbSize = sizeof(mi);

        if (GetMonitorInfoW(hMonitor, &mi)) {
            // 1. Connection Name (e.g., \\.\DISPLAY1)
            info.ConnectionType = WStringToString(mi.szDevice);

            // 2. Get Friendly Name via EnumDisplayDevices
            DISPLAY_DEVICEW dd;
            dd.cb = sizeof(dd);
            if (EnumDisplayDevicesW(mi.szDevice, 0, &dd, 0)) {
                // Try to get the actual monitor name (e.g., "Dell U2415")
                DISPLAY_DEVICEW ddMon;
                ddMon.cb = sizeof(ddMon);
                if (EnumDisplayDevicesW(dd.DeviceName, 0, &ddMon, 0)) {
                    info.Name = WStringToString(ddMon.DeviceString);
                    info.SerialNumber = WStringToString(ddMon.DeviceID); // Often contains EDID ID
                }
                else {
                    info.Name = WStringToString(dd.DeviceString);
                }
            }
            else {
                info.Name = "Generic PnP Monitor";
            }

            // 3. Size / Geometry (PowerToys uses this for FancyZones)
            int width = mi.rcMonitor.right - mi.rcMonitor.left;
            int height = mi.rcMonitor.bottom - mi.rcMonitor.top;

            // Just storing resolution in ManufactureYear/Week slots for now as a placeholder 
            // since we aren't parsing raw EDID blobs here.
            info.ManufactureYear = width;
            info.ManufactureWeek = height;
        }

        list.push_back(info);
    }

    std::string MonitorComponent::WStringToString(const std::wstring& wstr) {
        if (wstr.empty()) return std::string();
        int size_needed = WideCharToMultiByte(CP_UTF8, 0, &wstr[0], (int)wstr.size(), NULL, 0, NULL, NULL);
        std::string strTo(size_needed, 0);
        WideCharToMultiByte(CP_UTF8, 0, &wstr[0], (int)wstr.size(), &strTo[0], size_needed, NULL, NULL);
        return strTo;
    }
}