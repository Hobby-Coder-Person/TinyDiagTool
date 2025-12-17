#pragma once
#include <string>
#include "AppContext.h"

namespace Engine::Framework {
    enum class ToolCategory { File, Views, Tools, Help };

    class IDiagnosticTool {
    public:
        virtual ~IDiagnosticTool() = default;
        virtual void Init(AppContext* ctx) {}
        virtual std::string GetName() const = 0;
        virtual ToolCategory GetCategory() const = 0;
        virtual void Draw() = 0;
    };
}