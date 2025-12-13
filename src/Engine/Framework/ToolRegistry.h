#pragma once
#include <vector>
#include <functional>
#include <memory>
#include "IDiagnosticTool.h"

namespace Engine::Framework {

    using ToolFactory = std::function<std::unique_ptr<IDiagnosticTool>()>;

    class ToolRegistry {
    public:
        static ToolRegistry& Get() {
            static ToolRegistry instance;
            return instance;
        }

        void Register(ToolFactory factory) {
            m_factories.push_back(factory);
        }

        std::vector<std::unique_ptr<IDiagnosticTool>> CreateAllTools() {
            std::vector<std::unique_ptr<IDiagnosticTool>> tools;
            for (auto& f : m_factories) {
                tools.push_back(f());
            }
            return tools;
        }

    private:
        std::vector<ToolFactory> m_factories;
    };
}