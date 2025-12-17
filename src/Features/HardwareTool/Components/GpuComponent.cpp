#include "GpuComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include "../../../Engine/Core/Utils.h"
#include <d3d11.h>
#include <dxgi.h>
#include <wrl/client.h>
#include <algorithm>
#include <cstdio>
#include <vector>

#pragma comment(lib, "dxgi.lib")
#pragma comment(lib, "user32.lib") // for DisplayConfig APIs

using Microsoft::WRL::ComPtr;

namespace Features::HardwareTool::Components {

    // Undocumented struct wrapper
    typedef enum {
        DISPLAYCONFIG_DEVICE_INFO_GET_MONITOR_EDID = -8
    } DISPLAYCONFIG_DEVICE_INFO_TYPE_UNDOC;

    struct DISPLAYCONFIG_GET_MONITOR_EDID_NET {
        DISPLAYCONFIG_DEVICE_INFO_HEADER header;
        // The API actually fills a buffer after this header.
        // We will just allocate a larger buffer and cast.
    };

    void GpuComponent::Initialize() {}

    void GpuComponent::Update(HardwareData& data) {
        // --- 1. GPU Discovery (Existing) ---
        if (data.GPUs.empty()) {
            ComPtr<IDXGIFactory1> factory;
            if (SUCCEEDED(CreateDXGIFactory1(IID_PPV_ARGS(&factory)))) {
                ComPtr<IDXGIAdapter1> adapter;
                for (UINT i = 0; factory->EnumAdapters1(i, &adapter) != DXGI_ERROR_NOT_FOUND; ++i) {
                    DXGI_ADAPTER_DESC1 desc;
                    adapter->GetDesc1(&desc);

                    GpuInfo gpu;
                    gpu.Name = Engine::Core::StringUtils::WideToUtf8(desc.Description);
                    gpu.MemoryBytes = desc.DedicatedVideoMemory;
                    gpu.Luid = ((unsigned long long)desc.AdapterLuid.HighPart << 32) | desc.AdapterLuid.LowPart;

                    if (desc.VendorId == 0x10DE) gpu.Vendor = "NVIDIA";
                    else if (desc.VendorId == 0x1002) gpu.Vendor = "AMD";
                    else if (desc.VendorId == 0x8086) gpu.Vendor = "Intel";
                    else gpu.Vendor = "Generic";

                    data.GPUs.push_back(gpu);
                }
            }
        }

        // --- 2. Monitor Discovery (New - Undocumented API) ---
        if (data.Monitors.empty()) {
            UINT32 numPath = 0, numMode = 0;
            if (GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &numPath, &numMode) == ERROR_SUCCESS) {
                std::vector<DISPLAYCONFIG_PATH_INFO> paths(numPath);
                std::vector<DISPLAYCONFIG_MODE_INFO> modes(numMode);

                if (QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &numPath, paths.data(), &numMode, modes.data(), nullptr) == ERROR_SUCCESS) {
                    for (const auto& path : paths) {
                        // Allocate buffer for EDID (Header + 128 bytes minimum)
                        std::vector<BYTE> buf(sizeof(DISPLAYCONFIG_DEVICE_INFO_HEADER) + 128 + 256); // Extra safety
                        DISPLAYCONFIG_DEVICE_INFO_HEADER* header = (DISPLAYCONFIG_DEVICE_INFO_HEADER*)buf.data();

                        header->type = (DISPLAYCONFIG_DEVICE_INFO_TYPE)-8; // GET_MONITOR_EDID
                        header->size = (UINT32)buf.size();
                        header->adapterId = path.targetInfo.adapterId;
                        header->id = path.targetInfo.id;

                        if (DisplayConfigGetDeviceInfo(header) == ERROR_SUCCESS) {
                            // EDID data starts after the header
                            BYTE* edid = buf.data() + sizeof(DISPLAYCONFIG_DEVICE_INFO_HEADER);

                            MonitorInfo mon;
                            mon.Name = "Generic Monitor"; // Default

                            // Parse basic EDID (0x08 = Manufacturer ID, 0x0C = Serial, 0x10 = Week, 0x11 = Year)
                            // Basic sanity check: EDID header is 00 FF FF FF FF FF FF 00
                            if (edid[0] == 0x00 && edid[1] == 0xFF) {
                                mon.ManufactureWeek = edid[0x10];
                                mon.ManufactureYear = edid[0x11] + 1990;

                                // Helper to extract bits for Manufacture Name
                                unsigned short mfgId = (edid[0x08] << 8) | edid[0x09];
                                char mfgCode[4] = {
                                    (char)(((mfgId >> 10) & 0x1F) + 'A' - 1),
                                    (char)(((mfgId >> 5) & 0x1F) + 'A' - 1),
                                    (char)((mfgId & 0x1F) + 'A' - 1),
                                    0
                                };
                                mon.Name = std::string(mfgCode) + " Monitor";

                                // Connection Type from Output Technology
                                switch (path.targetInfo.outputTechnology) {
                                case DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI: mon.ConnectionType = "HDMI"; break;
                                case DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL: mon.ConnectionType = "DisplayPort"; break;
                                case DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL: mon.ConnectionType = "Internal (Laptop)"; break;
                                case DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15: mon.ConnectionType = "VGA"; break; // Fixed Constant
                                case DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI: mon.ConnectionType = "DVI"; break;
                                default: mon.ConnectionType = "Unknown"; break;
                                }

                                data.Monitors.push_back(mon);
                            }
                        }
                    }
                }
            }
        }

        // --- 3. Dynamic GPU Load (Existing) ---
        Engine::Core::WmiWrapper wmi(L"ROOT\\CIMV2");
        for (auto& gpu : data.GPUs) gpu.LoadPercent = 0.0f;

        wmi.ExecQuery(L"SELECT Name, UtilizationPercentage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine",
            [&](IWbemClassObject* obj) {
                std::string name = Engine::Core::StringUtils::WideToUtf8(Engine::Core::WmiWrapper::GetString(obj, L"Name"));
                long long util = Engine::Core::WmiWrapper::GetInt(obj, L"UtilizationPercentage");

                size_t luidPos = name.find("luid_0x");
                if (luidPos != std::string::npos) {
                    unsigned long high = 0, low = 0;
                    if (sscanf_s(name.c_str() + luidPos + 5, "0x%x_0x%x", &high, &low) == 2) {
                        unsigned long long currentLuid = ((unsigned long long)high << 32) | low;
                        for (auto& gpu : data.GPUs) {
                            if (gpu.Luid == currentLuid) {
                                if ((float)util > gpu.LoadPercent) {
                                    gpu.LoadPercent = (float)util;
                                }
                            }
                        }
                    }
                }
            });

        for (auto& gpu : data.GPUs) {
            if (gpu.LoadHistory.size() >= 100)
                gpu.LoadHistory.erase(gpu.LoadHistory.begin());
            gpu.LoadHistory.push_back(gpu.LoadPercent);
        }
    }
}