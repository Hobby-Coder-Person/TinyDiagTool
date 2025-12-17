#pragma once
#include <thread>
#include <mutex>
#include <vector>
#include <memory>
#include <atomic>
#include "HardwareTypes.h"

// Forward Declaration of the Strategy Interface
namespace Features::HardwareTool::Components { class IHardwareComponent; }

namespace Features::HardwareTool {

    class HardwareScanner {
    public:
        HardwareScanner();
        ~HardwareScanner();

        // Thread-safe getter
        HardwareData GetSnapshot();

    private:
        void FastWorkerThread();
        void SlowWorkerThread();

        std::atomic<bool> m_running;

        std::thread m_fastWorker;
        std::thread m_slowWorker;

        // Double Buffering
        std::mutex m_dataMutex;
        HardwareData m_publicData;
        HardwareData m_backBuffer;

        // Component Groups
        std::vector<std::unique_ptr<Components::IHardwareComponent>> m_fastComponents;
        std::vector<std::unique_ptr<Components::IHardwareComponent>> m_slowComponents;
    };
}