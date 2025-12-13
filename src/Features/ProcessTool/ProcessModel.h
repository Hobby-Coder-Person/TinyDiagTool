#pragma once
#include "ProcessScanner.h"
#include <algorithm>
#include <vector>
#include <functional>

namespace Features::ProcessTool {

    enum class SortColumn { PID, ParentPID, Priority, Name, Threads, Memory, CPU };

    class ProcessModel {
    private:
        ProcessScanner m_scanner;
        std::vector<ProcessInfo> m_data;
        SortColumn m_currentSortCol = SortColumn::PID;
        bool m_currentSortAsc = true;

    public:
        void Refresh() {
            m_data = m_scanner.Scan();
            ApplySort();
        }

        bool Kill(DWORD pid) {
            bool success = m_scanner.Kill(pid);
            if (success) Refresh(); // Immediate refresh to remove dead row
            return success;
        }

        const std::vector<ProcessInfo>& GetData() const { return m_data; }
        GlobalStats GetGlobalStats() { return m_scanner.GetGlobalStats(); }

        void Sort(SortColumn col, bool ascending) {
            m_currentSortCol = col;
            m_currentSortAsc = ascending;
            ApplySort();
        }

    private:
        void ApplySort() {
            if (m_data.empty()) return;

            // Define the comparator function type
            using Comparator = std::function<bool(const ProcessInfo&, const ProcessInfo&)>;
            Comparator comp;

            // Select comparator ONCE, outside the loop
            switch (m_currentSortCol) {
            case SortColumn::PID:
                comp = [](const auto& a, const auto& b) { return a.pid < b.pid; }; break;
            case SortColumn::ParentPID:
                comp = [](const auto& a, const auto& b) { return a.parentPid < b.parentPid; }; break;
            case SortColumn::Priority:
                comp = [](const auto& a, const auto& b) { return a.priority < b.priority; }; break;
            case SortColumn::Name:
                comp = [](const auto& a, const auto& b) { return a.name < b.name; }; break;
            case SortColumn::Threads:
                comp = [](const auto& a, const auto& b) { return a.threadCount < b.threadCount; }; break;
            case SortColumn::Memory:
                comp = [](const auto& a, const auto& b) { return a.memoryUsageBytes < b.memoryUsageBytes; }; break;
            case SortColumn::CPU:
                comp = [](const auto& a, const auto& b) { return a.cpuPercent < b.cpuPercent; }; break;
            default:
                return;
            }

            // Wrap with direction logic
            if (m_currentSortAsc) {
                std::sort(m_data.begin(), m_data.end(), comp);
            }
            else {
                // Reverse sort
                std::sort(m_data.begin(), m_data.end(), [&](const auto& a, const auto& b) { return comp(b, a); });
            }
        }
    };
}