#pragma once
#include <string>
#include "ServiceScanner.h"
#include "../../Engine/Core/Utils.h"

namespace Features::ServiceTool {

    class ServiceController {
    public:
        void RequestStart(const std::string& serviceName) {
            Engine::Core::Logger::Info("Controller: Requesting start for '%s'", serviceName.c_str());
            ServiceScanner::ToggleService(serviceName, true);
        }

        void RequestStop(const std::string& serviceName) {
            Engine::Core::Logger::Info("Controller: Requesting stop for '%s'", serviceName.c_str());
            ServiceScanner::ToggleService(serviceName, false);
        }

        void RequestStartupChange(const std::string& serviceName, DWORD startType) {
            Engine::Core::Logger::Info("Controller: Changing startup for '%s'", serviceName.c_str());
            ServiceScanner::SetStartupType(serviceName, startType);
        }
    };
}