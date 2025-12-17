#pragma once
#include "IHardwareComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include <windows.h>

namespace Features::HardwareTool::Components {
    class SystemComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "System"; }
        void Initialize() override;
        void Update(HardwareData& data) override;
    private:
        std::string GetStr(Engine::Core::WmiWrapper& wmi, const std::wstring& cls, const std::wstring& field);
        std::string ReadRegString(HKEY hRoot, const char* subKey, const char* valName);
        bool ReadRegBool(HKEY hRoot, const char* subKey, const char* valName);
        bool CheckPendingReboot();
        void GetBatteryReport(HardwareData& data);
    };
}