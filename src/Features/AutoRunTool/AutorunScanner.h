#pragma once
#include <vector>
#include <string>
#include <memory>
#include <windows.h>
#include <shlobj.h>
#include <algorithm>
#include <taskschd.h>
#include <comdef.h>
#include <wintrust.h>
#include <softpub.h>
#include <wincrypt.h>
#include <shlwapi.h>
#include "../../Engine/Core/Utils.h"

// Link against required libraries
#pragma comment(lib, "taskschd.lib")
#pragma comment(lib, "comsupp.lib")
#pragma comment(lib, "wintrust.lib")
#pragma comment(lib, "version.lib")
#pragma comment(lib, "shlwapi.lib")
#pragma comment(lib, "crypt32.lib")

namespace Features::AutorunTool {

    // -------------------------------------------------------------------------
    // Safety Wrappers (RAII)
    // -------------------------------------------------------------------------

    // Auto-closes HKEY resources
    class ScopedKey {
        HKEY m_hKey = NULL;
    public:
        ScopedKey() = default;
        ~ScopedKey() { Close(); }

        // Disable copy, allow move
        ScopedKey(const ScopedKey&) = delete;
        ScopedKey& operator=(const ScopedKey&) = delete;
        ScopedKey(ScopedKey&& other) noexcept : m_hKey(other.m_hKey) { other.m_hKey = NULL; }

        operator HKEY() const { return m_hKey; }
        HKEY* operator&() { return &m_hKey; }

        void Close() {
            if (m_hKey) {
                ::RegCloseKey(m_hKey);
                m_hKey = NULL;
            }
        }
    };

    // Lightweight BSTR wrapper to replace _bstr_t and prevent crashes
    class ScopedBSTR {
        BSTR m_str = NULL;
    public:
        ScopedBSTR() = default;
        ~ScopedBSTR() { if (m_str) ::SysFreeString(m_str); }

        // Address-of operator for COM methods that write to BSTR*
        BSTR* operator&() {
            if (m_str) { ::SysFreeString(m_str); m_str = NULL; }
            return &m_str;
        }

        operator BSTR() const { return m_str; }

        std::string ToString() const {
            return Engine::Core::StringUtils::WideToUtf8(m_str ? m_str : L"");
        }
    };

    // Auto-initializes and Uninitializes COM on the current thread
    class ScopedCoInit {
        HRESULT m_hr;
    public:
        ScopedCoInit() {
            m_hr = ::CoInitializeEx(NULL, COINIT_MULTITHREADED);
        }
        ~ScopedCoInit() {
            if (SUCCEEDED(m_hr)) {
                ::CoUninitialize();
            }
        }
        bool Succeeded() const { return SUCCEEDED(m_hr) || m_hr == RPC_E_CHANGED_MODE; }
    };

    // -------------------------------------------------------------------------
    // Helpers: Digital Signatures & Version Info
    // -------------------------------------------------------------------------
    namespace SecurityUtils {
        static std::string GetVersionString(const std::string& filePath, const std::string& key) {
            DWORD handle = 0;
            DWORD size = ::GetFileVersionInfoSizeA(filePath.c_str(), &handle);
            if (size == 0) return "";

            std::vector<BYTE> buffer(size);
            if (!::GetFileVersionInfoA(filePath.c_str(), handle, size, buffer.data())) return "";

            struct LANGANDCODEPAGE { WORD wLanguage; WORD wCodePage; } *lpTranslate;
            UINT cbTranslate = 0;

            if (::VerQueryValueA(buffer.data(), "\\VarFileInfo\\Translation", (LPVOID*)&lpTranslate, &cbTranslate)) {
                char subBlock[100];
                sprintf_s(subBlock, "\\StringFileInfo\\%04x%04x\\%s", lpTranslate[0].wLanguage, lpTranslate[0].wCodePage, key.c_str());

                char* result = nullptr;
                UINT len = 0;
                if (::VerQueryValueA(buffer.data(), subBlock, (LPVOID*)&result, &len) && len > 0) {
                    return std::string(result);
                }
            }
            return "";
        }

