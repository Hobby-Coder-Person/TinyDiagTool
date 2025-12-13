#pragma once
#include <string>
#include <vector>
#include <thread>
#include <mutex>
#include <condition_variable>
#include <algorithm> // for std::find
#include <Windows.h>
#include "../../Engine/Core/WmiWrapper.h"
#include "../../Engine/Core/Utils.h"

namespace Features::HardwareTool {

    // --- Structures ---
    struct OsInfo {
        std::string Name;
        std::string Version;
        std::string BuildNumber;
        std::string Architecture;
        std::string BootDevice;
        long long UptimeSeconds = 0;
    };

    struct MoboInfo {
        std::string Manufacturer;
        std::string Product;
        std::string Version;
    };

    struct RamStick {
        std::string Manufacturer;
        std::string PartNumber;
        long long Capacity = 0;
        int Speed = 0;
    };

    struct RamInfo {
        long long TotalPhysical = 0;
        long long FreePhysical = 0;
        std::vector<RamStick> Sticks;
    };

    struct GpuInfo {
        std::string Name;
        std::string DriverVersion;
        std::string VideoProcessor;
        long long VRAM = 0;
        double Temperature = 0.0; // New
    };

    struct DiskInfo {
        std::string Model;
        long long Size = 0;
        std::string Interface;
        double Temperature = 0.0; // New
    };

    struct CpuInfo {
        std::string Name;
        std::string Vendor;
        int PhysicalCores = 0;
        int LogicalCores = 0;
        long long MaxClockMhz = 0;
        long long L3Cache = 0;
        double LoadPercent = 0.0;
        long long CurrentClockMhz = 0;
        double Temperature = 0.0; // New
    };

    // Generic fallback for unmapped sensors
    struct ThermalZone {
        std::string Name;
        double TemperatureC = 0.0;
    };

    struct HardwareData {
        OsInfo OS;
        MoboInfo Mobo;
        CpuInfo CPU;
        RamInfo RAM;
        std::vector<GpuInfo> GPUs;
        std::vector<DiskInfo> Disks;
        std::vector<ThermalZone> GenericThermals;
    };

    class HardwareScanner {
    public:
        HardwareScanner() {
            m_running = true;
            m_thread = std::thread(&HardwareScanner::WorkerThread, this);
        }

        ~HardwareScanner() {
            {
                std::lock_guard<std::mutex> lock(m_mutex);
                m_running = false;
            }
            m_cv.notify_one();
            if (m_thread.joinable()) m_thread.join();
        }

        HardwareData GetSnapshot() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_data;
        }

    private:
        std::thread m_thread;
        std::mutex m_mutex;
        std::condition_variable m_cv;
        bool m_running = false;
        HardwareData m_data;

