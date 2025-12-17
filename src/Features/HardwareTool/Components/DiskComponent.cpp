#include "DiskComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include "../../../Engine/Core/Utils.h"
#include <unordered_map>
#include <string>
#include <algorithm>
#include <windows.h>
#include <vector>
#include <iostream>
#include <fileapi.h> 

namespace Features::HardwareTool::Components {

    using namespace Engine::Core;

    // --- S.M.A.R.T. Structures ---
#ifndef DFP_RECEIVE_DRIVE_DATA
#define DFP_RECEIVE_DRIVE_DATA   0x0007c088
#endif

#ifndef SMART_RCV_DRIVE_DATA
#define SMART_RCV_DRIVE_DATA     0x00074080
#endif

#pragma pack(push, 1)
    // [FIX] Added missing DRIVERSTATUS struct
    struct DRIVERSTATUS {
        BYTE bDriverError;
        BYTE bIDEError;
        BYTE bReserved[2];
        DWORD dwReserved[2];
    };

    struct IDEREGS {
        BYTE bFeaturesReg; BYTE bSectorCountReg; BYTE bSectorNumberReg;
        BYTE bCylLowReg;   BYTE bCylHighReg;     BYTE bDriveHeadReg;
        BYTE bCommandReg;  BYTE bReserved;
    };
    struct SENDCMDINPARAMS {
        DWORD cBufferSize; IDEREGS irDriveRegs; BYTE bDriveNumber;
        BYTE bReserved[3]; DWORD dwReserved[4]; BYTE bBuffer[1];
    };
    struct SENDCMDOUTPARAMS {
        DWORD cBufferSize; DRIVERSTATUS DriverStatus; BYTE bBuffer[1];
    };
    struct SMART_ATTRIBUTE {
        BYTE Id;
        WORD Flags;
        BYTE Value;
        BYTE Worst;
        BYTE RawValue[6];
        BYTE Reserved;
    };
#pragma pack(pop)

    typedef HRESULT(WINAPI* PGetDiskSpaceInformationW)(LPCWSTR, DISK_SPACE_INFORMATION*);

    void DiskComponent::Initialize() {}

    std::string NormalizePath(std::string path) {
        if (path.size() >= 2 && path.front() == '"' && path.back() == '"') {
            path = path.substr(1, path.size() - 2);
        }
        size_t pos = 0;
        while ((pos = path.find("\\\\", pos)) != std::string::npos) {
            path.replace(pos, 2, "\\");
            pos += 1;
        }
        std::transform(path.begin(), path.end(), path.begin(), ::toupper);
        return path;
    }

    std::string ExtractAndNormalize(const std::string& wmiRef) {
        size_t start = wmiRef.find("=\"");
        if (start != std::string::npos) {
            size_t end = wmiRef.rfind("\"");
            if (end > start + 2) {
                return NormalizePath(wmiRef.substr(start + 2, end - (start + 2)));
            }
        }
        return NormalizePath(wmiRef);
    }

    void ReadSmartData(int driveIndex, DiskInfo& disk) {
        std::string path = "\\\\.\\PhysicalDrive" + std::to_string(driveIndex);
        HANDLE hDevice = CreateFileA(path.c_str(), GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);

        if (hDevice == INVALID_HANDLE_VALUE) {
            disk.HealthStatus = "Unknown (No Access)";
            return;
        }

        SENDCMDINPARAMS cmdIn = { 0 };
        const DWORD bufSize = sizeof(SENDCMDOUTPARAMS) + 528;
        std::vector<BYTE> buf(bufSize, 0);
        SENDCMDOUTPARAMS* cmdOut = (SENDCMDOUTPARAMS*)buf.data();

        cmdIn.cBufferSize = 512;
        cmdIn.irDriveRegs.bFeaturesReg = 0xD0;
        cmdIn.irDriveRegs.bSectorCountReg = 1;
        cmdIn.irDriveRegs.bSectorNumberReg = 1;
        cmdIn.irDriveRegs.bCylLowReg = 0x4F;
        cmdIn.irDriveRegs.bCylHighReg = 0xC2;
        cmdIn.irDriveRegs.bDriveHeadReg = 0xA0 | ((driveIndex & 1) << 4);
        cmdIn.irDriveRegs.bCommandReg = 0xB0;

        DWORD bytesReturned = 0;
        if (DeviceIoControl(hDevice, SMART_RCV_DRIVE_DATA, &cmdIn, sizeof(cmdIn), cmdOut, bufSize, &bytesReturned, NULL)) {
            BYTE* data = cmdOut->bBuffer;
            SMART_ATTRIBUTE* attrs = (SMART_ATTRIBUTE*)(data + 2);
            bool critical = false;

            for (int i = 0; i < 30; i++) {
                if (attrs[i].Id == 0) continue;
                if (attrs[i].Id == 194 || attrs[i].Id == 190) {
                    disk.Temperature = (int)attrs[i].RawValue[0];
                }
                if (attrs[i].Id == 0x05 && attrs[i].RawValue[0] > 0) critical = true;
                if (attrs[i].Id == 0xC5 && attrs[i].RawValue[0] > 0) critical = true;
            }
            disk.HealthStatus = critical ? "Caution / Bad" : "Good";
        }
        else {
            disk.HealthStatus = "Good (Assumed)";
        }
        CloseHandle(hDevice);
    }