        static std::string VerifySignature(const std::string& filePath) {
            std::wstring wPath = Engine::Core::StringUtils::Utf8ToWide(filePath);
            WINTRUST_FILE_INFO fileData = { 0 };
            fileData.cbStruct = sizeof(fileData);
            fileData.pcwszFilePath = wPath.c_str();

            WINTRUST_DATA data = { 0 };
            data.cbStruct = sizeof(data);
            data.dwUIChoice = WTD_UI_NONE;
            data.fdwRevocationChecks = WTD_REVOKE_NONE;
            data.dwUnionChoice = WTD_CHOICE_FILE;
            data.pFile = &fileData;

            GUID policyGuid = WINTRUST_ACTION_GENERIC_VERIFY_V2;
            LONG status = ::WinVerifyTrust(NULL, &policyGuid, &data);

            if (status == ERROR_SUCCESS) return "Verified";
            if (status == TRUST_E_NOSIGNATURE) return "Unsigned";
            return "Invalid/Untrusted";
        }
    }

    // -------------------------------------------------------------------------
    // Unified Persistence Model
    // -------------------------------------------------------------------------

    class PersistenceEntry {
    public:
        std::string name;
        std::string path;
        std::string location;
        std::string resolvedPath;

        std::string publisher;
        std::string description;
        std::string signatureStatus;
        bool isEnabled = true;

        virtual ~PersistenceEntry() = default;

        virtual bool Toggle() = 0;
        virtual bool Delete() = 0;
        virtual std::string GetType() const = 0;

        void Enrich() {
            try {
                resolvedPath = path;
                if (resolvedPath.empty()) return;

                // Remove quotes
                if (resolvedPath.front() == '"') {
                    size_t end = resolvedPath.find('"', 1);
                    if (end != std::string::npos) resolvedPath = resolvedPath.substr(1, end - 1);
                }
                else {
                    size_t space = resolvedPath.find(' ');
                    if (space != std::string::npos && resolvedPath.find(".exe") != std::string::npos) {
                        std::string potential = resolvedPath.substr(0, space);
                        if (::PathFileExistsA(potential.c_str())) resolvedPath = potential;
                    }
                }

                if (::PathFileExistsA(resolvedPath.c_str())) {
                    signatureStatus = SecurityUtils::VerifySignature(resolvedPath);
                    publisher = SecurityUtils::GetVersionString(resolvedPath, "CompanyName");
                    description = SecurityUtils::GetVersionString(resolvedPath, "FileDescription");
                }
                else {
                    signatureStatus = "File Not Found";
                }
            }
            catch (...) {
                signatureStatus = "Error";
            }
        }

        virtual int GetRiskScore() const {
            int score = 0;
            // 1. Signature Trust
            if (signatureStatus == "Verified") {
                if (publisher.find("Microsoft") != std::string::npos || description.find("Microsoft") != std::string::npos)
                    score -= 50;
                else
                    score -= 10;
            }
            else if (signatureStatus == "Unsigned") {
                score += 20;
            }
            else if (signatureStatus == "File Not Found") {
                score += 50;
            }

            // 2. Location Heuristics
            std::string lowerPath = path;
            std::transform(lowerPath.begin(), lowerPath.end(), lowerPath.begin(), ::tolower);

            if (lowerPath.find("appdata") != std::string::npos) score += 30;
            if (lowerPath.find("temp") != std::string::npos) score += 50;

            // 3. LOLBins
            if (lowerPath.find("powershell") != std::string::npos) score += 30;
            if (lowerPath.find("cmd.exe") != std::string::npos) score += 20;
            if (lowerPath.find("wscript") != std::string::npos) score += 30;

            return std::max(0, std::min(100, score));
        }

        void OpenFileLocation() {
            if (resolvedPath.empty()) return;
            std::string param = "/select,\"" + resolvedPath + "\"";
            ::ShellExecuteA(NULL, "open", "explorer.exe", param.c_str(), NULL, SW_SHOWNORMAL);
        }

        void SearchOnline() {
            std::string query = "https://www.google.com/search?q=" + name + " " + publisher + " filename";
            ::ShellExecuteA(NULL, "open", query.c_str(), NULL, NULL, SW_SHOWNORMAL);
        }
    };

    // 1. Registry Entry
    class RegistryRunEntry : public PersistenceEntry {
        HKEY GetRoot() const { return (location.find("HKLM") != std::string::npos) ? HKEY_LOCAL_MACHINE : HKEY_CURRENT_USER; }
    public:
        std::string fullRegPath;
        std::string GetType() const override { return "Registry"; }

        bool Toggle() override {
            return isEnabled ? Disable() : Enable();
        }

