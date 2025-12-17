#pragma once
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <vector>
#include <unordered_map>

#pragma comment(lib, "iphlpapi.lib")
#pragma comment(lib, "ws2_32.lib")

namespace Features::ProcessTool::Scanners {
    class NetworkScanner {
    public:
        static std::unordered_map<DWORD, int> GetNetworkMap();
    };
}