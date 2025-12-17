#pragma once
#include "IHardwareComponent.h"

namespace Features::HardwareTool::Components {
    class SecurityComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "Security"; }
        void Initialize() override;
        void Update(HardwareData& data) override;
    };
}