        bool Disable() {
            ScopedKey hKey;
            ScopedKey hSubKey;
            HKEY hRoot = GetRoot();

            if (::RegOpenKeyExA(hRoot, fullRegPath.c_str(), 0, KEY_READ | KEY_WRITE, &hKey) != ERROR_SUCCESS) return false;

            std::string disabledPath = fullRegPath + "\\AutorunsDisabled";
            if (::RegCreateKeyExA(hRoot, disabledPath.c_str(), 0, NULL, REG_OPTION_NON_VOLATILE, KEY_WRITE, NULL, &hSubKey, NULL) == ERROR_SUCCESS) {
                char data[1024];
                DWORD dataSize = sizeof(data);
                DWORD type = 0;
                if (::RegQueryValueExA(hKey, name.c_str(), NULL, &type, (LPBYTE)data, &dataSize) == ERROR_SUCCESS) {
                    ::RegSetValueExA(hSubKey, name.c_str(), 0, type, (LPBYTE)data, dataSize);
                    ::RegDeleteValueA(hKey, name.c_str());
                    isEnabled = false;
                    return true;
                }
            }
            return false;
        }

        bool Enable() {
            ScopedKey hKey;
            ScopedKey hSubKey;
            HKEY hRoot = GetRoot();
            std::string disabledPath = fullRegPath + "\\AutorunsDisabled";

            if (::RegOpenKeyExA(hRoot, disabledPath.c_str(), 0, KEY_READ | KEY_WRITE, &hSubKey) != ERROR_SUCCESS) return false;
            if (::RegOpenKeyExA(hRoot, fullRegPath.c_str(), 0, KEY_WRITE, &hKey) != ERROR_SUCCESS) return false;

            char data[1024];
            DWORD dataSize = sizeof(data);
            DWORD type = 0;
            if (::RegQueryValueExA(hSubKey, name.c_str(), NULL, &type, (LPBYTE)data, &dataSize) == ERROR_SUCCESS) {
                ::RegSetValueExA(hKey, name.c_str(), 0, type, (LPBYTE)data, dataSize);
                ::RegDeleteValueA(hSubKey, name.c_str());
                isEnabled = true;
                return true;
            }
            return false;
        }

        bool Delete() override {
            ScopedKey hKey;
            if (::RegOpenKeyExA(GetRoot(), fullRegPath.c_str(), 0, KEY_SET_VALUE, &hKey) == ERROR_SUCCESS) {
                return ::RegDeleteValueA(hKey, name.c_str()) == ERROR_SUCCESS;
            }
            return false;
        }
    };

    // 2. File System Entry
    class FileSystemEntry : public PersistenceEntry {
    public:
        std::string GetType() const override { return "File"; }

        bool Toggle() override { return isEnabled ? Disable() : Enable(); }

        bool Disable() {
            std::string dir = path.substr(0, path.find_last_of('\\'));
            std::string disabledDir = dir + "\\AutorunsDisabled";
            std::string filename = path.substr(path.find_last_of('\\') + 1);
            std::string newPath = disabledDir + "\\" + filename;

            ::CreateDirectoryA(disabledDir.c_str(), NULL);
            if (::MoveFileA(path.c_str(), newPath.c_str())) {
                path = newPath;
                isEnabled = false;
                return true;
            }
            return false;
        }

        bool Enable() {
            size_t pos = path.find("\\AutorunsDisabled");
            if (pos == std::string::npos) return false;

            std::string dir = path.substr(0, pos);
            std::string filename = path.substr(path.find_last_of('\\') + 1);
            std::string newPath = dir + "\\" + filename;

            if (::MoveFileA(path.c_str(), newPath.c_str())) {
                path = newPath;
                isEnabled = true;
                return true;
            }
            return false;
        }

        bool Delete() override {
            return ::DeleteFileA(path.c_str()) != 0;
        }
    };

    // 3. Scheduled Task Entry
    class TaskEntry : public PersistenceEntry {
    public:
        std::string fullTaskPath;
        std::string author;

        std::string GetType() const override { return "Scheduled Task"; }

        bool Toggle() override {
            ScopedCoInit com;
            if (!com.Succeeded()) return false;

            ITaskService* pService = NULL;
            bool success = false;

            if (SUCCEEDED(CoCreateInstance(CLSID_TaskScheduler, NULL, CLSCTX_INPROC_SERVER, IID_ITaskService, (void**)&pService))) {
                if (SUCCEEDED(pService->Connect(_variant_t(), _variant_t(), _variant_t(), _variant_t()))) {
                    ITaskFolder* pRoot = NULL;
                    if (SUCCEEDED(pService->GetFolder(_bstr_t(L"\\"), &pRoot))) {
                        IRegisteredTask* pTask = NULL;
                        _bstr_t bFullPath = Engine::Core::StringUtils::Utf8ToWide(fullTaskPath).c_str();

                        if (SUCCEEDED(pRoot->GetTask(bFullPath, &pTask))) {
                            VARIANT_BOOL newState = isEnabled ? VARIANT_FALSE : VARIANT_TRUE;
                            if (SUCCEEDED(pTask->put_Enabled(newState))) {
                                isEnabled = !isEnabled;
                                success = true;
                            }
                            pTask->Release();
                        }
                        pRoot->Release();
                    }
                }
                pService->Release();
            }
            return success;
        }

