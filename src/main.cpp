#include "Engine/Application.h"
#include "Engine/Framework/ToolRegistry.h"
#include <memory>

namespace Features::ProcessTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateProcessTool();
}
namespace Features::ServiceTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateServiceTool();
}
// ADD THIS:
namespace Features::HardwareTool {
    std::unique_ptr<Engine::Framework::IDiagnosticTool> CreateHardwareTool();
}
// Definition of the factory function (needed if not linking the view.cpp properly, 
// but usually this goes in HardwareView.cpp. Add the factory there!)

int main(int, char**)
{
    auto& registry = Engine::Framework::ToolRegistry::Get();

    registry.Register(Features::ProcessTool::CreateProcessTool);
    registry.Register(Features::ServiceTool::CreateServiceTool);
    // ADD THIS:
    registry.Register(Features::HardwareTool::CreateHardwareTool);

    Engine::Application app(L"Tiny Diag Tool", 1280, 800);
    app.Run();

    return 0;
}