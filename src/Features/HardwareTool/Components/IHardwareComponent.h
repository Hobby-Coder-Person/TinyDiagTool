#pragma once
#include <string>
#include "../HardwareTypes.h"

namespace Features::HardwareTool::Components {
    class IHardwareComponent {
    public:
        virtual ~IHardwareComponent() = default;
        
        // One-time initialization (e.g., fetch static WMI data)
        virtual void Initialize() = 0;
        
        // Periodic update (e.g., fetch dynamic CPU/RAM usage)
        virtual void Update(HardwareData& data) = 0;
        
        virtual std::string GetName() const = 0;
    };
}