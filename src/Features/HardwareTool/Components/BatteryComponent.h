#pragma once
#include "IHardwareComponent.h"
#include "../HardwareTypes.h" 
#include <deque>
#include <chrono>
#include <unordered_map>
#include <windows.h>
#include <memory>

namespace Features::HardwareTool::Components {

    struct BatterySample {
        long long Capacity;
        std::chrono::steady_clock::time_point Time;
    };

    // Persistent context to hold open handles and static data
    struct BatteryContext {
        HANDLE hDevice = INVALID_HANDLE_VALUE;
        std::string DevicePath;
        BatteryInfo Info; // Stores static info + current state
        std::deque<BatterySample> EstimateHistory;
        bool IsPresent = false; // Flag for removal detection

        // Cleanup handle on destruction
        ~BatteryContext() {
            if (hDevice != INVALID_HANDLE_VALUE) {
                ::CloseHandle(hDevice);
            }
        }
    };

    class BatteryComponent : public IHardwareComponent {
    public:
        std::string GetName() const override { return "Battery"; }
        void Initialize() override;
        void Update(HardwareData& data) override;

    private:
        void UpdateEstimates(BatteryContext& ctx);

        // Map Device Path -> Context
        std::unordered_map<std::string, std::unique_ptr<BatteryContext>> m_devices;
    };
}