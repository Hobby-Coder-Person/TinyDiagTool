#pragma once
#include "IHardwareComponent.h"
#include <windows.h>
#include <vector>

namespace Features::HardwareTool::Components {
    class MonitorComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "Monitor"; }
        void Initialize() override;
        void Update(HardwareData& data) override;

    private:
        static BOOL CALLBACK MonitorEnumProc(HMONITOR hMonitor, HDC hdcMonitor, LPRECT lprcMonitor, LPARAM dwData);
        void ProbeMonitor(HMONITOR hMonitor, std::vector<MonitorInfo>& list);
        std::string WStringToString(const std::wstring& wstr);
    };
}