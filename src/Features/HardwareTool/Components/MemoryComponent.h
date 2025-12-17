#pragma once
#include "IHardwareComponent.h"

namespace Features::HardwareTool::Components {
    class MemoryComponent : public IHardwareComponent {
    public:
        void Initialize() override;
        void Update(HardwareData& data) override;
        std::string GetName() const override { return "Memory"; }
    };
}