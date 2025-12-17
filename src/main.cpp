#include "Application/Application.h" 
#include "Features/HardwareTool/HardwareView.h"
#include "Framework/ToolRegistry.h"
#include <memory>

namespace Features::ProcessTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateProcessTool();
}
namespace Features::ServiceTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateServiceTool();
}
namespace Features::InputTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateInputTool();
}
namespace Features::WindowTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateWindowTool();
}
// [NEW] Autorun Tool Factory
namespace Features::AutorunTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateAutorunTool();
}

int main(int, char**)
{
    // Initialize Registry
    auto& registry = Engine::Framework::ToolRegistry::Get();

    registry.Register(Features::ProcessTool::CreateProcessTool);
    registry.Register(Features::WindowTool::CreateWindowTool);
    registry.Register(Features::ServiceTool::CreateServiceTool);
    registry.Register(Features::HardwareTool::CreateHardwareTool);
    registry.Register(Features::InputTool::CreateInputTool);

    // [NEW] Register Autorun Tool
    registry.Register(Features::AutorunTool::CreateAutorunTool);

    // Create App
    Engine::Application app(L"Tiny Diag Tool", 1280, 800);

    // Tools are created here
    auto tools = registry.CreateAllTools();

    // Run Main Loop
    app.Run();

    tools.clear();

    return 0;
}