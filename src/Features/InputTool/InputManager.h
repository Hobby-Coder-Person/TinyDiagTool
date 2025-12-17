#pragma once
#include <windows.h>
#include <vector>
#include <string>
#include <mutex>
#include <set>
#include <thread>
#include <atomic>
#include <chrono>
#include <algorithm>
#include <unordered_map>
#include <deque>

// [UPDATED] Timer Resolution API
#include <timeapi.h>
#pragma comment(lib, "winmm.lib")

namespace Features::InputTool {

    enum class EventType { KeyDown, KeyUp, MouseMove, MouseDown, MouseUp };

    struct InputEvent {
        EventType type;
        DWORD vkCode;       // For Keys
        int x, y;           // Absolute Screen Coordinates OR Raw Delta
        int localX, localY; // Relative Client Coordinates
        HWND targetHwnd;    // The window this event occurred on
        DWORD flags;        // Mouse buttons etc.
        long long timeOffset;
    };

    struct WindowState {
        HWND hwnd;
        RECT rect;
    };

    enum class InputCommand { None, ToggleRecord, TogglePlay, ToggleReverse };

    class InputManager {
    public:
        static InputManager& Get() {
            static InputManager instance;
            return instance;
        }

        void Shutdown() {
            StopPlayback();
            StopRecording();
            EnableMonitoring(false);
            // UninstallHooks is called by EnableMonitoring(false), but safe to call here
        }

        void SetWindowHandle(HWND hwnd) {
            m_hwnd = hwnd;
        }

        void EnableMonitoring(bool enable) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_monitoring = enable;

            if (enable) {
                // Hooks must run on their own thread to avoid UI blocking
                InstallHooks();
                if (m_useRawInput && m_hwnd) RegisterRawInput();
            }
            else {
                UninstallHooks();
                UnregisterRawInput();
            }
        }

        bool IsMonitoring() const { return m_monitoring; }

