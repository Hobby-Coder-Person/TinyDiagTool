#pragma once
#include <vector>
#include <string>
#include <windows.h>
#include "../../Win32/Win32Defines.h"
#include "../../Engine/Core/Utils.h"

namespace Features::ServiceTool {

    struct ServiceEntry {
        std::string name;
        std::string displayName;
        std::string status;
        std::string startupType;
        DWORD pid;
        ServiceEntry() : pid(0) {}
    };

    class ServiceScanner {
    private:
        static std::string StatusToString(DWORD state) {
            switch (state) {
            case SERVICE_STOPPED: return "Stopped";
            case SERVICE_START_PENDING: return "Starting...";
            case SERVICE_STOP_PENDING: return "Stopping...";
            case SERVICE_RUNNING: return "Running";
            case SERVICE_PAUSED: return "Paused";
            default: return "Unknown";
            }
        }

        static std::string StartupTypeToString(DWORD startType) {
            switch (startType) {
            case SERVICE_AUTO_START: return "Automatic";
            case SERVICE_DEMAND_START: return "Manual";
            case SERVICE_DISABLED: return "Disabled";
            default: return "Unknown";
            }
        }

        static std::string GetStartupType(SC_HANDLE hSCM, LPCWSTR lpServiceName) {
            SC_HANDLE hService = ::OpenServiceW(hSCM, lpServiceName, SERVICE_QUERY_CONFIG);
            if (!hService) return "";

            std::string result = "Unknown";
            DWORD bytesNeeded = 0;
            (void)::QueryServiceConfigW(hService, nullptr, 0, &bytesNeeded);

            if (::GetLastError() == ERROR_INSUFFICIENT_BUFFER) {
                std::vector<BYTE> buffer(bytesNeeded);
                LPQUERY_SERVICE_CONFIGW pConfig = reinterpret_cast<LPQUERY_SERVICE_CONFIGW>(buffer.data());

                if (::QueryServiceConfigW(hService, pConfig, bytesNeeded, &bytesNeeded)) {
                    result = StartupTypeToString(pConfig->dwStartType);
                }
            }
            ::CloseServiceHandle(hService);
            return result;
        }

    public:
        static std::vector<ServiceEntry> Scan() {
            std::vector<ServiceEntry> results;
            SC_HANDLE hSCM = ::OpenSCManager(nullptr, nullptr, SC_MANAGER_ENUMERATE_SERVICE);
            if (!hSCM) {
                Engine::Core::Logger::Error("Scan: Failed to open SCM. Error: %d", ::GetLastError());
                return results;
            }

            DWORD bytesNeeded = 0;
            DWORD servicesReturned = 0;
            DWORD resumeHandle = 0;

            (void)::EnumServicesStatusExW(hSCM, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL,
                nullptr, 0, &bytesNeeded, &servicesReturned, &resumeHandle, nullptr);

            if (::GetLastError() != ERROR_MORE_DATA) {
                ::CloseServiceHandle(hSCM);
                return results;
            }

            std::vector<BYTE> buffer(bytesNeeded);
            LPENUM_SERVICE_STATUS_PROCESSW pServices = reinterpret_cast<LPENUM_SERVICE_STATUS_PROCESSW>(buffer.data());

            if (::EnumServicesStatusExW(hSCM, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL,
                buffer.data(), bytesNeeded, &bytesNeeded, &servicesReturned, &resumeHandle, nullptr)) {

                for (DWORD i = 0; i < servicesReturned; i++) {
                    ServiceEntry entry;
                    entry.name = Engine::Core::StringUtils::WideToUtf8(pServices[i].lpServiceName);
                    entry.displayName = Engine::Core::StringUtils::WideToUtf8(pServices[i].lpDisplayName);
                    entry.pid = pServices[i].ServiceStatusProcess.dwProcessId;
                    entry.status = StatusToString(pServices[i].ServiceStatusProcess.dwCurrentState);
                    entry.startupType = GetStartupType(hSCM, pServices[i].lpServiceName);
                    results.push_back(entry);
                }
            }

            ::CloseServiceHandle(hSCM);
            return results;
        }

        static void ToggleService(const std::string& nameUtf8, bool start) {
            std::wstring wName = Engine::Core::StringUtils::Utf8ToWide(nameUtf8);
            Engine::Core::Logger::Info("%s service: %s", start ? "Starting" : "Stopping", nameUtf8.c_str());

            SC_HANDLE hSCM = ::OpenSCManager(nullptr, nullptr, SC_MANAGER_CONNECT);
            if (!hSCM) {
                Engine::Core::Logger::Error("Failed to open SCM.");
                return;
            }

            SC_HANDLE hService = ::OpenServiceW(hSCM, wName.c_str(), SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS);

            if (hService) {
                if (start) {
                    if (!::StartServiceW(hService, 0, nullptr)) {
                        Engine::Core::Logger::Error("Failed to start '%s'. Error: %d", nameUtf8.c_str(), ::GetLastError());
                    }
                }
                else {
                    SERVICE_STATUS status;
                    if (!::ControlService(hService, SERVICE_CONTROL_STOP, &status)) {
                        Engine::Core::Logger::Error("Failed to stop '%s'. Error: %d", nameUtf8.c_str(), ::GetLastError());
                    }
                }
                ::CloseServiceHandle(hService);
            }
            else {
                Engine::Core::Logger::Error("Failed to open service '%s'. Access Denied?", nameUtf8.c_str());
            }
            ::CloseServiceHandle(hSCM);
        }

        static void SetStartupType(const std::string& nameUtf8, DWORD startType) {
            std::wstring wName = Engine::Core::StringUtils::Utf8ToWide(nameUtf8);

            SC_HANDLE hSCM = ::OpenSCManager(nullptr, nullptr, SC_MANAGER_CONNECT);
            if (!hSCM) return;

            // We need SERVICE_CHANGE_CONFIG rights
            SC_HANDLE hService = ::OpenServiceW(hSCM, wName.c_str(), SERVICE_CHANGE_CONFIG);
            if (hService) {
                if (::ChangeServiceConfigW(hService, SERVICE_NO_CHANGE, startType, SERVICE_NO_CHANGE, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr)) {
                    Engine::Core::Logger::Info("Changed startup type for '%s'", nameUtf8.c_str());
                }
                else {
                    Engine::Core::Logger::Error("Failed to change startup type for '%s'. Error: %d", nameUtf8.c_str(), ::GetLastError());
                }
                ::CloseServiceHandle(hService);
            }
            else {
                Engine::Core::Logger::Error("Failed to open service '%s' for config. Access Denied?", nameUtf8.c_str());
            }
            ::CloseServiceHandle(hSCM);
        }
    };
}