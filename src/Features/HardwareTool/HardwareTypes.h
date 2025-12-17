#pragma once
#include <string>
#include <vector>

namespace Features::HardwareTool {

    // --- Sub-Structures ---
    struct UpdateEntry {
        std::string Title;
        std::string KBArticle;
        bool IsCritical = false;
    };

    struct SecurityInfo {
        bool SecureBootEnabled = false;
        bool UacEnabled = false;
        std::string GenuineStatus = "Unknown";
        std::string AntivirusName = "None";
        std::string AntivirusStatus = "Unknown";
        bool DefenderRealTime = false;
        bool DefenderEnabled = false;
        std::string DefenderSigVer = "Unknown";
    };

    struct WifiInfo {
        bool Connected = false;
        std::string SSID;
        std::string SignalQuality;
        std::string InterfaceName;
        std::string State;
    };

    struct LogicalDiskInfo {
        std::string DeviceID; // C:
        std::string VolumeName; // New: Label
        std::string FileSystem;
        long long TotalSize = 0;
        long long FreeSpace = 0;

        // [NEW] Extended Data from GetDiskSpaceInformationW
        long long TotalReserved = 0;      // Space reserved by system/storage
        long long PoolUnavailable = 0;    // Space unavailable in the storage pool
        long long AllocationUnitSize = 0; // SectorSize * SectorsPerCluster
        bool HasExtendedInfo = false;     // Flag to check if API call succeeded
    };

    struct PartitionInfo {
        std::string DeviceID;       // e.g. "Disk #0, Partition #1"
        std::string Name;           // e.g. "Partition 1"
        std::string Type;           // e.g. "GPT: Basic Data"
        long long Size = 0;
        long long StartingOffset = 0;
        unsigned int Index = 0;
        bool BootPartition = false;
        std::vector<LogicalDiskInfo> Volumes; // The volumes on this partition
    };

    struct DiskInfo {
        int Index = 0; // 0, 1, 2...
        std::string DeviceID; // \\.\PHYSICALDRIVE0
        std::string Model;
        std::string Vendor;
        std::string SerialNumber;
        std::string Interface;
        long long Size = 0;

        // [NEW] S.M.A.R.T. Data
        std::string HealthStatus = "Unknown";
        int Temperature = 0;

        // [NEW] Hierarchy
        std::vector<PartitionInfo> Partitions;
    };

    struct NetworkInfo {
        std::string Description;
        std::string MAC;
        std::string IPv4;
        std::string IPv6;
        unsigned int InterfaceIndex = 0;
        std::vector<std::string> IPs;
    };

    struct BatteryInfo {
        // Static Info
        std::string Name;
        std::string ManufactureName;
        std::string SerialNumber;
        std::string ManufactureDate; // Format: YYYY-MM-DD
        std::string Chemistry;       // e.g., LION, NiCd
        std::string UniqueID;

        // Capacities (mWh)
        long long DesignCapacity = 0;
        long long FullChargeCapacity = 0;
        long long CurrentCapacity = 0;
        long long LowBatteryAlert = 0;

        // Dynamic State
        std::string PowerState;      // Charging, Discharging, AC, Critical
        long Voltage = 0;            // mV
        long Rate = 0;               // mW (Negative = Discharging, Positive = Charging)
        long CycleCount = 0;

        // History buffers
        std::vector<float> RateHistory;    // Wattage over time
        std::vector<float> VoltageHistory; // Voltage over time

        // Calculated / Percentages
        double HealthPercent = 0.0;   // FullCharge / Design
        double CapacityPercent = 0.0; // Current / FullCharge

        // Time Estimates (Seconds, -1 if unknown)
        long long EstimatedTimeRemaining = -1;
        long long EstimatedTimeToFull = -1;
        long long EstimatedFullLifespan = -1;
    };

    struct MoboInfo {
        std::string Manufacturer;
        std::string Product;
        std::string Version;
        std::string SerialNumber;
    };

    struct CpuInfo {
        std::string Name = "Unknown";
        std::string Vendor = "Unknown";
        int PhysicalCores = 0;
        int LogicalCores = 0;
        double LoadPercent = 0.0;
        double Temperature = 0.0;

        std::vector<float> LoadHistory;
        std::vector<float> TempHistory;
        std::vector<float> CoreLoads;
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
        std::vector<float> UsageHistory;
        std::vector<RamStick> Sticks;
    };

    struct OsInfo {
        std::string Name;
        std::string Version;
        std::string BuildNumber;
        std::string Architecture;
        std::string BootDevice;
        long long UptimeSeconds = 0;
        bool PendingReboot = false;
        bool FastStartup = false;
    };

    struct GpuInfo {
        std::string Name;
        std::string Vendor;
        std::string DriverVersion;
        long long MemoryBytes = 0;
        std::string DeviceID;

        unsigned long long Luid = 0;
        float LoadPercent = 0.0f;
        std::vector<float> LoadHistory;
    };

    struct MonitorInfo {
        std::string Name;
        std::string SerialNumber;
        int ManufactureYear = 0;
        int ManufactureWeek = 0;
        std::string ConnectionType; // HDMI, DP, etc.
    };

    // --- Master Structure ---
    struct HardwareData {
        OsInfo OS;
        MoboInfo Mobo;
        CpuInfo CPU;
        RamInfo RAM;
        SecurityInfo Security;
        WifiInfo Wifi;
        std::vector<GpuInfo> GPUs;
        std::vector<MonitorInfo> Monitors;
        std::vector<DiskInfo> Disks;
        std::vector<NetworkInfo> Networks;
        std::vector<BatteryInfo> Batteries;

        std::vector<UpdateEntry> WindowsUpdates;
        bool UpdatesFetched = false;
    };
}