#include "MemoryComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include "../../../Engine/Core/Utils.h"
#include <windows.h>

namespace Features::HardwareTool::Components {
    void MemoryComponent::Initialize() {
        // No specific pre-init required
    }

    void MemoryComponent::Update(HardwareData& data) {
        // 1. Dynamic: GlobalMemoryStatusEx (Native API - Instant)
        MEMORYSTATUSEX memInfo;
        memInfo.dwLength = sizeof(MEMORYSTATUSEX);
        if (::GlobalMemoryStatusEx(&memInfo)) {
            data.RAM.TotalPhysical = memInfo.ullTotalPhys;
            data.RAM.FreePhysical = memInfo.ullAvailPhys;

            // --- HISTORY: Calculate Usage % and Push to Graph ---
            long long used = data.RAM.TotalPhysical - data.RAM.FreePhysical;
            float usagePct = (data.RAM.TotalPhysical > 0) ? ((float)used / (float)data.RAM.TotalPhysical) * 100.0f : 0.0f;

            if (data.RAM.UsageHistory.size() >= 100)
                data.RAM.UsageHistory.erase(data.RAM.UsageHistory.begin());

            data.RAM.UsageHistory.push_back(usagePct);
        }

        // 2. Static: Physical Sticks (WMI - Slow)
        // Only run this once.
        if (data.RAM.Sticks.empty()) {
            Engine::Core::WmiWrapper wmi(L"ROOT\\CIMV2");
            wmi.ExecQuery(L"SELECT Manufacturer, PartNumber, Capacity, Speed FROM Win32_PhysicalMemory",
                [&](IWbemClassObject* obj) {
                    RamStick stick;
                    stick.Manufacturer = Engine::Core::StringUtils::WideToUtf8(Engine::Core::WmiWrapper::GetString(obj, L"Manufacturer"));
                    stick.PartNumber = Engine::Core::StringUtils::WideToUtf8(Engine::Core::WmiWrapper::GetString(obj, L"PartNumber"));
                    stick.Capacity = Engine::Core::WmiWrapper::GetInt(obj, L"Capacity");
                    stick.Speed = (int)Engine::Core::WmiWrapper::GetInt(obj, L"Speed");
                    data.RAM.Sticks.push_back(stick);
                });
        }
    }
}