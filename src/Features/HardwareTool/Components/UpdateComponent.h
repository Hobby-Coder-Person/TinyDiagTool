#pragma once
#include "IHardwareComponent.h"
#include <thread>
#include <mutex>
#include <atomic>

namespace Features::HardwareTool::Components {
    class UpdateComponent : public IHardwareComponent {
    public:
        UpdateComponent() : m_searching(false), m_hasResult(false) {}
        std::string GetName() const override { return "Updates"; }
        void Initialize() override;
        void Update(HardwareData& data) override;

    private:
        void RunSearch();

        std::thread m_searchThread;
        std::atomic<bool> m_searching;

        std::mutex m_localMutex;
        std::vector<UpdateEntry> m_localUpdates;
        bool m_hasResult;
    };
}