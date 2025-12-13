#pragma once
#include <string>
#include <vector>
#include <wrl/client.h>
#include <Wbemidl.h>

namespace Engine::Core {

    class WmiWrapper {
    public:
        // Constructor with default argument
        explicit WmiWrapper(const std::wstring& nameSpace = L"ROOT\\CIMV2");
        ~WmiWrapper();

        // Disable copying
        WmiWrapper(const WmiWrapper&) = delete;
        WmiWrapper& operator=(const WmiWrapper&) = delete;

        std::vector<std::string> QueryStrings(const std::wstring& className, const std::wstring& field, const std::wstring& filter = L"");
        std::vector<long long> QueryInts(const std::wstring& className, const std::wstring& field, const std::wstring& filter = L"");

    private:
        bool Initialize();
        void Cleanup();

        std::wstring m_namespace;
        Microsoft::WRL::ComPtr<IWbemLocator> m_locator;
        Microsoft::WRL::ComPtr<IWbemServices> m_services;
        bool m_initialized = false;
    };
}