#pragma once
#include "IHardwareComponent.h"

namespace Features::HardwareTool::Components {
    class GpuComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "GPU"; }
        void Initialize() override;
        void Update(HardwareData& data) override;
    };
}