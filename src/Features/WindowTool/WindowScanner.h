#pragma once
#define NOMINMAX
#include <vector>
#include <string>
#include <windows.h>
#include <psapi.h>
#include "../../Engine/Core/Utils.h"

namespace Features::WindowTool {

    struct WindowEntry {
        HWND hwnd = nullptr;
        std::string title;
        DWORD pid = 0;
        std::string processName;
        bool isVisible = false;
        RECT rect = { 0, 0, 0, 0 };
        bool isTopMost = false;
        int opacity = 255;
    };

    class WindowScanner {
    public:
        static std::vector<WindowEntry> Scan() {
            std::vector<WindowEntry> windows;
            ::EnumWindows(EnumWindowsProc, (LPARAM)&windows);
            return windows;
        }

        static void SetTopMost(HWND hwnd, bool enable) {
            if (!::IsWindow(hwnd)) return;
            ::SetWindowPos(hwnd, enable ? HWND_TOPMOST : HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }

        static void SetOpacity(HWND hwnd, int alpha) {
            if (!::IsWindow(hwnd)) return;
            LONG_PTR exStyle = ::GetWindowLongPtr(hwnd, GWL_EXSTYLE);
            if (alpha < 255) {
                if (!(exStyle & WS_EX_LAYERED)) {
                    ::SetWindowLongPtr(hwnd, GWL_EXSTYLE, exStyle | WS_EX_LAYERED);
                }
                ::SetLayeredWindowAttributes(hwnd, 0, (BYTE)alpha, LWA_ALPHA);
            }
            else {
                ::SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            }
        }

        // [NEW] Feature: Ghost Mode (Click-Through)
        static void SetGhostMode(HWND hwnd, bool enable) {
            if (!::IsWindow(hwnd)) return;
            LONG_PTR exStyle = ::GetWindowLongPtr(hwnd, GWL_EXSTYLE);

            if (enable) {
                // Add Transparent (Click-through) and ensure Layered is on (often needed for transparency features)
                ::SetWindowLongPtr(hwnd, GWL_EXSTYLE, exStyle | WS_EX_TRANSPARENT | WS_EX_LAYERED);
            }
            else {
                // Remove Transparent bit
                ::SetWindowLongPtr(hwnd, GWL_EXSTYLE, exStyle & ~WS_EX_TRANSPARENT);
            }
            // Trigger frame redraw
            ::SetWindowPos(hwnd, nullptr, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }

        static void RemoveBorders(HWND hwnd) {
            if (!::IsWindow(hwnd)) return;
            LONG_PTR style = ::GetWindowLongPtr(hwnd, GWL_STYLE);
            style &= ~(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
            ::SetWindowLongPtr(hwnd, GWL_STYLE, style);
            ::SetWindowPos(hwnd, nullptr, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }

        static void RestoreBorders(HWND hwnd) {
            if (!::IsWindow(hwnd)) return;
            LONG_PTR style = ::GetWindowLongPtr(hwnd, GWL_STYLE);
            style |= (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
            ::SetWindowLongPtr(hwnd, GWL_STYLE, style);
            ::SetWindowPos(hwnd, nullptr, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }

        static void Flash(HWND hwnd) {
            FLASHWINFO fwi = { sizeof(FLASHWINFO), hwnd, FLASHW_ALL | FLASHW_TIMERNOFG, 3, 0 };
            ::FlashWindowEx(&fwi);
        }

        static void Close(HWND hwnd) {
            ::PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }

        static void SetWindowRect(HWND hwnd, int x, int y, int w, int h) {
            if (::IsWindow(hwnd)) {
                ::SetWindowPos(hwnd, nullptr, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }

        static void SetWindowState(HWND hwnd, int cmd) {
            if (::IsWindow(hwnd)) ::ShowWindowAsync(hwnd, cmd);
        }

        static void BringToFront(HWND hwnd) {
            if (::IsWindow(hwnd)) {
                ::ShowWindow(hwnd, SW_RESTORE);
                ::SetForegroundWindow(hwnd);
            }
        }

        static void BringToBack(HWND hwnd) {
            if (::IsWindow(hwnd)) {
                ::SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }

    private:
        static BOOL CALLBACK EnumWindowsProc(HWND hwnd, LPARAM lParam) {
            auto* list = reinterpret_cast<std::vector<WindowEntry>*>(lParam);

            WindowEntry entry;
            entry.hwnd = hwnd;
            entry.isVisible = ::IsWindowVisible(hwnd);
            ::GetWindowRect(hwnd, &entry.rect);

            int len = ::GetWindowTextLengthW(hwnd);
            if (len > 0) {
                std::vector<wchar_t> buf(len + 1);
                ::GetWindowTextW(hwnd, buf.data(), len + 1);
                entry.title = Engine::Core::StringUtils::WideToUtf8(buf.data());
            }

            ::GetWindowThreadProcessId(hwnd, &entry.pid);

            HANDLE hProc = ::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, entry.pid);
            if (hProc) {
                wchar_t buffer[MAX_PATH];
                DWORD size = MAX_PATH;
                if (::QueryFullProcessImageNameW(hProc, 0, buffer, &size)) {
                    std::string fullPath = Engine::Core::StringUtils::WideToUtf8(buffer);
                    size_t pos = fullPath.find_last_of("/\\");
                    entry.processName = (pos != std::string::npos) ? fullPath.substr(pos + 1) : fullPath;
                }
                ::CloseHandle(hProc);
            }
            if (entry.processName.empty()) entry.processName = "Unknown";

            LONG_PTR exStyle = ::GetWindowLongPtr(hwnd, GWL_EXSTYLE);
            entry.isTopMost = (exStyle & WS_EX_TOPMOST) != 0;

            entry.opacity = 255;
            if (exStyle & WS_EX_LAYERED) {
                BYTE alpha = 0;
                DWORD flags = 0;
                if (::GetLayeredWindowAttributes(hwnd, nullptr, &alpha, &flags)) {
                    if (flags & LWA_ALPHA) entry.opacity = alpha;
                }
            }

            list->push_back(entry);
            return TRUE;
        }
    };
}