#pragma once
#include <string>
#include "../Core/Utils.h" // For Logger

namespace Engine::Framework {

    // Extensibility: Add services here (e.g., Database, ConfigManager)
    struct AppContext {
        // We can pass the Logger instance or other global configs here
        // Currently empty as Logger is a singleton, but ready for future expansion
        bool isShuttingDown = false;
    };

    enum class ToolCategory { File, Views, Tools, Help };

    class IDiagnosticTool {
    public:
        virtual ~IDiagnosticTool() = default;

        // Lifecycle: Initialize with context
        virtual void Init(AppContext* ctx) {}

        virtual std::string GetName() const = 0;
        virtual ToolCategory GetCategory() const = 0;
        virtual void Draw() = 0;
    };
}