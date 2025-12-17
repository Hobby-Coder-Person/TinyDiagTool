#include "BatteryComponent.h"
#include "../../../Engine/Core/Utils.h"
#include <windows.h>
#include <winioctl.h> 
#include <setupapi.h>
#include <devguid.h>
#include <vector>
#include <sstream>
#include <iomanip>
#include <cmath>
#include <algorithm>

#pragma comment(lib, "setupapi.lib")

// --- Native Battery Definitions ---
#define FILE_DEVICE_BATTERY 0x00000029
#define IOCTL_BATTERY_QUERY_TAG         CTL_CODE(FILE_DEVICE_BATTERY, 0x10, METHOD_BUFFERED, FILE_READ_ACCESS)
#define IOCTL_BATTERY_QUERY_INFORMATION CTL_CODE(FILE_DEVICE_BATTERY, 0x11, METHOD_BUFFERED, FILE_READ_ACCESS)
#define IOCTL_BATTERY_QUERY_STATUS      CTL_CODE(FILE_DEVICE_BATTERY, 0x13, METHOD_BUFFERED, FILE_READ_ACCESS)

typedef enum {
    BatteryInformation,
    BatteryGranularityInformation,
    BatteryTemperature,
    BatteryEstimatedTime,
    BatteryDeviceName,
    BatteryManufactureDate,
    BatteryManufactureName,
    BatteryUniqueID,
    BatterySerialNumber
} BATTERY_QUERY_INFORMATION_LEVEL;

typedef struct _BATTERY_QUERY_INFORMATION {
    ULONG BatteryTag;
    BATTERY_QUERY_INFORMATION_LEVEL InformationLevel;
    ULONG AtRate;
} BATTERY_QUERY_INFORMATION, * PBATTERY_QUERY_INFORMATION;

typedef struct _BATTERY_INFORMATION {
    ULONG Capabilities;
    UCHAR Technology;
    UCHAR Reserved[3];
    UCHAR Chemistry[4];
    ULONG DesignedCapacity;
    ULONG FullChargedCapacity;
    ULONG DefaultAlert1;
    ULONG DefaultAlert2;
    ULONG CriticalBias;
    ULONG CycleCount;
} BATTERY_INFORMATION, * PBATTERY_INFORMATION;

typedef struct _BATTERY_WAIT_STATUS {
    ULONG BatteryTag;
    ULONG Timeout;
    ULONG PowerState;
    ULONG LowCapacity;
    ULONG HighCapacity;
} BATTERY_WAIT_STATUS, * PBATTERY_WAIT_STATUS;

typedef struct _BATTERY_STATUS {
    ULONG PowerState;
    ULONG Capacity;
    ULONG Voltage;
    LONG Rate;
} BATTERY_STATUS, * PBATTERY_STATUS;

typedef struct _BATTERY_MANUFACTURE_DATE {
    UCHAR Day;
    UCHAR Month;
    USHORT Year;
} BATTERY_MANUFACTURE_DATE, * PBATTERY_MANUFACTURE_DATE;

// Power State Flags
#define BATTERY_POWER_ON_LINE   0x00000001
#define BATTERY_DISCHARGING     0x00000002
#define BATTERY_CHARGING        0x00000004
#define BATTERY_CRITICAL        0x00000008

namespace Features::HardwareTool::Components {

    void BatteryComponent::Initialize() {}

    std::string ReadBatteryString(HANDLE hBattery, ULONG tag, BATTERY_QUERY_INFORMATION_LEVEL level) {
        BATTERY_QUERY_INFORMATION bqi = { 0 };
        bqi.BatteryTag = tag;
        bqi.InformationLevel = level;
        DWORD bytesWait = 0;
        wchar_t buffer[256] = { 0 };

        if (DeviceIoControl(hBattery, IOCTL_BATTERY_QUERY_INFORMATION, &bqi, sizeof(bqi), buffer, sizeof(buffer), &bytesWait, NULL)) {
            return Engine::Core::StringUtils::WideToUtf8(buffer);
        }
        return "";
    }

