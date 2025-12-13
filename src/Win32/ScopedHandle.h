#pragma once
// CRITICAL: Includes must be OUTSIDE the namespace
#include "Win32Defines.h" 

namespace Win32 {

    class ScopedHandle {
        HANDLE m_handle;
    public:
        // Initialize with INVALID_HANDLE_VALUE by default for safety
        ScopedHandle(HANDLE h) : m_handle(h) {}

        ~ScopedHandle() {
            Close();
        }

        // Disable copy
        ScopedHandle(const ScopedHandle&) = delete;
        ScopedHandle& operator=(const ScopedHandle&) = delete;

        // Enable move
        ScopedHandle(ScopedHandle&& other) noexcept : m_handle(other.m_handle) {
            other.m_handle = INVALID_HANDLE_VALUE;
        }

        ScopedHandle& operator=(ScopedHandle&& other) noexcept {
            if (this != &other) {
                Close();
                m_handle = other.m_handle;
                other.m_handle = INVALID_HANDLE_VALUE;
            }
            return *this;
        }

        bool IsValid() const {
            return (m_handle != nullptr && m_handle != INVALID_HANDLE_VALUE);
        }

        void Close() {
            if (IsValid()) {
                ::CloseHandle(m_handle);
                m_handle = INVALID_HANDLE_VALUE;
            }
        }

        // Implicit conversion to HANDLE for Win32 API calls
        operator HANDLE() const { return m_handle; }
    };
}