    void DiskComponent::Update(HardwareData& data) {
        if (!data.Disks.empty()) return;

        HMODULE hKernel = GetModuleHandleW(L"kernel32.dll");
        auto pGetDiskSpaceInfo = (PGetDiskSpaceInformationW)GetProcAddress(hKernel, "GetDiskSpaceInformationW");

        WmiWrapper wmi(L"ROOT\\CIMV2");

        std::unordered_map<std::string, DiskInfo> diskMap;
        std::unordered_map<std::string, PartitionInfo> partMap;
        std::unordered_map<std::string, LogicalDiskInfo> volMap;

        wmi.ExecQuery(L"SELECT Model, Manufacturer, SerialNumber, Size, DeviceID, InterfaceType, Index FROM Win32_DiskDrive",
            [&](IWbemClassObject* obj) {
                DiskInfo d;
                d.DeviceID = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"DeviceID"));
                d.Model = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Model"));
                d.Vendor = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Manufacturer"));
                d.SerialNumber = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"SerialNumber"));
                d.Interface = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"InterfaceType"));
                d.Size = WmiWrapper::GetInt(obj, L"Size");
                d.Index = (int)WmiWrapper::GetInt(obj, L"Index");
                ReadSmartData(d.Index, d);
                diskMap[NormalizePath(d.DeviceID)] = d;
            });

        wmi.ExecQuery(L"SELECT DeviceID, Name, Type, Size, StartingOffset, Index, BootPartition FROM Win32_DiskPartition",
            [&](IWbemClassObject* obj) {
                PartitionInfo p;
                p.DeviceID = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"DeviceID"));
                p.Name = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Name"));
                p.Type = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Type"));
                p.Size = WmiWrapper::GetInt(obj, L"Size");
                p.StartingOffset = WmiWrapper::GetInt(obj, L"StartingOffset");
                p.Index = (unsigned int)WmiWrapper::GetInt(obj, L"Index");
                p.BootPartition = WmiWrapper::GetInt(obj, L"BootPartition") != 0;
                partMap[NormalizePath(p.DeviceID)] = p;
            });

        wmi.ExecQuery(L"SELECT DeviceID, VolumeName, FileSystem, Size, FreeSpace FROM Win32_LogicalDisk WHERE DriveType=3",
            [&](IWbemClassObject* obj) {
                LogicalDiskInfo l;
                std::wstring wID = WmiWrapper::GetString(obj, L"DeviceID");
                l.DeviceID = StringUtils::WideToUtf8(wID);
                l.VolumeName = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"VolumeName"));
                l.FileSystem = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"FileSystem"));
                l.TotalSize = WmiWrapper::GetInt(obj, L"Size");
                l.FreeSpace = WmiWrapper::GetInt(obj, L"FreeSpace");

                if (pGetDiskSpaceInfo) {
                    DISK_SPACE_INFORMATION info = { 0 };
                    std::wstring rootPath = wID + L"\\";
                    if (SUCCEEDED(pGetDiskSpaceInfo(rootPath.c_str(), &info))) {
                        ULONGLONG bpc = (ULONGLONG)info.SectorsPerAllocationUnit * info.BytesPerSector;
                        if (bpc > 0 && info.ActualTotalAllocationUnits > 0) {
                            l.TotalSize = info.ActualTotalAllocationUnits * bpc;
                            l.FreeSpace = info.ActualAvailableAllocationUnits * bpc;
                            l.TotalReserved = info.TotalReservedAllocationUnits * bpc;
                            l.PoolUnavailable = info.ActualPoolUnavailableAllocationUnits * bpc;
                            l.AllocationUnitSize = bpc;
                            l.HasExtendedInfo = true;
                        }
                    }
                }
                volMap[NormalizePath(l.DeviceID)] = l;
            });

        wmi.ExecQuery(L"SELECT Antecedent, Dependent FROM Win32_LogicalDiskToPartition",
            [&](IWbemClassObject* obj) {
                std::string partRef = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Antecedent"));
                std::string volRef = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Dependent"));
                std::string pKey = ExtractAndNormalize(partRef);
                std::string vKey = ExtractAndNormalize(volRef);
                if (partMap.count(pKey) && volMap.count(vKey)) {
                    partMap[pKey].Volumes.push_back(volMap[vKey]);
                }
            });

        wmi.ExecQuery(L"SELECT Antecedent, Dependent FROM Win32_DiskDriveToDiskPartition",
            [&](IWbemClassObject* obj) {
                std::string diskRef = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Antecedent"));
                std::string partRef = StringUtils::WideToUtf8(WmiWrapper::GetString(obj, L"Dependent"));
                std::string dKey = ExtractAndNormalize(diskRef);
                std::string pKey = ExtractAndNormalize(partRef);
                if (diskMap.count(dKey) && partMap.count(pKey)) {
                    diskMap[dKey].Partitions.push_back(partMap[pKey]);
                }
            });

        for (auto& pair : diskMap) {
            auto& d = pair.second;
            std::sort(d.Partitions.begin(), d.Partitions.end(), [](const PartitionInfo& a, const PartitionInfo& b) {
                return a.StartingOffset < b.StartingOffset;
                });
            data.Disks.push_back(d);
        }

        std::sort(data.Disks.begin(), data.Disks.end(), [](const DiskInfo& a, const DiskInfo& b) {
            return a.Index < b.Index;
            });
    }
}