    void BatteryComponent::Update(HardwareData& data) {
        // 1. Mark all existing devices as not present (for removal detection)
        for (auto& pair : m_devices) pair.second->IsPresent = false;

        // 2. Enumerate Hardware Devices
        HDEVINFO hDevInfo = SetupDiGetClassDevs(&GUID_DEVCLASS_BATTERY, 0, 0, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if (hDevInfo != INVALID_HANDLE_VALUE) {
            SP_DEVICE_INTERFACE_DATA did = { sizeof(SP_DEVICE_INTERFACE_DATA) };

            for (int i = 0; SetupDiEnumDeviceInterfaces(hDevInfo, 0, &GUID_DEVCLASS_BATTERY, i, &did); i++) {
                DWORD reqSize = 0;
                SetupDiGetDeviceInterfaceDetail(hDevInfo, &did, 0, 0, &reqSize, 0);

                if (GetLastError() == ERROR_INSUFFICIENT_BUFFER) {
                    std::vector<BYTE> buf(reqSize);
                    PSP_DEVICE_INTERFACE_DETAIL_DATA pdidd = (PSP_DEVICE_INTERFACE_DETAIL_DATA)buf.data();
                    pdidd->cbSize = sizeof(SP_DEVICE_INTERFACE_DETAIL_DATA);

                    if (SetupDiGetDeviceInterfaceDetail(hDevInfo, &did, pdidd, reqSize, &reqSize, 0)) {
                        // [FIX] Convert TCHAR/WCHAR to std::string
                        std::string path = Engine::Core::StringUtils::WideToUtf8(pdidd->DevicePath);

                        // Check if we already have this device context
                        if (m_devices.find(path) == m_devices.end()) {
                            // New Battery Found
                            auto ctx = std::make_unique<BatteryContext>();
                            ctx->DevicePath = path;
                            ctx->hDevice = CreateFile(pdidd->DevicePath, GENERIC_READ | GENERIC_WRITE,
                                FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);

                            if (ctx->hDevice != INVALID_HANDLE_VALUE) {
                                // Fetch Static Info ONLY ONCE
                                ULONG batteryTag = 0;
                                DWORD dwWait = 0, bytesWait = 0;

                                if (DeviceIoControl(ctx->hDevice, IOCTL_BATTERY_QUERY_TAG, &dwWait, sizeof(dwWait), &batteryTag, sizeof(batteryTag), &bytesWait, NULL)) {

                                    // Static Properties
                                    BATTERY_QUERY_INFORMATION bqi = { 0 };
                                    bqi.BatteryTag = batteryTag;
                                    bqi.InformationLevel = BatteryInformation;
                                    BATTERY_INFORMATION bi = { 0 };

                                    if (DeviceIoControl(ctx->hDevice, IOCTL_BATTERY_QUERY_INFORMATION, &bqi, sizeof(bqi), &bi, sizeof(bi), &bytesWait, NULL)) {
                                        ctx->Info.DesignCapacity = bi.DesignedCapacity;
                                        ctx->Info.FullChargeCapacity = bi.FullChargedCapacity;
                                        ctx->Info.CycleCount = bi.CycleCount;
                                        ctx->Info.LowBatteryAlert = bi.DefaultAlert1;
                                        char chem[5] = { 0 }; memcpy(chem, bi.Chemistry, 4);
                                        ctx->Info.Chemistry = std::string(chem);
                                    }

                                    ctx->Info.Name = ReadBatteryString(ctx->hDevice, batteryTag, BatteryDeviceName);
                                    if (ctx->Info.Name.empty()) ctx->Info.Name = "System Battery";
                                    ctx->Info.ManufactureName = ReadBatteryString(ctx->hDevice, batteryTag, BatteryManufactureName);
                                    ctx->Info.SerialNumber = ReadBatteryString(ctx->hDevice, batteryTag, BatterySerialNumber);
                                    ctx->Info.UniqueID = ReadBatteryString(ctx->hDevice, batteryTag, BatteryUniqueID);

                                    // Manufacture Date
                                    BATTERY_MANUFACTURE_DATE bDate = { 0 };
                                    bqi.InformationLevel = BatteryManufactureDate;
                                    if (DeviceIoControl(ctx->hDevice, IOCTL_BATTERY_QUERY_INFORMATION, &bqi, sizeof(bqi), &bDate, sizeof(bDate), &bytesWait, NULL)) {
                                        if (bDate.Year > 1900) {
                                            std::stringstream ss; ss << (int)bDate.Year << "-" << (int)bDate.Month << "-" << (int)bDate.Day;
                                            ctx->Info.ManufactureDate = ss.str();
                                        }
                                    }
                                    m_devices[path] = std::move(ctx);
                                }
                            }
                        }

                        // Mark as present
                        if (m_devices.count(path)) {
                            m_devices[path]->IsPresent = true;
                        }
                    }
                }
            }
            SetupDiDestroyDeviceInfoList(hDevInfo);
        }

        // 3. Cleanup Removed Devices
        for (auto it = m_devices.begin(); it != m_devices.end(); ) {
            if (!it->second->IsPresent) it = m_devices.erase(it);
            else ++it;
        }

        // 4. Update Dynamic Data for Active Devices
        data.Batteries.clear();
        for (auto& pair : m_devices) {
            auto& ctx = *pair.second;
            if (ctx.hDevice == INVALID_HANDLE_VALUE) continue;

            ULONG batteryTag = 0;
            DWORD dwWait = 0, bytesWait = 0;
            if (DeviceIoControl(ctx.hDevice, IOCTL_BATTERY_QUERY_TAG, &dwWait, sizeof(dwWait), &batteryTag, sizeof(batteryTag), &bytesWait, NULL)) {

                BATTERY_WAIT_STATUS bws = { 0 };
                bws.BatteryTag = batteryTag;
                BATTERY_STATUS bs = { 0 };

                if (DeviceIoControl(ctx.hDevice, IOCTL_BATTERY_QUERY_STATUS, &bws, sizeof(bws), &bs, sizeof(bs), &bytesWait, NULL)) {
                    ctx.Info.CurrentCapacity = bs.Capacity;
                    ctx.Info.Voltage = bs.Voltage;
                    ctx.Info.Rate = bs.Rate;

                    if (bs.PowerState & BATTERY_CHARGING) ctx.Info.PowerState = "Charging";
                    else if (bs.PowerState & BATTERY_DISCHARGING) ctx.Info.PowerState = "Discharging";
                    else if (bs.PowerState & BATTERY_POWER_ON_LINE) ctx.Info.PowerState = "AC Power";
                    else ctx.Info.PowerState = "Idle";

                    if (bs.PowerState & BATTERY_CRITICAL) ctx.Info.PowerState += " (Critical)";
                }

                // Recalculate Percentages
                if (ctx.Info.DesignCapacity > 0)
                    ctx.Info.HealthPercent = ((double)ctx.Info.FullChargeCapacity / (double)ctx.Info.DesignCapacity) * 100.0;
                if (ctx.Info.FullChargeCapacity > 0)
                    ctx.Info.CapacityPercent = ((double)ctx.Info.CurrentCapacity / (double)ctx.Info.FullChargeCapacity) * 100.0;

                // Hybrid Estimate Update
                UpdateEstimates(ctx);

                // Update Graphs (Sliding Window)
                if (ctx.Info.RateHistory.empty()) ctx.Info.RateHistory.assign(60, 0.0f);
                if (ctx.Info.VoltageHistory.empty()) ctx.Info.VoltageHistory.assign(60, 0.0f);

                if (ctx.Info.RateHistory.size() >= 60) ctx.Info.RateHistory.erase(ctx.Info.RateHistory.begin());
                ctx.Info.RateHistory.push_back((float)ctx.Info.Rate / 1000.0f);

                if (ctx.Info.VoltageHistory.size() >= 60) ctx.Info.VoltageHistory.erase(ctx.Info.VoltageHistory.begin());
                ctx.Info.VoltageHistory.push_back((float)ctx.Info.Voltage / 1000.0f);

                // Publish to Global Data
                data.Batteries.push_back(ctx.Info);
            }
        }
    }

    void BatteryComponent::UpdateEstimates(BatteryContext& ctx) {
        auto now = std::chrono::steady_clock::now();
        ctx.EstimateHistory.push_back({ ctx.Info.CurrentCapacity, now });

        // Maintain 30s Window
        while (!ctx.EstimateHistory.empty()) {
            auto age = std::chrono::duration_cast<std::chrono::seconds>(now - ctx.EstimateHistory.front().Time).count();
            if (age > 30) ctx.EstimateHistory.pop_front();
            else break;
        }

        // Prefer Hardware Rate if available and valid
        double ratePerSec = 0.0;
        bool useHardwareRate = false;

        // Rate is in mW. Roughly convert to mWh change per second.
        if (std::abs(ctx.Info.Rate) > 100) {
            ratePerSec = (double)ctx.Info.Rate / 3600.0;
            useHardwareRate = true;
        }

        // Fallback: Calculated derivative from history
        if (!useHardwareRate && ctx.EstimateHistory.size() >= 2) {
            const auto& oldest = ctx.EstimateHistory.front();
            const auto& newest = ctx.EstimateHistory.back();
            double seconds = std::chrono::duration<double>(newest.Time - oldest.Time).count();

            if (seconds >= 5.0) {
                double deltaCap = (double)((long long)newest.Capacity - (long long)oldest.Capacity);
                ratePerSec = deltaCap / seconds;
            }
        }

        // Reset
        ctx.Info.EstimatedTimeRemaining = -1;
        ctx.Info.EstimatedTimeToFull = -1;
        ctx.Info.EstimatedFullLifespan = -1;

        if (std::abs(ratePerSec) < 0.01) return;

        // Discharging (Rate is negative)
        if (ratePerSec < -0.01) {
            double secsToEmpty = (double)ctx.Info.CurrentCapacity / std::abs(ratePerSec);
            ctx.Info.EstimatedTimeRemaining = (long long)secsToEmpty;

            if (ctx.Info.FullChargeCapacity > 0) {
                double fullLifeSecs = (double)ctx.Info.FullChargeCapacity / std::abs(ratePerSec);
                ctx.Info.EstimatedFullLifespan = (long long)fullLifeSecs;
            }
        }
        // Charging (Rate is positive)
        else if (ratePerSec > 0.01) {
            double remainingCap = (double)((long long)ctx.Info.FullChargeCapacity - (long long)ctx.Info.CurrentCapacity);
            if (remainingCap > 0) {
                double secsToFull = remainingCap / ratePerSec;
                ctx.Info.EstimatedTimeToFull = (long long)secsToFull;
            }
        }
    }
}