        // --- Settings ---
        void SetRawInputMode(bool enable) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_useRawInput = enable;
            // Raw Input is tied to the window, so it stays on the main thread (UI thread)
            if (m_monitoring) {
                if (enable && m_hwnd) RegisterRawInput();
                else UnregisterRawInput();
            }
        }
        bool IsRawInputMode() const { return m_useRawInput; }

        void SetWindowRelative(bool enable) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_windowRelative = enable;
        }
        bool IsWindowRelative() const { return m_windowRelative; }

        void SetRestoreWindow(bool enable) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_restoreWindow = enable;
        }
        bool IsRestoreWindow() const { return m_restoreWindow; }

        void SetMaxEvents(size_t limit) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_maxEvents = limit;
        }

        // --- Reverse Key Mapping ---
        void AddReverseMapping(DWORD from, DWORD to) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_reverseKeyMap[from] = to;
        }

        void RemoveReverseMapping(DWORD from) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_reverseKeyMap.erase(from);
        }

        void ClearReverseMappings() {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_reverseKeyMap.clear();
        }

        std::unordered_map<DWORD, DWORD> GetReverseMappings() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_reverseKeyMap;
        }

        // --- Raw Input Processor (Main Thread) ---
        void ProcessRawInput(LPARAM lParam) {
            if (!m_useRawInput || !m_isRecording) return;

            UINT dwSize = 0;
            ::GetRawInputData((HRAWINPUT)lParam, RID_INPUT, NULL, &dwSize, sizeof(RAWINPUTHEADER));
            if (dwSize == 0) return;

            if (m_rawBuffer.size() < dwSize) m_rawBuffer.resize(dwSize);

            if (::GetRawInputData((HRAWINPUT)lParam, RID_INPUT, m_rawBuffer.data(), &dwSize, sizeof(RAWINPUTHEADER)) != dwSize)
                return;

            RAWINPUT* raw = (RAWINPUT*)m_rawBuffer.data();

            if (raw->header.dwType == RIM_TYPEMOUSE) {
                if (raw->data.mouse.usFlags & MOUSE_MOVE_ABSOLUTE) return;

                long dx = raw->data.mouse.lLastX;
                long dy = raw->data.mouse.lLastY;

                if (dx != 0 || dy != 0) {
                    std::lock_guard<std::mutex> lock(m_mutex);
                    RecordEvent(EventType::MouseMove, 0, (int)dx, (int)dy, 0, 0, 0, NULL);
                }
            }
        }

        // --- Hotkeys ---
        void SetRecordHotkey(const std::vector<DWORD>& keys) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_recordHotkey = keys;
        }
        std::vector<DWORD> GetRecordHotkey() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_recordHotkey;
        }

        void SetPlaybackHotkey(const std::vector<DWORD>& keys) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_playbackHotkey = keys;
        }
        std::vector<DWORD> GetPlaybackHotkey() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_playbackHotkey;
        }

        void SetReverseHotkey(const std::vector<DWORD>& keys) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_reverseHotkey = keys;
        }
        std::vector<DWORD> GetReverseHotkey() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_reverseHotkey;
        }

        POINT GetMousePos() {
            POINT p;
            ::GetCursorPos(&p);
            return p;
        }

        std::set<DWORD> GetPressedKeys() {
            std::lock_guard<std::mutex> lock(m_mutex);
            return m_pressedKeys;
        }

        // --- Recording Logic ---
        void StartRecording() {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_recordedEvents.clear();
            m_windowSnapshots.clear();

            m_startTime = std::chrono::high_resolution_clock::now();
            m_isRecording = true;
            ::GetCursorPos(&m_lastMousePos);

            if (m_restoreWindow) {
                ::EnumWindows([](HWND hwnd, LPARAM lParam) -> BOOL {
                    if (::IsWindowVisible(hwnd)) {
                        auto* snaps = (std::vector<WindowState>*)lParam;
                        RECT r;
                        ::GetWindowRect(hwnd, &r);
                        snaps->push_back({ hwnd, r });
                    }
                    return TRUE;
                    }, (LPARAM)&m_windowSnapshots);
            }

            // Hooks are already installed if monitoring is enabled
            if (m_useRawInput && m_hwnd) RegisterRawInput();
        }

        void StopRecording() {
            m_isRecording = false;
        }

        void ToggleRecording() {
            if (m_isRecording) StopRecording();
            else StartRecording();
        }

        bool IsRecording() const { return m_isRecording; }
        size_t GetEventCount() const { return m_recordedEvents.size(); }

        void TogglePlayback() {
            if (m_isPlaying) StopPlayback();
            else Playback(false);
        }

        void ToggleReverse() {
            if (m_isPlaying) StopPlayback();
            else Playback(true);
        }

        // --- Playback Logic ---
        void Playback(bool reverse) {
            if (m_isRecording || m_isPlaying) return;

            std::thread([this, reverse]() {
                m_isPlaying = true;

                // [UPDATED] Increase timer resolution for precise sleep
                timeBeginPeriod(1);

                long offX = 0, offY = 0;
                if (m_restoreWindow && !m_windowSnapshots.empty()) {
                    RestoreEnvironment();
                }

                std::vector<InputEvent> events;
                {
                    std::lock_guard<std::mutex> lock(m_mutex);
                    events.assign(m_recordedEvents.begin(), m_recordedEvents.end());
                }

                if (events.empty()) {
                    timeEndPeriod(1);
                    m_isPlaying = false;
                    return;
                }

                // --- FORWARD ---
                if (!reverse) {
                    auto start = std::chrono::high_resolution_clock::now();
                    for (const auto& evt : events) {
                        if (!m_isPlaying) break;

                        auto current = std::chrono::high_resolution_clock::now();
                        long long elapsed = std::chrono::duration_cast<std::chrono::microseconds>(current - start).count();
                        long long wait = evt.timeOffset - elapsed;

                        if (wait > 0) std::this_thread::sleep_for(std::chrono::microseconds(wait));

                        ExecuteEvent(evt, offX, offY);
                    }
                }
                // --- REVERSE ---
                else {
                    auto start = std::chrono::high_resolution_clock::now();
                    long long totalDuration = events.back().timeOffset;

                    for (int i = (int)events.size() - 1; i >= 0; i--) {
                        if (!m_isPlaying) break;

                        const auto& evt = events[i];

                        // Inversion Logic
                        InputEvent inv = evt;
                        bool isRelative = m_useRawInput;

                        if (evt.type == EventType::MouseMove) {
                            if (isRelative) {
                                inv.x = -evt.x;
                                inv.y = -evt.y;
                            }
                        }
                        else if (evt.type == EventType::MouseDown) {
                            inv.type = EventType::MouseUp;
                            inv.flags = InvertMouseFlags(evt.flags);
                        }
                        else if (evt.type == EventType::MouseUp) {
                            inv.type = EventType::MouseDown;
                            inv.flags = InvertMouseFlags(evt.flags);
                        }
                        else if (evt.type == EventType::KeyDown) {
                            inv.type = EventType::KeyUp;
                            std::lock_guard<std::mutex> lock(m_mutex);
                            if (m_reverseKeyMap.count(evt.vkCode)) inv.vkCode = m_reverseKeyMap.at(evt.vkCode);
                        }
                        else if (evt.type == EventType::KeyUp) {
                            inv.type = EventType::KeyDown;
                            std::lock_guard<std::mutex> lock(m_mutex);
                            if (m_reverseKeyMap.count(evt.vkCode)) inv.vkCode = m_reverseKeyMap.at(evt.vkCode);
                        }

                        // Drift-Corrected Timing
                        long long targetTime = totalDuration - evt.timeOffset;
                        auto current = std::chrono::high_resolution_clock::now();
                        long long elapsed = std::chrono::duration_cast<std::chrono::microseconds>(current - start).count();
                        long long wait = targetTime - elapsed;

                        if (wait > 0) std::this_thread::sleep_for(std::chrono::microseconds(wait));

                        ExecuteEvent(inv, offX, offY);
                    }
                }

                // [UPDATED] Restore timer resolution
                timeEndPeriod(1);
                m_isPlaying = false;
                }).detach();
        }

        bool IsPlaying() const { return m_isPlaying; }
        void StopPlayback() { m_isPlaying = false; }

        // --- Hook Callbacks (Run on Hook Thread) ---
        void OnKey(DWORD vk, bool down, bool injected) {
            InputCommand cmd = InputCommand::None;
            {
                std::lock_guard<std::mutex> lock(m_mutex);
                if (injected) return;

                if (down) m_pressedKeys.insert(vk);
                else m_pressedKeys.erase(vk);

                if (down) {
                    if (IsHotkeyActive(m_recordHotkey) && !m_recordTriggered) {
                        m_recordTriggered = true;
                        cmd = InputCommand::ToggleRecord;
                    }
                    else if (IsHotkeyActive(m_playbackHotkey) && !m_playbackTriggered) {
                        m_playbackTriggered = true;
                        cmd = InputCommand::TogglePlay;
                    }
                    else if (IsHotkeyActive(m_reverseHotkey) && !m_reverseTriggered) {
                        m_reverseTriggered = true;
                        cmd = InputCommand::ToggleReverse;
                    }
                }

                if (!down) {
                    if (!IsHotkeyActive(m_recordHotkey)) m_recordTriggered = false;
                    if (!IsHotkeyActive(m_playbackHotkey)) m_playbackTriggered = false;
                    if (!IsHotkeyActive(m_reverseHotkey)) m_reverseTriggered = false;
                }

                if (m_isRecording) {
                    RecordEvent(down ? EventType::KeyDown : EventType::KeyUp, vk, 0, 0, 0, 0, 0, NULL);
                }
            }

            if (cmd == InputCommand::ToggleRecord) ToggleRecording();
            else if (cmd == InputCommand::TogglePlay) TogglePlayback();
            else if (cmd == InputCommand::ToggleReverse) ToggleReverse();
        }

        void OnMouse(int x, int y, UINT msg, bool injected) {
            std::lock_guard<std::mutex> lock(m_mutex);
            m_lastMousePos = { x, y };

            if (injected) return;
            if (msg == WM_MOUSEMOVE && m_useRawInput) return;

            EventType type = EventType::MouseMove;
            DWORD flags = 0;
            if (msg == WM_LBUTTONDOWN) { type = EventType::MouseDown; flags = MOUSEEVENTF_LEFTDOWN; }
            else if (msg == WM_LBUTTONUP) { type = EventType::MouseUp; flags = MOUSEEVENTF_LEFTUP; }
            else if (msg == WM_RBUTTONDOWN) { type = EventType::MouseDown; flags = MOUSEEVENTF_RIGHTDOWN; }
            else if (msg == WM_RBUTTONUP) { type = EventType::MouseUp; flags = MOUSEEVENTF_RIGHTUP; }
            else if (msg == WM_MBUTTONDOWN) { type = EventType::MouseDown; flags = MOUSEEVENTF_MIDDLEDOWN; }
            else if (msg == WM_MBUTTONUP) { type = EventType::MouseUp; flags = MOUSEEVENTF_MIDDLEUP; }
            else if (msg == WM_MOUSEMOVE) { /* Handled */ }
            else return;

            if (m_isRecording) {
                HWND target = ::WindowFromPoint({ x, y });
                int localX = 0, localY = 0;

                if (target) {
                    POINT clientPt = { x, y };
                    ::ScreenToClient(target, &clientPt);
                    localX = clientPt.x;
                    localY = clientPt.y;
                }
                RecordEvent(type, 0, x, y, flags, localX, localY, target);
            }
        }

    private:
        InputManager() {
            m_recordHotkey = { VK_F8 };
            m_playbackHotkey = { VK_F9 };
            m_reverseHotkey = { VK_F10 };
        }
        ~InputManager() {
            Shutdown();
        }

        DWORD InvertMouseFlags(DWORD flags) {
            DWORD newFlags = 0;
            if (flags & MOUSEEVENTF_LEFTDOWN) newFlags |= MOUSEEVENTF_LEFTUP;
            if (flags & MOUSEEVENTF_LEFTUP)   newFlags |= MOUSEEVENTF_LEFTDOWN;
            if (flags & MOUSEEVENTF_RIGHTDOWN) newFlags |= MOUSEEVENTF_RIGHTUP;
            if (flags & MOUSEEVENTF_RIGHTUP)   newFlags |= MOUSEEVENTF_RIGHTDOWN;
            if (flags & MOUSEEVENTF_MIDDLEDOWN) newFlags |= MOUSEEVENTF_MIDDLEUP;
            if (flags & MOUSEEVENTF_MIDDLEUP)   newFlags |= MOUSEEVENTF_MIDDLEDOWN;
            return newFlags;
        }

        void RegisterRawInput() {
            if (!m_hwnd) return;
            RAWINPUTDEVICE Rid[1];
            Rid[0].usUsagePage = 0x01;
            Rid[0].usUsage = 0x02;
            Rid[0].dwFlags = RIDEV_INPUTSINK;
            Rid[0].hwndTarget = m_hwnd;
            ::RegisterRawInputDevices(Rid, 1, sizeof(Rid[0]));
        }

        void UnregisterRawInput() {
            if (!m_hwnd) return;
            RAWINPUTDEVICE Rid[1];
            Rid[0].usUsagePage = 0x01;
            Rid[0].usUsage = 0x02;
            Rid[0].dwFlags = RIDEV_REMOVE;
            Rid[0].hwndTarget = NULL;
            ::RegisterRawInputDevices(Rid, 1, sizeof(Rid[0]));
        }

        void RestoreEnvironment() {
            for (auto it = m_windowSnapshots.rbegin(); it != m_windowSnapshots.rend(); ++it) {
                const auto& win = *it;
                if (::IsWindow(win.hwnd)) {
                    ::SetWindowPos(win.hwnd, HWND_TOP,
                        win.rect.left, win.rect.top,
                        win.rect.right - win.rect.left,
                        win.rect.bottom - win.rect.top,
                        SWP_NOACTIVATE);
                }
            }
        }

        bool IsHotkeyActive(const std::vector<DWORD>& hotkey) {
            if (hotkey.empty()) return false;
            for (DWORD k : hotkey) {
                if (m_pressedKeys.find(k) == m_pressedKeys.end()) return false;
            }
            return true;
        }

        void RecordEvent(EventType type, DWORD vk, int x, int y, DWORD flags, int lx, int ly, HWND tgt) {
            InputEvent evt;
            evt.type = type;
            evt.vkCode = vk;
            evt.x = x;
            evt.y = y;
            evt.localX = lx;
            evt.localY = ly;
            evt.targetHwnd = tgt;
            evt.flags = flags;

            auto now = std::chrono::high_resolution_clock::now();
            evt.timeOffset = std::chrono::duration_cast<std::chrono::microseconds>(now - m_startTime).count();

            if (m_recordedEvents.size() >= m_maxEvents) {
                m_recordedEvents.pop_front();
            }
            m_recordedEvents.push_back(evt);
        }

        void ExecuteEvent(const InputEvent& evt, long offX, long offY) {
            INPUT input = { 0 };
            if (evt.type == EventType::KeyDown || evt.type == EventType::KeyUp) {
                input.type = INPUT_KEYBOARD;
                input.ki.wVk = (WORD)evt.vkCode;
                if (evt.type == EventType::KeyUp) input.ki.dwFlags = KEYEVENTF_KEYUP;
                ::SendInput(1, &input, sizeof(INPUT));
            }
            else {
                input.type = INPUT_MOUSE;
                input.mi.dwFlags = evt.flags;

                if (m_useRawInput && evt.type == EventType::MouseMove) {
                    input.mi.dx = evt.x;
                    input.mi.dy = evt.y;
                    input.mi.dwFlags |= MOUSEEVENTF_MOVE;
                }
                else {
                    int targetX = evt.x;
                    int targetY = evt.y;

                    if (m_windowRelative && !m_useRawInput && evt.targetHwnd && ::IsWindow(evt.targetHwnd)) {
                        POINT pt = { evt.localX, evt.localY };
                        ::ClientToScreen(evt.targetHwnd, &pt);
                        targetX = pt.x;
                        targetY = pt.y;
                    }

                    int screenW = ::GetSystemMetrics(SM_CXSCREEN);
                    int screenH = ::GetSystemMetrics(SM_CYSCREEN);
                    input.mi.dx = (targetX * 65535) / screenW;
                    input.mi.dy = (targetY * 65535) / screenH;
                    input.mi.dwFlags |= (MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE);
                }
                ::SendInput(1, &input, sizeof(INPUT));
            }
        }

        // --- THREADED HOOK MANAGEMENT ---
        std::thread m_hookThread;
        DWORD m_hookThreadId = 0;

        void InstallHooks() {
            if (m_hookThread.joinable()) return;
            m_hookThread = std::thread(&InputManager::HookThreadEntry, this);
        }

        void UninstallHooks() {
            if (m_hookThread.joinable()) {
                if (m_hookThreadId != 0) {
                    ::PostThreadMessage(m_hookThreadId, WM_QUIT, 0, 0);
                }
                m_hookThread.join();
                m_hookThreadId = 0;
            }
        }

        void HookThreadEntry() {
            m_hookThreadId = ::GetCurrentThreadId();
            MSG msg;
            ::PeekMessage(&msg, NULL, WM_USER, WM_USER, PM_NOREMOVE);

            m_hKeyHook = SetWindowsHookEx(WH_KEYBOARD_LL, LowLevelKeyboardProc, GetModuleHandle(NULL), 0);
            m_hMouseHook = SetWindowsHookEx(WH_MOUSE_LL, LowLevelMouseProc, GetModuleHandle(NULL), 0);

            while (GetMessage(&msg, NULL, 0, 0)) {
                if (msg.message == WM_QUIT) break;
                TranslateMessage(&msg);
                DispatchMessage(&msg);
            }

            if (m_hKeyHook) { UnhookWindowsHookEx(m_hKeyHook); m_hKeyHook = NULL; }
            if (m_hMouseHook) { UnhookWindowsHookEx(m_hMouseHook); m_hMouseHook = NULL; }
        }

        std::mutex m_mutex;
        std::set<DWORD> m_pressedKeys;

        std::vector<DWORD> m_recordHotkey;
        std::vector<DWORD> m_playbackHotkey;
        std::vector<DWORD> m_reverseHotkey;
        std::unordered_map<DWORD, DWORD> m_reverseKeyMap;

        bool m_recordTriggered = false;
        bool m_playbackTriggered = false;
        bool m_reverseTriggered = false;

        bool m_useRawInput = false;
        bool m_windowRelative = false;
        bool m_restoreWindow = false;

        std::vector<WindowState> m_windowSnapshots;
        POINT m_lastMousePos = { 0, 0 };
        std::vector<BYTE> m_rawBuffer;

        std::deque<InputEvent> m_recordedEvents;
        size_t m_maxEvents = 100000;

        std::chrono::time_point<std::chrono::high_resolution_clock> m_startTime;
        std::atomic<bool> m_isRecording = false;
        std::atomic<bool> m_isPlaying = false;
        std::atomic<bool> m_monitoring = false;

        HHOOK m_hKeyHook = NULL;
        HHOOK m_hMouseHook = NULL;
        HWND m_hwnd = NULL;

        static LRESULT CALLBACK LowLevelKeyboardProc(int nCode, WPARAM wParam, LPARAM lParam) {
            if (nCode == HC_ACTION) {
                KBDLLHOOKSTRUCT* p = (KBDLLHOOKSTRUCT*)lParam;
                bool down = (wParam == WM_KEYDOWN || wParam == WM_SYSKEYDOWN);
                bool injected = (p->flags & LLKHF_INJECTED) != 0;
                Get().OnKey(p->vkCode, down, injected);
            }
            return CallNextHookEx(NULL, nCode, wParam, lParam);
        }

        static LRESULT CALLBACK LowLevelMouseProc(int nCode, WPARAM wParam, LPARAM lParam) {
            if (nCode == HC_ACTION) {
                MSLLHOOKSTRUCT* p = (MSLLHOOKSTRUCT*)lParam;
                bool injected = (p->flags & LLMHF_INJECTED) != 0;
                Get().OnMouse(p->pt.x, p->pt.y, (UINT)wParam, injected);
            }
            return CallNextHookEx(NULL, nCode, wParam, lParam);
        }
    };
}