#include "HardwareView.h"
#include <imgui.h>
#include <stdio.h>

namespace Features::HardwareTool {

    std::string BytesToReadable(long long bytes) {
        if (bytes < 0) return "Unknown";
        const char* suffixes[] = { "B", "KB", "MB", "GB", "TB" };
        int s = 0;
        double count = (double)bytes;
        while (count >= 1024 && s < 4) {
            count /= 1024;
            s++;
        }
        char buf[32];
        sprintf_s(buf, "%.2f %s", count, suffixes[s]);
        return std::string(buf);
    }

    std::string FormatUptime(long long seconds) {
        long long days = seconds / 86400;
        seconds %= 86400;
        long long hours = seconds / 3600;
        seconds %= 3600;
        long long minutes = seconds / 60;
        seconds %= 60;
        char buf[64];
        if (days > 0) sprintf_s(buf, "%lldd %lldh %lldm %llds", days, hours, minutes, seconds);
        else if (hours > 0) sprintf_s(buf, "%lldh %lldm %llds", hours, minutes, seconds);
        else sprintf_s(buf, "%lldm %llds", minutes, seconds);
        return std::string(buf);
    }

    void HardwareView::Init(Engine::Framework::AppContext* ctx) {
        m_scanner = std::make_unique<HardwareScanner>();
    }