        bool Delete() override {
            return false;
        }
    };

    // -------------------------------------------------------------------------
    // Scanner
    // -------------------------------------------------------------------------

    class AutorunScanner {
    public:
        static std::vector<std::shared_ptr<PersistenceEntry>> Scan() {
            std::vector<std::shared_ptr<PersistenceEntry>> results;

            try {
                ScanRegistry(HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Run", "HKCU Run", results);
                ScanRegistry(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run", "HKLM Run", results);
                ScanRegistry(HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run", "HKLM Run (32-bit)", results);

                ScanRegistry(HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Run\\AutorunsDisabled", "HKCU Run", results, false);
                ScanRegistry(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run\\AutorunsDisabled", "HKLM Run", results, false);

                ScanFolder(FOLDERID_Startup, "Startup (User)", results);
                ScanFolder(FOLDERID_CommonStartup, "Startup (Common)", results);

                ScanTasks(results);

                for (auto& entry : results) {
                    entry->Enrich();
                }
            }
            catch (...) {
                Engine::Core::Logger::Error("Critical error during Autorun Scan.");
            }

            return results;
        }

    private:
        static void ScanRegistry(HKEY hRoot, const char* subKey, const std::string& label, std::vector<std::shared_ptr<PersistenceEntry>>& out, bool enabled = true) {
            ScopedKey hKey;
            if (::RegOpenKeyExA(hRoot, subKey, 0, KEY_READ, &hKey) == ERROR_SUCCESS) {
                DWORD idx = 0;
                char name[256];
                char data[1024];
                DWORD nameLen, dataLen, type;

                while (true) {
                    nameLen = sizeof(name);
                    dataLen = sizeof(data);
                    LONG ret = ::RegEnumValueA(hKey, idx++, name, &nameLen, NULL, &type, (LPBYTE)data, &dataLen);
                    if (ret == ERROR_NO_MORE_ITEMS) break;

                    if (ret == ERROR_SUCCESS) {
                        auto entry = std::make_shared<RegistryRunEntry>();
                        entry->name = name;
                        entry->path = data;
                        entry->location = label;
                        entry->fullRegPath = enabled ? subKey : std::string(subKey).substr(0, std::string(subKey).rfind('\\'));
                        entry->isEnabled = enabled;
                        out.push_back(entry);
                    }
                }
            }
        }

        static void ScanFolder(REFKNOWNFOLDERID rfid, const std::string& label, std::vector<std::shared_ptr<PersistenceEntry>>& out) {
            PWSTR path = nullptr;
            if (SUCCEEDED(::SHGetKnownFolderPath(rfid, 0, NULL, &path))) {
                std::string folderPath = Engine::Core::StringUtils::WideToUtf8(path);
                ::CoTaskMemFree(path);

                ScanDirectory(folderPath, label, out, true);
                ScanDirectory(folderPath + "\\AutorunsDisabled", label, out, false);
            }
        }

        static void ScanDirectory(const std::string& dir, const std::string& label, std::vector<std::shared_ptr<PersistenceEntry>>& out, bool enabled) {
            std::string search = dir + "\\*";
            WIN32_FIND_DATAA fd;
            HANDLE hFind = ::FindFirstFileA(search.c_str(), &fd);
            if (hFind != INVALID_HANDLE_VALUE) {
                do {
                    if (!(fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)) {
                        auto entry = std::make_shared<FileSystemEntry>();
                        entry->name = fd.cFileName;
                        entry->path = dir + "\\" + fd.cFileName;
                        entry->location = label;
                        entry->isEnabled = enabled;
                        out.push_back(entry);
                    }
                } while (::FindNextFileA(hFind, &fd));
                ::FindClose(hFind);
            }
        }

        static void ScanTasks(std::vector<std::shared_ptr<PersistenceEntry>>& out) {
            ScopedCoInit com;
            if (!com.Succeeded()) return;

            ITaskService* pService = NULL;
            if (SUCCEEDED(CoCreateInstance(CLSID_TaskScheduler, NULL, CLSCTX_INPROC_SERVER, IID_ITaskService, (void**)&pService))) {
                if (SUCCEEDED(pService->Connect(_variant_t(), _variant_t(), _variant_t(), _variant_t()))) {
                    ITaskFolder* pRoot = NULL;
                    if (SUCCEEDED(pService->GetFolder(_bstr_t(L"\\"), &pRoot))) {
                        ProcessTaskFolder(pRoot, out);

                        ITaskFolder* pMs = NULL;
                        if (SUCCEEDED(pRoot->GetFolder(_bstr_t(L"Microsoft"), &pMs))) {
                            ITaskFolder* pWin = NULL;
                            if (SUCCEEDED(pMs->GetFolder(_bstr_t(L"Windows"), &pWin))) {
                                ProcessTaskFolder(pWin, out, true);
                                pWin->Release();
                            }
                            pMs->Release();
                        }
                        pRoot->Release();
                    }
                }
                pService->Release();
            }
        }

        static void ProcessTaskFolder(ITaskFolder* pFolder, std::vector<std::shared_ptr<PersistenceEntry>>& out, bool recursive = false) {
            IRegisteredTaskCollection* pTasks = NULL;
            if (SUCCEEDED(pFolder->GetTasks(TASK_ENUM_HIDDEN, &pTasks))) {
                LONG count = 0;
                pTasks->get_Count(&count);
                for (LONG i = 0; i < count; i++) {
                    IRegisteredTask* pTask = NULL;
                    // Use manual VARIANT to ensure safety
                    VARIANT idx;
                    VariantInit(&idx);
                    idx.vt = VT_I4;
                    idx.lVal = i + 1;

                    if (SUCCEEDED(pTasks->get_Item(idx, &pTask))) {
                        ProcessSingleTask(pTask, out);
                        pTask->Release();
                    }
                }
                pTasks->Release();
            }

            if (recursive) {
                ITaskFolderCollection* pSubFolders = NULL;
                if (SUCCEEDED(pFolder->GetFolders(0, &pSubFolders))) {
                    LONG count = 0;
                    pSubFolders->get_Count(&count);
                    for (LONG i = 0; i < count; i++) {
                        ITaskFolder* sub = NULL;
                        if (SUCCEEDED(pSubFolders->get_Item(_variant_t(i + 1), &sub))) {
                            ProcessTaskFolder(sub, out, true);
                            sub->Release();
                        }
                    }
                    pSubFolders->Release();
                }
            }
        }

        static void ProcessSingleTask(IRegisteredTask* pTask, std::vector<std::shared_ptr<PersistenceEntry>>& out) {
            // Reverted to ScopedBSTR (safe wrapper around BSTR) instead of _bstr_t to avoid crash
            ScopedBSTR bName;
            ScopedBSTR bPath;
            pTask->get_Name(&bName);
            pTask->get_Path(&bPath);

            VARIANT_BOOL bEnabled = VARIANT_TRUE;
            pTask->get_Enabled(&bEnabled);

            std::string name = bName.ToString();
            std::string path = bPath.ToString();

            ITaskDefinition* pDef = NULL;
            if (SUCCEEDED(pTask->get_Definition(&pDef))) {
                IActionCollection* pActions = NULL;
                if (SUCCEEDED(pDef->get_Actions(&pActions))) {
                    LONG count = 0;
                    pActions->get_Count(&count);
                    for (LONG i = 0; i < count; i++) {
                        IAction* pAction = NULL;
                        if (SUCCEEDED(pActions->get_Item(i + 1, &pAction))) {
                            TASK_ACTION_TYPE type;
                            pAction->get_Type(&type);
                            if (type == TASK_ACTION_EXEC) {
                                IExecAction* pExec = NULL;
                                if (SUCCEEDED(pAction->QueryInterface(IID_IExecAction, (void**)&pExec))) {
                                    ScopedBSTR bExe;
                                    ScopedBSTR bArgs;
                                    pExec->get_Path(&bExe);
                                    pExec->get_Arguments(&bArgs);

                                    auto entry = std::make_shared<TaskEntry>();
                                    entry->name = name;
                                    entry->fullTaskPath = path;
                                    entry->path = bExe.ToString() + " " + bArgs.ToString();
                                    entry->location = "Task Scheduler";
                                    entry->isEnabled = (bEnabled == VARIANT_TRUE);
                                    out.push_back(entry);

                                    pExec->Release();
                                    pAction->Release();
                                    break;
                                }
                            }
                            pAction->Release();
                        }
                    }
                    pActions->Release();
                }
                pDef->Release();
            }
        }
    };
}