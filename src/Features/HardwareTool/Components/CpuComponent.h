#pragma once
#include "IHardwareComponent.h"
#include "../../Win32/NtApiDefs.h" // Needed for NT types
#include <windows.h>
#include <vector>

namespace Features::HardwareTool::Components {
    class CpuComponent : public IHardwareComponent {
    public:
        void Initialize() override;
        void Update(HardwareData& data) override;
        std::string GetName() const override { return "CPU"; }

    private:
        ULONGLONG FileTimeToInt64(const FILETIME& ft);

        // Global Usage History (Existing)
        ULONGLONG m_prevIdle = 0;
        ULONGLONG m_prevKernel = 0;
        ULONGLONG m_prevUser = 0;

        // --- NEW: Per-Core History ---
        struct CoreHistory {
            ULONGLONG OldIdle = 0;
            ULONGLONG OldKernel = 0;
            ULONGLONG OldUser = 0;
        };
        std::vector<CoreHistory> m_coreHistory;

        // NT API Function Pointer
        PNtQuerySystemInformation _NtQuerySystemInformation = nullptr;
    };
}