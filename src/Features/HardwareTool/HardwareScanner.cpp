#include "HardwareScanner.h"

// Include individual component headers
#include "Components/CpuComponent.h"
#include "Components/MemoryComponent.h"
#include "Components/DiskComponent.h"
#include "Components/NetworkComponent.h"
#include "Components/SecurityComponent.h"
#include "Components/SystemComponent.h"
#include "Components/UpdateComponent.h" 
#include "Components/GpuComponent.h"
#include "Components/BatteryComponent.h"
#include "Components/MonitorComponent.h" // [NEW]

namespace Features::HardwareTool {

    HardwareScanner::HardwareScanner() : m_running(true) {
        // --- 1. Fast Components (CPU, RAM, GPU) ---
        m_fastComponents.push_back(std::make_unique<Components::CpuComponent>());
        m_fastComponents.push_back(std::make_unique<Components::MemoryComponent>());
        m_fastComponents.push_back(std::make_unique<Components::GpuComponent>());

        // --- 2. Slow Components (Disk, Net, WMI, Monitors, etc.) ---
        m_slowComponents.push_back(std::make_unique<Components::DiskComponent>());
        m_slowComponents.push_back(std::make_unique<Components::NetworkComponent>());
        m_slowComponents.push_back(std::make_unique<Components::SecurityComponent>());
        m_slowComponents.push_back(std::make_unique<Components::SystemComponent>());
        m_slowComponents.push_back(std::make_unique<Components::UpdateComponent>());
        m_slowComponents.push_back(std::make_unique<Components::BatteryComponent>());
        m_slowComponents.push_back(std::make_unique<Components::MonitorComponent>()); // [NEW]

        // Init All
        for (auto& comp : m_fastComponents) comp->Initialize();
        for (auto& comp : m_slowComponents) comp->Initialize();

        // Start Threads
        m_fastWorker = std::thread(&HardwareScanner::FastWorkerThread, this);
        m_slowWorker = std::thread(&HardwareScanner::SlowWorkerThread, this);
    }

    HardwareScanner::~HardwareScanner() {
        m_running = false;
        if (m_fastWorker.joinable()) m_fastWorker.join();
        if (m_slowWorker.joinable()) m_slowWorker.join();
    }

    HardwareData HardwareScanner::GetSnapshot() {
        std::lock_guard<std::mutex> lock(m_dataMutex);
        return m_publicData;
    }

    void HardwareScanner::FastWorkerThread() {
        while (m_running) {
            HardwareData localCopy;
            {
                std::lock_guard<std::mutex> lock(m_dataMutex);
                localCopy = m_backBuffer;
            }

            for (auto& comp : m_fastComponents) {
                comp->Update(localCopy);
            }

            {
                std::lock_guard<std::mutex> lock(m_dataMutex);
                m_backBuffer = localCopy;
                m_publicData = localCopy;
            }

            std::this_thread::sleep_for(std::chrono::milliseconds(100)); // 10Hz
        }
    }

    void HardwareScanner::SlowWorkerThread() {
        while (m_running) {
            HardwareData localCopy;
            {
                std::lock_guard<std::mutex> lock(m_dataMutex);
                localCopy = m_backBuffer;
            }

            for (auto& comp : m_slowComponents) {
                comp->Update(localCopy);
            }

            {
                std::lock_guard<std::mutex> lock(m_dataMutex);
                m_backBuffer = localCopy;
                m_publicData = localCopy;
            }

            std::this_thread::sleep_for(std::chrono::milliseconds(2000)); // 0.5Hz
        }
    }
}