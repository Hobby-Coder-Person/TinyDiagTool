#pragma once
#include <string>
#include <vector>
#include <functional>
#include <wrl/client.h>
#include <Wbemidl.h>
#include <comdef.h>

namespace Engine::Core {

    class WmiWrapper {
    public:
        explicit WmiWrapper(const std::wstring& nameSpace = L"ROOT\\CIMV2");
        ~WmiWrapper();

        WmiWrapper(const WmiWrapper&) = delete;
        WmiWrapper& operator=(const WmiWrapper&) = delete;

        // Existing helpers
        std::vector<std::string> QueryStrings(const std::wstring& className, const std::wstring& field, const std::wstring& filter = L"");
        std::vector<long long> QueryInts(const std::wstring& className, const std::wstring& field, const std::wstring& filter = L"");

        // NEW: Execute a raw query and run a callback for each result object.
        // This allows complex parsing (arrays, multiple fields per row) needed for Network/Disk mapping.
        using QueryCallback = std::function<void(IWbemClassObject*)>;
        bool ExecQuery(const std::wstring& query, QueryCallback callback);

        // NEW: Helper to extract variant from object
        static std::wstring GetString(IWbemClassObject* obj, const std::wstring& prop);
        static long long GetInt(IWbemClassObject* obj, const std::wstring& prop);
        static std::vector<std::string> GetStringArray(IWbemClassObject* obj, const std::wstring& prop);

    private:
        bool Initialize();
        void Cleanup();

        std::wstring m_namespace;
        Microsoft::WRL::ComPtr<IWbemLocator> m_locator;
        Microsoft::WRL::ComPtr<IWbemServices> m_services;
        bool m_initialized = false;
    };
}