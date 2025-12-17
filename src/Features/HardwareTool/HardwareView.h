#pragma once
#include "../../Engine/Framework/IDiagnosticTool.h"
#include "HardwareScanner.h"
#include <memory>

namespace Features::HardwareTool {

    // Factory Function
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateHardwareTool();

    class HardwareView : public Engine::Framework::IDiagnosticTool {
    public:
        void Init(Engine::Framework::AppContext* ctx) override;
        std::string GetName() const override { return "Hardware Monitor"; }
        Engine::Framework::ToolCategory GetCategory() const override { return Engine::Framework::ToolCategory::Tools; }
        void Draw() override;

    private:
        std::shared_ptr<HardwareScanner> m_scanner;
    };
}