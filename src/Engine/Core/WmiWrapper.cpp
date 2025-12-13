#include "WmiWrapper.h"
#include "Utils.h"
#include <comdef.h>
#include <thread>

#pragma comment(lib, "wbemuuid.lib")

using Microsoft::WRL::ComPtr;

namespace Engine::Core {

    // IMPORTANT: This definition must match the header (taking the string argument)
    WmiWrapper::WmiWrapper(const std::wstring& nameSpace)
        : m_namespace(nameSpace) {
        if (!Initialize()) {
            Logger::Error("WMI: Init failed for namespace '%S'", m_namespace.c_str());
        }
    }

    WmiWrapper::~WmiWrapper() {
        Cleanup();
    }

    bool WmiWrapper::Initialize() {
        HRESULT hr = CoInitializeEx(0, COINIT_MULTITHREADED);

        hr = CoInitializeSecurity(NULL, -1, NULL, NULL, RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE, NULL, EOAC_NONE, NULL);

        hr = CoCreateInstance(CLSID_WbemLocator, 0, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&m_locator));
        if (FAILED(hr)) return false;

        // Use the member variable m_namespace here
        hr = m_locator->ConnectServer(_bstr_t(m_namespace.c_str()), NULL, NULL, 0, NULL, 0, 0, &m_services);
        if (FAILED(hr)) return false;

        hr = CoSetProxyBlanket(m_services.Get(), RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, NULL,
            RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, NULL, EOAC_NONE);

        m_initialized = SUCCEEDED(hr);
        return m_initialized;
    }

    void WmiWrapper::Cleanup() {
        m_services.Reset();
        m_locator.Reset();
        if (m_initialized) CoUninitialize();
    }

    std::vector<std::string> WmiWrapper::QueryStrings(const std::wstring& className, const std::wstring& field, const std::wstring& filter) {
        if (!m_services) return {};
        std::vector<std::string> result;
        std::wstring query = L"SELECT " + field + L" FROM " + className;
        if (!filter.empty()) query += L" WHERE " + filter;

        ComPtr<IEnumWbemClassObject> enumerator;
        HRESULT hr = m_services->ExecQuery(_bstr_t(L"WQL"), _bstr_t(query.c_str()),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, NULL, &enumerator);

        if (FAILED(hr) || !enumerator) return {};

        IWbemClassObject* pclsObj = nullptr;
        ULONG uReturn = 0;

        while (enumerator) {
            enumerator->Next(WBEM_INFINITE, 1, &pclsObj, &uReturn);
            if (0 == uReturn) break;

            _variant_t vtProp;
            hr = pclsObj->Get(field.c_str(), 0, &vtProp, 0, 0);
            if (SUCCEEDED(hr) && vtProp.vt != VT_NULL) {
                vtProp.ChangeType(VT_BSTR);
                result.push_back(StringUtils::WideToUtf8(vtProp.bstrVal));
            }
            pclsObj->Release();
        }
        return result;
    }

    std::vector<long long> WmiWrapper::QueryInts(const std::wstring& className, const std::wstring& field, const std::wstring& filter) {
        if (!m_services) return {};
        std::vector<long long> result;
        std::wstring query = L"SELECT " + field + L" FROM " + className;
        if (!filter.empty()) query += L" WHERE " + filter;

        ComPtr<IEnumWbemClassObject> enumerator;
        HRESULT hr = m_services->ExecQuery(_bstr_t(L"WQL"), _bstr_t(query.c_str()),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, NULL, &enumerator);

        if (FAILED(hr) || !enumerator) return {};

        IWbemClassObject* pclsObj = nullptr;
        ULONG uReturn = 0;

        while (enumerator) {
            enumerator->Next(WBEM_INFINITE, 1, &pclsObj, &uReturn);
            if (0 == uReturn) break;

            _variant_t vtProp;
            hr = pclsObj->Get(field.c_str(), 0, &vtProp, 0, 0);
            if (SUCCEEDED(hr) && vtProp.vt != VT_NULL) {
                try {
                    vtProp.ChangeType(VT_I8);
                    result.push_back(vtProp.llVal);
                }
                catch (...) { result.push_back(0); }
            }
            pclsObj->Release();
        }
        return result;
    }
}