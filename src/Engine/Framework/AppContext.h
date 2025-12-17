#pragma once
#include <memory>
#include <vector>

// Forward declarations to avoid circular includes
namespace Features::HardwareTool { class HardwareScanner; }

namespace Engine::Framework {
    struct AppContext {
        bool isShuttingDown = false;

        // Handle to the main application window (for ShellExecute, MsgBox, etc.)
        void* mainHwnd = nullptr;

        // Shared instances of Scanners
        // We use shared_ptr so tools can share data without re-instantiating the scanner
        std::shared_ptr<Features::HardwareTool::HardwareScanner> hwScanner;
    };
}