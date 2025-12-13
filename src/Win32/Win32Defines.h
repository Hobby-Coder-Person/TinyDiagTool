#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif

#include <windows.h>
#include <tlhelp32.h>
#include <psapi.h>
#include <memory>

// Custom deleter for std::unique_ptr
struct HandleDeleter {
    void operator()(HANDLE h) const {
        if (h && h != INVALID_HANDLE_VALUE) {
            ::CloseHandle(h);
        }
    }
};

namespace Win32 {
    // Standard C++ smart pointer for Handles
    using ScopedHandle = std::unique_ptr<void, HandleDeleter>;

    // Helper to safely wrap handles (normalizing INVALID_HANDLE_VALUE to nullptr if desired, 
    // though the deleter handles both. Ideally, we just pass the raw handle).
    inline ScopedHandle MakeScopedHandle(HANDLE h) {
        // If creation failed returning INVALID_HANDLE_VALUE, the unique_ptr will hold it.
        // The deleter checks for INVALID_HANDLE_VALUE, so this is safe.
        return ScopedHandle(h);
    }
}