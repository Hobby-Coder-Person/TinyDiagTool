#include "NetworkScanner.h"

namespace Features::ProcessTool::Scanners {
    std::unordered_map<DWORD, int> NetworkScanner::GetNetworkMap() {
        std::unordered_map<DWORD, int> map;
        ULONG size = sizeof(MIB_TCPTABLE_OWNER_PID);

#pragma warning(push)
#pragma warning(disable: 28020)
        // First call to get size
        GetExtendedTcpTable(NULL, &size, FALSE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);

        std::vector<BYTE> buffer(size);
        if (GetExtendedTcpTable(buffer.data(), &size, FALSE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) == NO_ERROR) {
            auto* table = reinterpret_cast<PMIB_TCPTABLE_OWNER_PID>(buffer.data());
            for (DWORD i = 0; i < table->dwNumEntries; i++) {
                map[table->table[i].dwOwningPid]++;
            }
        }
#pragma warning(pop)
        return map;
    }
}