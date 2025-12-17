#include "WmiWrapper.h"
#include "../../Core/Utils.h"
#include <comdef.h>
#include <thread>
#include <algorithm>


#pragma comment(lib, "wbemuuid.lib")

using Microsoft::WRL::ComPtr;

namespace Engine::Core {

    WmiWrapper::WmiWrapper(const std::wstring& nameSpace) : m_namespace(nameSpace) {
        if (!Initialize()) {
            Logger::Error("WMI: Init failed for namespace '%S'", m_namespace.c_str());
        }
    }

    WmiWrapper::~WmiWrapper() { Cleanup(); }

    bool WmiWrapper::Initialize() {
        // Note: CoInitialize usually needs to be called per-thread. 
        // We assume the caller (WorkerThread) or Main handles COM limits, 
        // but for safety in this class we try init.
        HRESULT hr = CoInitializeEx(0, COINIT_MULTITHREADED);

        hr = CoInitializeSecurity(NULL, -1, NULL, NULL, RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE, NULL, EOAC_NONE, NULL);

        hr = CoCreateInstance(CLSID_WbemLocator, 0, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&m_locator));
        if (FAILED(hr)) return false;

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

        // [UPDATED] Safe cleanup check
        if (m_initialized) {
            CoUninitialize();
            m_initialized = false;
        }
    }

    std::vector<std::string> WmiWrapper::QueryStrings(const std::wstring& className, const std::wstring& field, const std::wstring& filter) {
        std::vector<std::string> result;
        std::wstring query = L"SELECT " + field + L" FROM " + className;
        if (!filter.empty()) query += L" WHERE " + filter;

        ExecQuery(query, [&](IWbemClassObject* obj) {
            result.push_back(StringUtils::WideToUtf8(GetString(obj, field)));
            });
        return result;
    }

    std::vector<long long> WmiWrapper::QueryInts(const std::wstring& className, const std::wstring& field, const std::wstring& filter) {
        std::vector<long long> result;
        std::wstring query = L"SELECT " + field + L" FROM " + className;
        if (!filter.empty()) query += L" WHERE " + filter;

        ExecQuery(query, [&](IWbemClassObject* obj) {
            result.push_back(GetInt(obj, field));
            });
        return result;
    }

    bool WmiWrapper::ExecQuery(const std::wstring& query, QueryCallback callback) {
        if (!m_services) return false;

        ComPtr<IEnumWbemClassObject> enumerator;
        HRESULT hr = m_services->ExecQuery(_bstr_t(L"WQL"), _bstr_t(query.c_str()),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, NULL, &enumerator);

        if (FAILED(hr) || !enumerator) return false;

        IWbemClassObject* pclsObj = nullptr;
        ULONG uReturn = 0;

        while (enumerator) {
            enumerator->Next(WBEM_INFINITE, 1, &pclsObj, &uReturn);
            if (0 == uReturn) break;

            if (pclsObj) {
                callback(pclsObj);
                pclsObj->Release();
            }
        }
        return true;
    }

    std::wstring WmiWrapper::GetString(IWbemClassObject* obj, const std::wstring& prop) {
        _variant_t vtProp;
        if (SUCCEEDED(obj->Get(prop.c_str(), 0, &vtProp, 0, 0)) && vtProp.vt != VT_NULL) {
            vtProp.ChangeType(VT_BSTR);
            return std::wstring(vtProp.bstrVal);
        }
        return L"";
    }

    long long WmiWrapper::GetInt(IWbemClassObject* obj, const std::wstring& prop) {
        _variant_t vtProp;
        if (SUCCEEDED(obj->Get(prop.c_str(), 0, &vtProp, 0, 0)) && vtProp.vt != VT_NULL) {
            try {
                vtProp.ChangeType(VT_I8);
                return vtProp.llVal;
            }
            catch (...) {}
        }
        return 0;
    }

    // Extracted from hwinfo logic for SafeArrays
    std::vector<std::string> WmiWrapper::GetStringArray(IWbemClassObject* obj, const std::wstring& prop) {
        std::vector<std::string> result;
        VARIANT vtProp;
        VariantInit(&vtProp);

        if (SUCCEEDED(obj->Get(prop.c_str(), 0, &vtProp, 0, 0))) {
            if (vtProp.vt == (VT_ARRAY | VT_BSTR)) {
                LONG lbound, ubound;
                SafeArrayGetLBound(vtProp.parray, 1, &lbound);
                SafeArrayGetUBound(vtProp.parray, 1, &ubound);
                for (LONG i = lbound; i <= ubound; ++i) {
                    BSTR bstr;
                    SafeArrayGetElement(vtProp.parray, &i, &bstr);
                    result.push_back(StringUtils::WideToUtf8(bstr));
                    SysFreeString(bstr);
                }
            }
            else if (vtProp.vt == VT_BSTR) {
                result.push_back(StringUtils::WideToUtf8(vtProp.bstrVal));
            }
        }
        VariantClear(&vtProp);
        return result;
    }
}