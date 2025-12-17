#pragma once
#include "IHardwareComponent.h"

namespace Features::HardwareTool::Components {
    class DiskComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "Disk"; }
        void Initialize() override;
        void Update(HardwareData& data) override;
    };
}