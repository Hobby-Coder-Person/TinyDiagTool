#include "HardwareView.h"
#include <imgui.h>
#include <stdio.h>
#include <cmath>
#include <algorithm>
#include <string>

namespace Features::HardwareTool {

    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateHardwareTool() {
        return std::make_unique<HardwareView>();
    }

    std::string BytesToReadable(long long bytes) {
        if (bytes < 0) return "Unknown";
        const char* suffixes[] = { "B", "KB", "MB", "GB", "TB" };
        int s = 0;
        double count = (double)bytes;
        while (count >= 1024 && s < 4) { count /= 1024; s++; }
        char buf[32];
        sprintf_s(buf, "%.2f %s", count, suffixes[s]);
        return std::string(buf);
    }

    std::string FormatUptime(long long seconds) {
        long long days = seconds / 86400; seconds %= 86400;
        long long hours = seconds / 3600; seconds %= 3600;
        long long minutes = seconds / 60; seconds %= 60;
        char buf[64];
        sprintf_s(buf, "%lldd %02lldh %02lldm", days, hours, minutes);
        return std::string(buf);
    }

    void DrawHistoryGraph(const char* label, const std::vector<float>& history, float minScale, float maxScale, float height, ImVec4 color, const char* fmt = "%.1f%%") {
        if (history.empty()) return;
        ImGui::PushStyleColor(ImGuiCol_PlotLines, color);
        ImGui::PushStyleColor(ImGuiCol_FrameBg, ImVec4(0.1f, 0.1f, 0.1f, 0.5f));

        char overlay[32];
        sprintf_s(overlay, fmt, history.back());

        ImGui::PlotLines(label, history.data(), (int)history.size(), 0, overlay, minScale, maxScale, ImVec2(-1, height));
        ImGui::PopStyleColor(2);
    }

    void HardwareView::Init(Engine::Framework::AppContext* ctx) {
        m_scanner = ctx->hwScanner;
    }

    void HardwareView::Draw() {
        if (!m_scanner) {
            ImGui::TextColored(ImVec4(1, 0, 0, 1), "Hardware Scanner not initialized.");
            return;
        }

        HardwareData data = m_scanner->GetSnapshot();

        // --- Header ---
        ImGui::TextColored(ImVec4(0, 1, 1, 1), "System Summary");
        ImGui::Text("OS: %s %s (%s) - Build %s",
            data.OS.Name.c_str(), data.OS.Version.c_str(), data.OS.Architecture.c_str(), data.OS.BuildNumber.c_str());
        ImGui::SameLine(450);
        ImGui::Text("Uptime: %s", FormatUptime(data.OS.UptimeSeconds).c_str());

        if (data.OS.PendingReboot) {
            ImGui::SameLine();
            ImGui::TextColored(ImVec4(1, 0.2f, 0.2f, 1), "[REBOOT PENDING]");
        }

        if (ImGui::BeginTabBar("HwTabs")) {

            // --- 1. SECURITY TAB ---
            if (ImGui::BeginTabItem("Security")) {
                ImGui::Spacing();
                ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "System Integrity");

                ImVec4 genuineColor = (data.Security.GenuineStatus == "Genuine") ? ImVec4(0, 1, 0, 1) : ImVec4(1, 0, 0, 1);
                ImGui::Text("License:    "); ImGui::SameLine();
                ImGui::TextColored(genuineColor, "%s", data.Security.GenuineStatus.c_str());

                ImGui::BulletText("Secure Boot: %s", data.Security.SecureBootEnabled ? "Enabled" : "Disabled / Unsupported");
                ImGui::BulletText("UAC Status:  %s", data.Security.UacEnabled ? "Enabled" : "Disabled");
                ImGui::BulletText("Fast Startup: %s", data.OS.FastStartup ? "Enabled" : "Disabled");

                ImGui::Spacing(); ImGui::Separator(); ImGui::Spacing();

                ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "Antivirus");
                ImGui::BulletText("Provider: %s", data.Security.AntivirusName.c_str());
                ImGui::BulletText("Status:   %s", data.Security.AntivirusStatus.c_str());
                ImGui::BulletText("RealTime: %s", data.Security.DefenderRealTime ? "On" : "Off");

                ImGui::Spacing(); ImGui::Separator(); ImGui::Spacing();
                ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "Windows Updates");

