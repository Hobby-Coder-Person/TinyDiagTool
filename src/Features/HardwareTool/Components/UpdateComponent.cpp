#include "UpdateComponent.h"
#include "../../../Engine/Core/Utils.h"
#include <wuapi.h>
#include <atlbase.h>

namespace Features::HardwareTool::Components {
    void UpdateComponent::Initialize() {
        if (!m_searching) {
            m_searching = true;
            m_searchThread = std::thread([this]() { RunSearch(); });
            m_searchThread.detach();
        }
    }

    void UpdateComponent::Update(HardwareData& data) {
        std::lock_guard<std::mutex> lock(m_localMutex);
        if (m_hasResult) {
            data.WindowsUpdates = m_localUpdates;
            data.UpdatesFetched = true;
        }
    }

    void UpdateComponent::RunSearch() {
        HRESULT hr = CoInitializeEx(0, COINIT_MULTITHREADED);
        if (FAILED(hr)) return;

        std::vector<UpdateEntry> found;
        CComPtr<IUpdateSession> session;
        if (SUCCEEDED(CoCreateInstance(CLSID_UpdateSession, NULL, CLSCTX_INPROC_SERVER, IID_IUpdateSession, (void**)&session))) {
            CComPtr<IUpdateSearcher> searcher;
            if (SUCCEEDED(session->CreateUpdateSearcher(&searcher))) {
                CComPtr<ISearchResult> result;
                if (SUCCEEDED(searcher->Search(CComBSTR(L"IsInstalled=0 and Type='Software' and IsHidden=0"), &result))) {
                    CComPtr<IUpdateCollection> updateList;
                    result->get_Updates(&updateList);
                    LONG count = 0;
                    updateList->get_Count(&count);
                    for (LONG i = 0; i < count; i++) {
                        CComPtr<IUpdate> update;
                        updateList->get_Item(i, &update);
                        if (update) {
                            BSTR bTitle = NULL;
                            update->get_Title(&bTitle);
                            UpdateEntry ue;
                            ue.Title = Engine::Core::StringUtils::WideToUtf8(bTitle);
                            SysFreeString(bTitle);
                            found.push_back(ue);
                        }
                    }
                }
            }
        }
        CoUninitialize();

        std::lock_guard<std::mutex> lock(m_localMutex);
        m_localUpdates = found;
        m_hasResult = true;
        m_searching = false;
    }
}