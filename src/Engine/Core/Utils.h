#pragma once
#include <string>
#include <vector>
#include <mutex>
#include <deque>
#include "../../Win32/Win32Defines.h"

namespace Engine::Core {

    class StringUtils {
    public:
        static std::string WideToUtf8(const std::wstring& wstr) {
            if (wstr.empty()) return "";
            int size_needed = ::WideCharToMultiByte(CP_UTF8, 0, &wstr[0], (int)wstr.size(), NULL, 0, NULL, NULL);
            std::string strTo(size_needed, 0);
            ::WideCharToMultiByte(CP_UTF8, 0, &wstr[0], (int)wstr.size(), &strTo[0], size_needed, NULL, NULL);
            return strTo;
        }

        static std::wstring Utf8ToWide(const std::string& str) {
            if (str.empty()) return std::wstring();
            int size_needed = ::MultiByteToWideChar(CP_UTF8, 0, &str[0], (int)str.size(), NULL, 0);
            std::wstring wstrTo(size_needed, 0);
            ::MultiByteToWideChar(CP_UTF8, 0, &str[0], (int)str.size(), &wstrTo[0], size_needed);
            return wstrTo;
        }
    };

    struct LogEntry {
        std::string type;
        std::string message;
    };

    class Logger {
    private:
        std::deque<LogEntry> m_logs;
        std::mutex m_mutex;
        const size_t MAX_LOGS = 1000;

        Logger() = default;

    public:
        static Logger& Get() {
            static Logger instance;
            return instance;
        }

        void Log(const std::string& type, const std::string& msg) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_logs.push_back({ type, msg });
            if (m_logs.size() > MAX_LOGS) m_logs.pop_front();
        }

        template<typename... Args>
        static void Error(const char* fmt, Args... args) {
            char buf[1024];
            snprintf(buf, sizeof(buf), fmt, args...);
            Get().Log("ERROR", buf);
        }

        template<typename... Args>
        static void Info(const char* fmt, Args... args) {
            char buf[1024];
            snprintf(buf, sizeof(buf), fmt, args...);
            Get().Log("INFO", buf);
        }

        static void Info(const std::string& msg) { Get().Log("INFO", msg); }

        std::deque<LogEntry> GetLogsCopy() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_logs;
        }
    };
}