                if (!data.UpdatesFetched) {
                    ImGui::TextDisabled("Checking for updates...");
                    ImGui::ProgressBar(fmodf((float)ImGui::GetTime() * 0.5f, 1.0f), ImVec2(300, 0), "Searching...");
                }
                else {
                    if (data.WindowsUpdates.empty()) {
                        ImGui::TextColored(ImVec4(0, 1, 0, 1), "System is up to date.");
                    }
                    else {
                        ImGui::TextColored(ImVec4(1, 1, 0, 1), "%zu update(s) available:", data.WindowsUpdates.size());
                        if (ImGui::BeginChild("UpdatesList", ImVec2(0, 150), true)) {
                            for (const auto& up : data.WindowsUpdates) {
                                ImGui::TextColored(ImVec4(0.8f, 0.8f, 1.0f, 1.0f), "[%s]", up.KBArticle.empty() ? "N/A" : up.KBArticle.c_str());
                                ImGui::SameLine();
                                ImGui::TextUnformatted(up.Title.c_str());
                            }
                        }
                        ImGui::EndChild();
                    }
                }
                ImGui::EndTabItem();
            }

            // --- 2. CPU TAB ---
            if (ImGui::BeginTabItem("CPU")) {
                ImGui::Spacing();
                ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "%s", data.CPU.Name.c_str());
                ImGui::Text("Vendor: %s", data.CPU.Vendor.c_str());
                ImGui::Text("Config: %d Physical / %d Logical", data.CPU.PhysicalCores, data.CPU.LogicalCores);

                ImGui::Spacing(); ImGui::Separator();
                ImGui::Text("Total Utilization (%%)");
                DrawHistoryGraph("##CpuLoadGraph", data.CPU.LoadHistory, 0.0f, 100.0f, 60.0f, ImVec4(0.0f, 0.7f, 1.0f, 1.0f), "%.1f%%");

                if (data.CPU.Temperature > 0.0) {
                    ImGui::Spacing();
                    ImGui::Text("Temperature (C)");
                    ImVec4 tempColor = (data.CPU.Temperature > 80.0) ? ImVec4(1, 0, 0, 1) : ImVec4(0, 1, 0, 1);
                    DrawHistoryGraph("##CpuTempGraph", data.CPU.TempHistory, 0.0f, 100.0f, 60.0f, tempColor, "%.0f C");
                }

                if (!data.CPU.CoreLoads.empty()) {
                    ImGui::Spacing(); ImGui::Separator(); ImGui::Text("Logical Processors");
                    int columns = 4;
                    if (ImGui::BeginTable("CpuCores", columns, ImGuiTableFlags_SizingStretchSame)) {
                        for (size_t i = 0; i < data.CPU.CoreLoads.size(); i++) {
                            if (i % columns == 0) ImGui::TableNextRow();
                            ImGui::TableSetColumnIndex((int)i % columns);
                            float load = data.CPU.CoreLoads[i];
                            char overlay[32];
                            sprintf_s(overlay, "CPU %zu: %.0f%%", i, load);
                            ImGui::ProgressBar(load / 100.0f, ImVec2(-1, 0), overlay);
                        }
                        ImGui::EndTable();
                    }
                }
                ImGui::EndTabItem();
            }

            // --- 3. RAM TAB ---
            if (ImGui::BeginTabItem("RAM")) {
                long long used = data.RAM.TotalPhysical - data.RAM.FreePhysical;
                ImGui::Text("Total: %s", BytesToReadable(data.RAM.TotalPhysical).c_str());
                ImGui::Text("Used:  %s", BytesToReadable(used).c_str());
                ImGui::Spacing();
                DrawHistoryGraph("##RamGraph", data.RAM.UsageHistory, 0.0f, 100.0f, 60.0f, ImVec4(1.0f, 0.0f, 1.0f, 1.0f), "%.1f%%");

                ImGui::Spacing();
                if (ImGui::BeginTable("RamTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg)) {
                    ImGui::TableSetupColumn("Manufacturer"); ImGui::TableSetupColumn("Part #");
                    ImGui::TableSetupColumn("Capacity"); ImGui::TableSetupColumn("Speed");
                    ImGui::TableHeadersRow();
                    for (const auto& s : data.RAM.Sticks) {
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0); ImGui::Text("%s", s.Manufacturer.c_str());
                        ImGui::TableSetColumnIndex(1); ImGui::Text("%s", s.PartNumber.c_str());
                        ImGui::TableSetColumnIndex(2); ImGui::Text("%s", BytesToReadable(s.Capacity).c_str());
                        ImGui::TableSetColumnIndex(3); ImGui::Text("%d MT/s", s.Speed);
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            // --- 4. GPU & DISPLAYS TAB ---
            if (ImGui::BeginTabItem("GPU / Display")) {
                // GPUs
                if (data.GPUs.empty()) {
                    ImGui::TextDisabled("No GPU information found.");
                }
                else {
                    for (const auto& gpu : data.GPUs) {
                        ImGui::Spacing();
                        ImGui::TextColored(ImVec4(0, 1, 0, 1), "%s", gpu.Name.c_str());
                        ImGui::Text("Vendor:   %s", gpu.Vendor.c_str());
                        if (gpu.MemoryBytes > 0) ImGui::Text("VRAM:     %s", BytesToReadable(gpu.MemoryBytes).c_str());

                        ImGui::Spacing();
                        char graphId[64];
                        sprintf_s(graphId, "##GpuGraph_%llu", gpu.Luid);
                        DrawHistoryGraph(graphId, gpu.LoadHistory, 0.0f, 100.0f, 60.0f, ImVec4(1.0f, 0.8f, 0.0f, 1.0f), "%.1f%%");
                        ImGui::Separator();
                    }
                }

                // Monitors
                ImGui::Spacing();
                ImGui::TextColored(ImVec4(0, 1, 1, 1), "Connected Displays");
                if (data.Monitors.empty()) {
                    ImGui::TextDisabled("No displays detected.");
                }
                else {
                    if (ImGui::BeginTable("MonTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg)) {
                        ImGui::TableSetupColumn("Name");
                        ImGui::TableSetupColumn("Adapter");
                        ImGui::TableSetupColumn("Resolution");
                        ImGui::TableSetupColumn("ID");
                        ImGui::TableHeadersRow();

                        for (const auto& mon : data.Monitors) {
                            ImGui::TableNextRow();
                            ImGui::TableSetColumnIndex(0); ImGui::Text("%s", mon.Name.c_str());
                            ImGui::TableSetColumnIndex(1); ImGui::Text("%s", mon.ConnectionType.c_str());
                            ImGui::TableSetColumnIndex(2); ImGui::Text("%d x %d", mon.ManufactureYear, mon.ManufactureWeek); // Width x Height in struct
                            ImGui::TableSetColumnIndex(3); ImGui::TextDisabled("%s", mon.SerialNumber.c_str());
                        }
                        ImGui::EndTable();
                    }
                }
                ImGui::EndTabItem();
            }

            // --- 5. STORAGE TAB (Unified View) ---
            if (ImGui::BeginTabItem("Storage")) {
                ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "Disk Management View");

                if (ImGui::BeginTable("DiskMgmtTable", 1, ImGuiTableFlags_None)) {
                    for (const auto& d : data.Disks) {
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0);

                        // Physical Disk Header
                        ImGui::PushStyleColor(ImGuiCol_Header, ImVec4(0.15f, 0.15f, 0.2f, 1.0f));
                        bool diskOpen = ImGui::CollapsingHeader((std::string("Disk ") + std::to_string(d.Index) + ": " + d.Model).c_str(), ImGuiTreeNodeFlags_DefaultOpen);
                        ImGui::PopStyleColor();

                        if (diskOpen) {
                            ImGui::Indent(10.0f);
                            // Disk Stats
                            ImGui::Text("Serial: %s", d.SerialNumber.c_str());
                            ImGui::SameLine(200); ImGui::Text("Interface: %s", d.Interface.c_str());
                            ImGui::SameLine(400); ImGui::Text("Capacity: %s", BytesToReadable(d.Size).c_str());

                            // Health Check
                            ImGui::SameLine(600);
                            ImVec4 healthCol = (d.HealthStatus.find("Bad") != std::string::npos) ? ImVec4(1, 0, 0, 1) : ImVec4(0, 1, 0, 1);
                            ImGui::TextColored(healthCol, "Health: %s", d.HealthStatus.c_str());
                            if (d.Temperature > 0) {
                                ImGui::SameLine(); ImGui::Text("(%d C)", d.Temperature);
                            }

                            // Partition Table
                            if (ImGui::BeginTable((std::string("PartTbl") + std::to_string(d.Index)).c_str(), 6, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg | ImGuiTableFlags_SizingFixedFit)) {
                                ImGui::TableSetupColumn("Partition / Volume", ImGuiTableColumnFlags_WidthStretch);
                                ImGui::TableSetupColumn("File System", ImGuiTableColumnFlags_WidthFixed, 80);
                                ImGui::TableSetupColumn("Capacity", ImGuiTableColumnFlags_WidthFixed, 80);
                                ImGui::TableSetupColumn("Free Space", ImGuiTableColumnFlags_WidthFixed, 80);
                                ImGui::TableSetupColumn("% Free", ImGuiTableColumnFlags_WidthFixed, 60);
                                ImGui::TableSetupColumn("Status", ImGuiTableColumnFlags_WidthFixed, 100);
                                ImGui::TableHeadersRow();

                                for (const auto& p : d.Partitions) {
                                    // Partition Row
                                    ImGui::TableNextRow();
                                    ImGui::TableSetColumnIndex(0);
                                    ImGui::TextColored(ImVec4(0.5f, 0.8f, 1.0f, 1.0f), "[ Partition %d ]", p.Index);
                                    if (p.BootPartition) { ImGui::SameLine(); ImGui::TextDisabled("(Boot)"); }

                                    ImGui::TableSetColumnIndex(1); ImGui::TextDisabled(p.Type.c_str());
                                    ImGui::TableSetColumnIndex(2); ImGui::TextDisabled(BytesToReadable(p.Size).c_str());
                                    ImGui::TableSetColumnIndex(3); ImGui::TextDisabled("-");
                                    ImGui::TableSetColumnIndex(4); ImGui::TextDisabled("-");
                                    ImGui::TableSetColumnIndex(5); ImGui::TextDisabled("Offset: %s", BytesToReadable(p.StartingOffset).c_str());

                                    // Nested Volume Rows
                                    for (const auto& v : p.Volumes) {
                                        ImGui::TableNextRow();
                                        ImGui::TableSetColumnIndex(0);
                                        ImGui::Indent(15.0f);
                                        std::string volLabel = v.DeviceID;
                                        if (!v.VolumeName.empty()) volLabel += " (" + v.VolumeName + ")";
                                        ImGui::Text("%s", volLabel.c_str());
                                        ImGui::Unindent(15.0f);

                                        ImGui::TableSetColumnIndex(1); ImGui::Text("%s", v.FileSystem.c_str());
                                        ImGui::TableSetColumnIndex(2); ImGui::Text("%s", BytesToReadable(v.TotalSize).c_str());

                                        // Free Space Check
                                        ImGui::TableSetColumnIndex(3);
                                        if (v.TotalSize > 0) {
                                            float pct = ((float)v.FreeSpace / (float)v.TotalSize);
                                            ImVec4 freeCol = (pct < 0.1f) ? ImVec4(1, 0, 0, 1) : ImVec4(1, 1, 1, 1);
                                            ImGui::TextColored(freeCol, "%s", BytesToReadable(v.FreeSpace).c_str());

                                            ImGui::TableSetColumnIndex(4);
                                            ImGui::Text("%.1f%%", pct * 100.0f);
                                        }
                                        else {
                                            ImGui::Text("0 B");
                                            ImGui::TableSetColumnIndex(4); ImGui::Text("0%%");
                                        }

                                        ImGui::TableSetColumnIndex(5);
                                        if (v.HasExtendedInfo && v.PoolUnavailable > 0) {
                                            ImGui::TextColored(ImVec4(1, 0, 0, 1), "Pool Error!");
                                        }
                                        else {
                                            ImGui::Text("Healthy");
                                        }
                                    }
                                }
                                ImGui::EndTable();
                            }
                            ImGui::Unindent(10.0f);
                            ImGui::Spacing(); ImGui::Separator(); ImGui::Spacing();
                        }
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            // --- 6. NETWORK TAB ---
            if (ImGui::BeginTabItem("Network")) {
                if (!data.Wifi.InterfaceName.empty()) {
                    ImGui::TextColored(ImVec4(0, 1, 1, 1), "Wi-Fi Interface");
                    ImGui::BulletText("SSID:   %s", data.Wifi.SSID.c_str());
                    ImGui::BulletText("Signal: %s", data.Wifi.SignalQuality.c_str());
                    ImGui::BulletText("State:  %s", data.Wifi.State.c_str());
                    ImGui::Separator();
                }

                for (const auto& net : data.Networks) {
                    if (ImGui::CollapsingHeader(net.Description.c_str(), ImGuiTreeNodeFlags_DefaultOpen)) {
                        ImGui::Text("MAC Address: %s", net.MAC.c_str());
                        if (!net.IPv4.empty()) ImGui::Text("IPv4: %s", net.IPv4.c_str());
                        if (!net.IPv6.empty()) ImGui::TextDisabled("IPv6: %s", net.IPv6.c_str());
                    }
                }
                ImGui::EndTabItem();
            }

            // --- 7. BATTERY TAB ---
            if (ImGui::BeginTabItem("Battery")) {
                if (data.Batteries.empty()) {
                    ImGui::TextDisabled("No Battery Detected.");
                }

                for (const auto& bat : data.Batteries) {
                    ImGui::TextColored(ImVec4(1, 0.8f, 0, 1), "%s", bat.Name.c_str());
                    ImGui::SameLine();
                    ImGui::TextDisabled("(%s)", bat.SerialNumber.empty() ? "No Serial" : bat.SerialNumber.c_str());

                    ImGui::Separator();
                    ImGui::Spacing();

                    if (ImGui::BeginTable("BatMain", 2, ImGuiTableFlags_None)) {
                        ImGui::TableNextColumn();
                        ImGui::TextColored(ImVec4(0, 1, 1, 1), "Status & Health");

                        ImGui::Text("Power State:   "); ImGui::SameLine();
                        if (bat.PowerState.find("Charging") != std::string::npos)
                            ImGui::TextColored(ImVec4(0, 1, 0, 1), "%s", bat.PowerState.c_str());
                        else if (bat.PowerState.find("Discharging") != std::string::npos)
                            ImGui::TextColored(ImVec4(1, 0.5f, 0, 1), "%s", bat.PowerState.c_str());
                        else
                            ImGui::Text("%s", bat.PowerState.c_str());

                        ImGui::Text("Health:        %.1f%%", bat.HealthPercent);
                        ImGui::Text("Wear Level:    %.1f%%", 100.0f - bat.HealthPercent);
                        ImGui::Text("Cycle Count:   %ld", bat.CycleCount);
                        ImGui::Text("Chemistry:     %s", bat.Chemistry.c_str());

                        ImGui::TableNextColumn();
                        ImGui::TextColored(ImVec4(0, 1, 1, 1), "Capacity & Flow");

                        ImGui::Text("Current Charge: %lld mWh (%.1f%%)", bat.CurrentCapacity, bat.CapacityPercent);
                        ImGui::ProgressBar((float)bat.CapacityPercent / 100.0f, ImVec2(-1, 0), "");

                        ImGui::Text("Full Charge:    %lld mWh", bat.FullChargeCapacity);
                        ImGui::Text("Design Cap.:    %lld mWh", bat.DesignCapacity);
                        ImGui::Text("Voltage:        %.2f V", (float)bat.Voltage / 1000.0f);
                        ImGui::EndTable();
                    }
                    ImGui::Separator();
                }
                ImGui::EndTabItem();
            }

            // --- 8. MAINBOARD TAB ---
            if (ImGui::BeginTabItem("Mainboard")) {
                ImGui::Text("Manufacturer: %s", data.Mobo.Manufacturer.c_str());
                ImGui::Text("Product:      %s", data.Mobo.Product.c_str());
                ImGui::Text("Serial:       %s", data.Mobo.SerialNumber.c_str());
                ImGui::Text("Boot Device:  %s", data.OS.BootDevice.c_str());
                ImGui::EndTabItem();
            }

            ImGui::EndTabBar();
        }
    }
}