    void HardwareView::Draw() {
        if (!m_scanner) return;
        auto data = m_scanner->GetSnapshot();

        // System Header
        ImGui::TextColored(ImVec4(0, 1, 1, 1), "System Information");
        ImGui::Text("OS:     %s", data.OS.Name.c_str());
        ImGui::Text("Ver:    %s (Build %s) %s", data.OS.Version.c_str(), data.OS.BuildNumber.c_str(), data.OS.Architecture.c_str());
        ImGui::Text("Uptime: %s", FormatUptime(data.OS.UptimeSeconds).c_str());

        // Show generic sensors if found (like Motherboard zones)
        if (!data.GenericThermals.empty()) {
            ImGui::SameLine();
            ImGui::TextDisabled("|");
            ImGui::SameLine();
            for (const auto& t : data.GenericThermals) {
                ImGui::Text("%s: %.0fC ", t.Name.c_str(), t.TemperatureC);
                ImGui::SameLine();
            }
        }
        ImGui::Separator();

        if (ImGui::BeginTabBar("HwTabs")) {

            // --- CPU ---
            if (ImGui::BeginTabItem("CPU")) {
                ImGui::Spacing();
                ImGui::TextColored(ImVec4(0.4f, 1.0f, 0.4f, 1.0f), "%s", data.CPU.Name.c_str());
                ImGui::Text("Vendor: %s", data.CPU.Vendor.c_str());
                ImGui::Text("Cores:  %d Physical / %d Logical", data.CPU.PhysicalCores, data.CPU.LogicalCores);
                ImGui::Text("L3 Cache: %lld KB", data.CPU.L3Cache);

                ImGui::Separator();

                // Temp
                if (data.CPU.Temperature > 0) {
                    ImGui::Text("Temperature: %.1f C", data.CPU.Temperature);
                }
                else {
                    ImGui::TextDisabled("Temperature: Sensor not available");
                }

                ImGui::Text("Speed: %lld MHz (Max: %lld)", data.CPU.CurrentClockMhz, data.CPU.MaxClockMhz);

                char buf[32]; sprintf_s(buf, "Load: %.1f%%", data.CPU.LoadPercent);
                ImGui::ProgressBar((float)data.CPU.LoadPercent / 100.0f, ImVec2(-1, 0), buf);
                ImGui::EndTabItem();
            }

            // --- GPU ---
            if (ImGui::BeginTabItem("GPU")) {
                for (const auto& gpu : data.GPUs) {
                    ImGui::PushID(gpu.Name.c_str());
                    if (ImGui::CollapsingHeader(gpu.Name.c_str(), ImGuiTreeNodeFlags_DefaultOpen)) {
                        ImGui::Text("Driver: %s", gpu.DriverVersion.c_str());
                        ImGui::Text("Processor: %s", gpu.VideoProcessor.c_str());
                        ImGui::Text("VRAM: %s", BytesToReadable(gpu.VRAM).c_str());

                        if (gpu.Temperature > 0)
                            ImGui::TextColored(ImVec4(1, 0.5f, 0, 1), "Temperature: %.1f C", gpu.Temperature);
                        else
                            ImGui::TextDisabled("Temperature: Sensor not available (Check Drivers)");
                    }
                    ImGui::PopID();
                }
                ImGui::EndTabItem();
            }

            // --- Memory ---
            if (ImGui::BeginTabItem("Memory")) {
                ImGui::Spacing();
                long long used = data.RAM.TotalPhysical - data.RAM.FreePhysical;
                float usagePct = (data.RAM.TotalPhysical > 0) ? (float)used / (float)data.RAM.TotalPhysical : 0.0f;

                ImGui::Text("Total: %s", BytesToReadable(data.RAM.TotalPhysical).c_str());
                ImGui::Text("Free:  %s", BytesToReadable(data.RAM.FreePhysical).c_str());
                ImGui::ProgressBar(usagePct, ImVec2(-1, 0), "Usage");

                if (ImGui::BeginTable("RamTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg)) {
                    ImGui::TableSetupColumn("Slot");
                    ImGui::TableSetupColumn("Manufacturer");
                    ImGui::TableSetupColumn("Capacity");
                    ImGui::TableSetupColumn("Speed");
                    ImGui::TableHeadersRow();

                    for (size_t i = 0; i < data.RAM.Sticks.size(); i++) {
                        const auto& s = data.RAM.Sticks[i];
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0); ImGui::Text("#%zu", i + 1);
                        ImGui::TableSetColumnIndex(1); ImGui::Text("%s", s.Manufacturer.c_str());
                        ImGui::TableSetColumnIndex(2); ImGui::Text("%s", BytesToReadable(s.Capacity).c_str());
                        ImGui::TableSetColumnIndex(3); ImGui::Text("%d MT/s", s.Speed);
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            // --- Storage ---
            if (ImGui::BeginTabItem("Storage")) {
                if (ImGui::BeginTable("DiskTable", 4, ImGuiTableFlags_Borders | ImGuiTableFlags_RowBg)) {
                    ImGui::TableSetupColumn("Model");
                    ImGui::TableSetupColumn("Interface");
                    ImGui::TableSetupColumn("Size");
                    ImGui::TableSetupColumn("Temp"); // New Column
                    ImGui::TableHeadersRow();

                    for (const auto& d : data.Disks) {
                        ImGui::TableNextRow();
                        ImGui::TableSetColumnIndex(0); ImGui::Text("%s", d.Model.c_str());
                        ImGui::TableSetColumnIndex(1); ImGui::Text("%s", d.Interface.c_str());
                        ImGui::TableSetColumnIndex(2); ImGui::Text("%s", BytesToReadable(d.Size).c_str());
                        ImGui::TableSetColumnIndex(3);
                        if (d.Temperature > 0) ImGui::Text("%.0f C", d.Temperature);
                        else ImGui::TextDisabled("-");
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            // --- Mainboard ---
            if (ImGui::BeginTabItem("Mainboard")) {
                ImGui::Text("Manufacturer: %s", data.Mobo.Manufacturer.c_str());
                ImGui::Text("Product:      %s", data.Mobo.Product.c_str());
                ImGui::Text("Version:      %s", data.Mobo.Version.c_str());
                ImGui::Separator();
                ImGui::Text("Boot Device:  %s", data.OS.BootDevice.c_str());
                ImGui::EndTabItem();
            }

            ImGui::EndTabBar();
        }
    }

    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateHardwareTool() {
        return std::make_unique<HardwareView>();
    }
}