        // Registry VRAM Helper
        long long GetDedicatedVideoMemory(const std::string& pnpDeviceId) {
            std::wstring wPnpId = Engine::Core::StringUtils::Utf8ToWide(pnpDeviceId);
            HKEY hKey;
            if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, L"SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}", 0, KEY_READ, &hKey) != ERROR_SUCCESS) return -1;

            long long bestMatchVram = -1;
            DWORD index = 0;
            WCHAR keyName[256];
            while (RegEnumKeyW(hKey, index++, keyName, 256) == ERROR_SUCCESS) {
                HKEY hSubKey;
                if (RegOpenKeyExW(hKey, keyName, 0, KEY_READ, &hSubKey) == ERROR_SUCCESS) {
                    WCHAR matchingId[256] = { 0 };
                    DWORD size = sizeof(matchingId);
                    if (RegQueryValueExW(hSubKey, L"MatchingDeviceId", NULL, NULL, (LPBYTE)matchingId, &size) == ERROR_SUCCESS) {
                        if (wPnpId.find(matchingId) != std::wstring::npos || std::wstring(matchingId).find(wPnpId) != std::wstring::npos) {
                            long long vram64 = 0; DWORD vs = sizeof(vram64);
                            if (RegQueryValueExW(hSubKey, L"HardwareInformation.qwMemorySize", NULL, NULL, (LPBYTE)&vram64, &vs) == ERROR_SUCCESS) bestMatchVram = vram64;
                            else {
                                DWORD vram32 = 0; vs = sizeof(vram32);
                                if (RegQueryValueExW(hSubKey, L"HardwareInformation.MemorySize", NULL, NULL, (LPBYTE)&vram32, &vs) == ERROR_SUCCESS) bestMatchVram = vram32;
                            }
                        }
                    }
                    RegCloseKey(hSubKey);
                }
                if (bestMatchVram != -1) break;
            }
            RegCloseKey(hKey);
            return bestMatchVram;
        }

        std::string GetStr(Engine::Core::WmiWrapper& wmi, const std::wstring& cls, const std::wstring& field) {
            auto res = wmi.QueryStrings(cls, field);
            return res.empty() ? "" : res[0];
        }

        long long GetInt(Engine::Core::WmiWrapper& wmi, const std::wstring& cls, const std::wstring& field) {
            auto res = wmi.QueryInts(cls, field);
            return res.empty() ? 0 : res[0];
        }

        void WorkerThread() {
            Engine::Core::WmiWrapper wmi(L"ROOT\\CIMV2");
            Engine::Core::WmiWrapper wmiWmi(L"ROOT\\WMI");

            HardwareData staticData;

            // --- Static Collection ---
            staticData.OS.Name = GetStr(wmi, L"Win32_OperatingSystem", L"Caption");
            staticData.OS.Version = GetStr(wmi, L"Win32_OperatingSystem", L"Version");
            staticData.OS.BuildNumber = GetStr(wmi, L"Win32_OperatingSystem", L"BuildNumber");
            staticData.OS.Architecture = GetStr(wmi, L"Win32_OperatingSystem", L"OSArchitecture");
            staticData.OS.BootDevice = GetStr(wmi, L"Win32_OperatingSystem", L"BootDevice");

            staticData.Mobo.Manufacturer = GetStr(wmi, L"Win32_BaseBoard", L"Manufacturer");
            staticData.Mobo.Product = GetStr(wmi, L"Win32_BaseBoard", L"Product");
            staticData.Mobo.Version = GetStr(wmi, L"Win32_BaseBoard", L"Version");

            staticData.CPU.Name = GetStr(wmi, L"Win32_Processor", L"Name");
            staticData.CPU.Vendor = GetStr(wmi, L"Win32_Processor", L"Manufacturer");
            staticData.CPU.PhysicalCores = (int)GetInt(wmi, L"Win32_Processor", L"NumberOfCores");
            staticData.CPU.LogicalCores = (int)GetInt(wmi, L"Win32_Processor", L"NumberOfLogicalProcessors");
            staticData.CPU.MaxClockMhz = GetInt(wmi, L"Win32_Processor", L"MaxClockSpeed");
            staticData.CPU.L3Cache = GetInt(wmi, L"Win32_Processor", L"L3CacheSize");

            // RAM
            auto ramMakers = wmi.QueryStrings(L"Win32_PhysicalMemory", L"Manufacturer");
            auto ramParts = wmi.QueryStrings(L"Win32_PhysicalMemory", L"PartNumber");
            auto ramCaps = wmi.QueryInts(L"Win32_PhysicalMemory", L"Capacity");
            auto ramSpeeds = wmi.QueryInts(L"Win32_PhysicalMemory", L"ConfiguredClockSpeed");
            for (size_t i = 0; i < ramMakers.size(); i++) {
                RamStick stick;
                if (i < ramMakers.size()) stick.Manufacturer = ramMakers[i];
                if (i < ramParts.size()) stick.PartNumber = ramParts[i];
                if (i < ramCaps.size()) stick.Capacity = ramCaps[i];
                if (i < ramSpeeds.size()) stick.Speed = (int)ramSpeeds[i];
                staticData.RAM.Sticks.push_back(stick);
                staticData.RAM.TotalPhysical += stick.Capacity;
            }

            // GPU
            auto gpuNames = wmi.QueryStrings(L"Win32_VideoController", L"Name");
            auto gpuDrivers = wmi.QueryStrings(L"Win32_VideoController", L"DriverVersion");
            auto gpuPnp = wmi.QueryStrings(L"Win32_VideoController", L"PNPDeviceID");
            auto gpuProc = wmi.QueryStrings(L"Win32_VideoController", L"VideoProcessor");
            auto gpuVramWmi = wmi.QueryInts(L"Win32_VideoController", L"AdapterRam");

            for (size_t i = 0; i < gpuNames.size(); i++) {
                GpuInfo gpu;
                gpu.Name = gpuNames[i];
                if (i < gpuDrivers.size()) gpu.DriverVersion = gpuDrivers[i];
                if (i < gpuProc.size()) gpu.VideoProcessor = gpuProc[i];
                long long realVram = -1;
                if (i < gpuPnp.size()) realVram = GetDedicatedVideoMemory(gpuPnp[i]);
                if (realVram > 0) gpu.VRAM = realVram;
                else if (i < gpuVramWmi.size()) gpu.VRAM = (gpuVramWmi[i] < 0) ? (long long)((unsigned int)gpuVramWmi[i]) : gpuVramWmi[i];
                staticData.GPUs.push_back(gpu);
            }

            // Disk Info
            auto diskModels = wmi.QueryStrings(L"Win32_DiskDrive", L"Model");
            auto diskSizes = wmi.QueryInts(L"Win32_DiskDrive", L"Size");
            auto diskInterfaces = wmi.QueryStrings(L"Win32_DiskDrive", L"InterfaceType");
            for (size_t i = 0; i < diskModels.size(); i++) {
                DiskInfo disk;
                disk.Model = diskModels[i];
                if (i < diskSizes.size()) disk.Size = diskSizes[i];
                if (i < diskInterfaces.size()) disk.Interface = diskInterfaces[i];
                staticData.Disks.push_back(disk);
            }

            {
                std::lock_guard<std::mutex> lock(m_mutex);
                m_data = staticData;
            }

            // --- Dynamic Loop ---
            while (true) {
                std::unique_lock<std::mutex> lock(m_mutex);
                if (m_cv.wait_for(lock, std::chrono::seconds(1), [this] { return !m_running; })) break;
                lock.unlock();

                // CPU Load/Clock
                auto loads = wmi.QueryStrings(L"Win32_PerfFormattedData_Counters_ProcessorInformation", L"PercentProcessorUtility", L"Name='_Total'");
                auto perfs = wmi.QueryStrings(L"Win32_PerfFormattedData_Counters_ProcessorInformation", L"PercentProcessorPerformance", L"Name='_Total'");
                double cpuLoad = loads.empty() ? 0.0 : std::stod(loads[0]);
                double cpuPerf = perfs.empty() ? 0.0 : std::stod(perfs[0]);
                long long cpuClock = static_cast<long long>(staticData.CPU.MaxClockMhz * (cpuPerf / 100.0));

                long long freeMemKb = GetInt(wmi, L"Win32_OperatingSystem", L"FreePhysicalMemory");
                long long uptime = (long long)(::GetTickCount64() / 1000);

                // --- Thermal Mapping Heuristics ---
                double cpuTemp = 0.0;
                double gpuTemp = 0.0;
                std::vector<ThermalZone> genericThermals;

                // 1. MSAcpi (Motherboard/CPU/GPU)
                auto tempNames = wmiWmi.QueryStrings(L"MSAcpi_ThermalZoneTemperature", L"InstanceName", L"Active=TRUE");
                auto tempVals = wmiWmi.QueryInts(L"MSAcpi_ThermalZoneTemperature", L"CurrentTemperature", L"Active=TRUE");

                for (size_t i = 0; i < tempNames.size() && i < tempVals.size(); i++) {
                    double tC = (tempVals[i] - 2732) / 10.0;
                    if (tC < -50 || tC > 150) continue; // Filter bad data

                    std::string name = tempNames[i];

                    // Simple text-based heuristic mapping
                    if (name.find("CPU") != std::string::npos || name.find("TZ00") != std::string::npos) {
                        cpuTemp = tC; // Assume CPU
                    }
                    else if (name.find("GFX") != std::string::npos || name.find("VGA") != std::string::npos || name.find("GPU") != std::string::npos) {
                        gpuTemp = tC;
                    }
                    else {
                        // Store as generic
                        // Clean name: "ACPI\ThermalZone\TZ01_0" -> "TZ01"
                        size_t lastSlash = name.rfind('\\');
                        if (lastSlash != std::string::npos) name = name.substr(lastSlash + 1);
                        size_t us = name.find('_');
                        if (us != std::string::npos) name = name.substr(0, us);

                        genericThermals.push_back({ name, tC });
                    }
                }

                // 2. Disk SMART (Attribute 194)
                // Note: MSStorageDriver_ATAPISmartData returns byte arrays. WmiWrapper needs update or manual handling.
                // We'll assume WmiWrapper::QueryInts won't work on arrays. 
                // Currently, QueryInts handles VT_I4/UI4. VendorSpecific is an array (VT_UI1 | VT_ARRAY).
                // LIMITATION: Our simple WmiWrapper doesn't support arrays yet. 
                // To keep this "Tiny" and compile-able without changing WmiWrapper drastically, 
                // we will skip SMART parsing or require a WmiWrapper update.
                // *Decision*: Let's rely on mapping logic above for now. SMART via WMI is complex/slow.

                // Update Data
                {
                    std::lock_guard<std::mutex> updateLock(m_mutex);
                    m_data.CPU.LoadPercent = cpuLoad;
                    m_data.CPU.CurrentClockMhz = cpuClock;
                    m_data.CPU.Temperature = cpuTemp;

                    if (!m_data.GPUs.empty() && gpuTemp > 0) m_data.GPUs[0].Temperature = gpuTemp;

                    m_data.RAM.FreePhysical = freeMemKb * 1024;
                    m_data.OS.UptimeSeconds = uptime;
                    m_data.GenericThermals = genericThermals;
                }
            }
        }
    };
}