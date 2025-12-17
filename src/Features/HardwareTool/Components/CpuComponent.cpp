#include "CpuComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h" 
#include "../../../Engine/Core/Utils.h"
#include <algorithm> // For std::max

namespace Features::HardwareTool::Components {

    ULONGLONG CpuComponent::FileTimeToInt64(const FILETIME& ft) {
        return (((ULONGLONG)(ft.dwHighDateTime)) << 32) | ((ULONGLONG)ft.dwLowDateTime);
    }

    void CpuComponent::Initialize() {
        // Initialize NT API for low-latency per-core CPU usage
        HMODULE hNtDll = ::GetModuleHandleW(L"ntdll.dll");
        if (hNtDll) {
            _NtQuerySystemInformation = reinterpret_cast<PNtQuerySystemInformation>(
                ::GetProcAddress(hNtDll, "NtQuerySystemInformation")
                );
        }
    }

    void CpuComponent::Update(HardwareData& data) {
        // 1. Static Info: Only fetch if missing
        if (data.CPU.Name == "Unknown" || data.CPU.Name.empty()) {
            Engine::Core::WmiWrapper wmi(L"ROOT\\CIMV2");
            auto names = wmi.QueryStrings(L"Win32_Processor", L"Name");
            if (!names.empty()) data.CPU.Name = names[0];

            auto vendors = wmi.QueryStrings(L"Win32_Processor", L"Manufacturer");
            if (!vendors.empty()) data.CPU.Vendor = vendors[0];

            auto cores = wmi.QueryInts(L"Win32_Processor", L"NumberOfCores");
            if (!cores.empty()) data.CPU.PhysicalCores = (int)cores[0];

            auto logical = wmi.QueryInts(L"Win32_Processor", L"NumberOfLogicalProcessors");
            if (!logical.empty()) data.CPU.LogicalCores = (int)logical[0];

            // Resize history buffers for per-core tracking
            if (data.CPU.LogicalCores > 0) {
                m_coreHistory.resize(data.CPU.LogicalCores);
                data.CPU.CoreLoads.resize(data.CPU.LogicalCores, 0.0f);
            }
        }

        // 2. Global Dynamic Load
        FILETIME idleTime, kernelTime, userTime;
        if (::GetSystemTimes(&idleTime, &kernelTime, &userTime)) {
            ULONGLONG idle = FileTimeToInt64(idleTime);
            ULONGLONG kernel = FileTimeToInt64(kernelTime);
            ULONGLONG user = FileTimeToInt64(userTime);

            if (m_prevKernel != 0) {
                ULONGLONG sysDiff = (kernel - m_prevKernel) + (user - m_prevUser);
                ULONGLONG idleDiff = idle - m_prevIdle;

                if (sysDiff > 0) {
                    double load = (double)(sysDiff - idleDiff) * 100.0 / (double)sysDiff;
                    if (load < 0.0) load = 0.0;
                    if (load > 100.0) load = 100.0;
                    data.CPU.LoadPercent = load;
                }
            }
            m_prevIdle = idle;
            m_prevKernel = kernel;
            m_prevUser = user;
        }

        // --- HISTORY: Push Load to Graph Buffer ---
        if (data.CPU.LoadHistory.size() >= 100)
            data.CPU.LoadHistory.erase(data.CPU.LoadHistory.begin());
        data.CPU.LoadHistory.push_back((float)data.CPU.LoadPercent);

        // 3. Per-Core Calculation using NT API
        if (_NtQuerySystemInformation && !m_coreHistory.empty()) {
            ULONG len = 0;
            std::vector<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION> buffer(m_coreHistory.size());

            NTSTATUS status = _NtQuerySystemInformation(
                SystemProcessorPerformanceInformation,
                buffer.data(),
                (ULONG)(sizeof(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION) * buffer.size()),
                &len
            );

            if (status == STATUS_SUCCESS) {
                for (size_t i = 0; i < buffer.size(); i++) {
                    ULONGLONG currentIdle = buffer[i].IdleTime.QuadPart;
                    ULONGLONG currentKernel = buffer[i].KernelTime.QuadPart;
                    ULONGLONG currentUser = buffer[i].UserTime.QuadPart;

                    // Note: In SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, KernelTime usually includes IdleTime.
                    ULONGLONG totalTime = currentKernel + currentUser;

                    CoreHistory& history = m_coreHistory[i];

                    if (history.OldKernel != 0) {
                        ULONGLONG deltaTotal = totalTime - (history.OldKernel + history.OldUser);
                        ULONGLONG deltaIdle = currentIdle - history.OldIdle;

                        if (deltaTotal > 0) {
                            // Calculate occupied time percentage
                            float load = 100.0f * (1.0f - ((float)deltaIdle / (float)deltaTotal));

                            // Clamp values
                            if (load < 0.0f) load = 0.0f;
                            if (load > 100.0f) load = 100.0f;

                            data.CPU.CoreLoads[i] = load;
                        }
                    }

                    history.OldIdle = currentIdle;
                    history.OldKernel = currentKernel;
                    history.OldUser = currentUser;
                }
            }
        }

        // 4. Temperature (WMI)
        // Initialize timer to 60 so it triggers on the VERY FIRST update frame
        static int tempUpdateTimer = 60;
        if (tempUpdateTimer++ >= 60) {
            tempUpdateTimer = 0;

            try {
                // Must connect to ROOT\WMI, not CIMV2
                Engine::Core::WmiWrapper wmi(L"ROOT\\WMI");

                // Get ALL sensors (removed Active=TRUE filter to be safe)
                auto rawTemps = wmi.QueryInts(L"MSAcpi_ThermalZoneTemperature", L"CurrentTemperature");

                if (!rawTemps.empty()) {
                    double maxTempC = 0.0;
                    bool validFound = false;

                    for (long long t : rawTemps) {
                        // Formula: (DeciKelvin - 273.2 * 10) / 10
                        // Example: (3522 - 2732) / 10 = 79.0 C
                        double tempC = (static_cast<double>(t) - 2732.0) / 10.0;

                        // Sanity Check: Filter out reading errors (e.g. 0K or 5000K)
                        if (tempC > -100.0 && tempC < 200.0) {
                            if (tempC > maxTempC) maxTempC = tempC;
                            validFound = true;
                        }
                    }

                    if (validFound) {
                        data.CPU.Temperature = maxTempC;
                    }
                }
            }
            catch (...) {
                // WMI connection might fail if not Admin or if WMI is broken. 
                // We silently ignore to keep the app running.
            }
        }

        // --- HISTORY: Push Temp to Graph Buffer ---
        // We push every frame to keep the graph moving, even if WMI only updates 1/sec
        if (data.CPU.TempHistory.size() >= 100)
            data.CPU.TempHistory.erase(data.CPU.TempHistory.begin());
        data.CPU.TempHistory.push_back((float)data.CPU.Temperature);
    }
}