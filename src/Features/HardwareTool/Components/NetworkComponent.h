#pragma once
#include "IHardwareComponent.h"

namespace Features::HardwareTool::Components {
    class NetworkComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "Network"; }
        void Initialize() override;
        void Update(HardwareData& data) override;
    private:
        void UpdateWifi(HardwareData& data);
    };
}