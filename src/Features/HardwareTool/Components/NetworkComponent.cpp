#include "NetworkComponent.h"
#include "../../../Engine/Platform/WMI/WmiWrapper.h"
#include "../../../Engine/Core/Utils.h"
#include <cstdio>
#include <sstream>
#include <algorithm>
#include <iostream>

namespace Features::HardwareTool::Components {

    void NetworkComponent::Initialize() {
    }

    void NetworkComponent::Update(HardwareData& data) {
        UpdateWifi(data);

        // Populate NICs if empty (Static-ish data)
        if (data.Networks.empty()) {
            Engine::Core::WmiWrapper wmi(L"ROOT\\CIMV2");

            wmi.ExecQuery(L"SELECT Description, MACAddress, IPAddress, InterfaceIndex FROM Win32_NetworkAdapterConfiguration WHERE IPEnabled=TRUE",
                [&](IWbemClassObject* obj) {
                    NetworkInfo net;
                    net.Description = Engine::Core::StringUtils::WideToUtf8(Engine::Core::WmiWrapper::GetString(obj, L"Description"));
                    net.MAC = Engine::Core::StringUtils::WideToUtf8(Engine::Core::WmiWrapper::GetString(obj, L"MACAddress"));
                    net.InterfaceIndex = (unsigned int)Engine::Core::WmiWrapper::GetInt(obj, L"InterfaceIndex");

                    // Parse IP Array
                    std::vector<std::string> ips = Engine::Core::WmiWrapper::GetStringArray(obj, L"IPAddress");
                    net.IPs = ips; // Store all for safety

                    for (const auto& ip : ips) {
                        if (ip.find(':') != std::string::npos) {
                            // Basic IPv6 check
                            if (net.IPv6.empty()) net.IPv6 = ip;
                            else net.IPv6 += ", " + ip;
                        }
                        else {
                            // IPv4
                            if (net.IPv4.empty()) net.IPv4 = ip;
                            else net.IPv4 += ", " + ip;
                        }
                    }

                    data.Networks.push_back(net);
                });
        }
    }

    void NetworkComponent::UpdateWifi(HardwareData& data) {
        WifiInfo info;
        std::string cmd = "netsh wlan show interfaces";
        FILE* pipe = _popen(cmd.c_str(), "r");
        if (!pipe) return;

        char buffer[128];
        std::string output = "";
        while (fgets(buffer, sizeof(buffer), pipe) != NULL) output += buffer;
        _pclose(pipe);

        std::stringstream ss(output);
        std::string line;
        while (std::getline(ss, line)) {
            if (line.find("Name") != std::string::npos && line.find(":") != std::string::npos)
                info.InterfaceName = line.substr(line.find(":") + 2);
            if (line.find("State") != std::string::npos && line.find(":") != std::string::npos)
                info.State = line.substr(line.find(":") + 2);
            if (line.find("SSID") != std::string::npos && line.find("BSSID") == std::string::npos && line.find(":") != std::string::npos)
                info.SSID = line.substr(line.find(":") + 2);
            if (line.find("Signal") != std::string::npos && line.find(":") != std::string::npos)
                info.SignalQuality = line.substr(line.find(":") + 2);
        }

        auto trim = [](std::string& s) {
            s.erase(std::remove(s.begin(), s.end(), '\n'), s.end());
            s.erase(std::remove(s.begin(), s.end(), '\r'), s.end());
            s.erase(s.begin(), std::find_if(s.begin(), s.end(), [](unsigned char ch) { return !std::isspace(ch); }));
            };

        trim(info.InterfaceName); trim(info.State); trim(info.SSID); trim(info.SignalQuality);
        info.Connected = (info.State.find("connected") != std::string::npos);
        data.Wifi = info;
    }
}