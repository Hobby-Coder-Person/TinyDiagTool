#include <memory>
#include <string>
#include "../../Engine/Framework/IDiagnosticTool.h"
#include "../../Engine/Framework/ToolRegistry.h"
#include "../../Win32/Security.h"
#include "../../Engine/Framework/AppContext.h"

// New Modular Includes
#include "ProcessModel.h"
#include "ProcessDebugger.h"
#include "Views/ProcessTableView.h"
#include "Views/Debugger/ProcessDebuggerView.h"

using namespace Engine::Framework;

namespace Features::ProcessTool {

    class ProcessToolImpl : public IDiagnosticTool {
    private:
        ProcessModel m_model;
        ProcessDebugger m_debugger;

        // Views
        Views::ProcessTableView m_tableView;
        Views::Debugger::ProcessDebuggerView m_debuggerView;

        bool m_autoRefresh = true;
        float m_refreshTimer = 0.0f;
        bool m_isAdmin = false;
        AppContext* m_context = nullptr;

    public:
        ProcessToolImpl()
            : m_tableView(m_model, m_debugger),
            m_debuggerView(m_debugger)
        {
            m_model.Refresh();
            m_isAdmin = Win32::Security::IsRunAsAdmin();
            m_tableView.SetAdminStatus(m_isAdmin);
        }

        void Init(AppContext* ctx) override {
            m_context = ctx;
            m_tableView.SetWindowHandle(m_context ? m_context->mainHwnd : nullptr);
        }

        std::string GetName() const override { return "Process Explorer"; }

        // [FIX] Explicitly qualified ToolCategory to fix compilation error C3646/C2059
        Engine::Framework::ToolCategory GetCategory() const override { return Engine::Framework::ToolCategory::Views; }

        void Draw() override {
            // State Machine: Debugger OR Table
            if (m_debuggerView.IsOpen()) {
                m_debuggerView.Draw();
            }
            else {
                // Table returns a PID if "Debug" is clicked
                DWORD pidToDebug = m_tableView.Draw(m_autoRefresh, true);
                if (pidToDebug != 0) {
                    // Find name for the view title
                    std::string name = "Unknown";
                    for (const auto& p : m_model.GetData()) {
                        if (p.pid == pidToDebug) { name = p.name; break; }
                    }
                    m_debuggerView.Open(pidToDebug, name);
                }

                if (m_autoRefresh) {
                    m_refreshTimer += ImGui::GetIO().DeltaTime;
                    if (m_refreshTimer > 1.0f) {
                        m_model.Refresh();
                        m_refreshTimer = 0.0f;
                    }
                }
            }
        }
    };

    std::unique_ptr<IDiagnosticTool> CreateProcessTool() {
        return std::make_unique<ProcessToolImpl>();
    }
}