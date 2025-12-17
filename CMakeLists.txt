cmake_minimum_required (VERSION 3.14)

project ("TinyDiagTool")

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_compile_definitions(UNICODE _UNICODE)
add_compile_definitions(WIN32_LEAN_AND_MEAN) # Prevents Winsock/Windows.h conflicts

# [FIX] Use MultiThreaded Static Runtime (/MT)
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")

include(FetchContent)

# 1. Fetch ImGui
FetchContent_Declare(
  imgui
  GIT_REPOSITORY https://github.com/ocornut/imgui
  GIT_TAG        docking
)
FetchContent_MakeAvailable(imgui)

# 2. Build ImGui Library (Static)
if(NOT TARGET imgui_lib)
    add_library(imgui_lib STATIC
        ${imgui_SOURCE_DIR}/imgui.cpp
        ${imgui_SOURCE_DIR}/imgui_demo.cpp
        ${imgui_SOURCE_DIR}/imgui_draw.cpp
        ${imgui_SOURCE_DIR}/imgui_tables.cpp
        ${imgui_SOURCE_DIR}/imgui_widgets.cpp
        ${imgui_SOURCE_DIR}/backends/imgui_impl_win32.cpp
        ${imgui_SOURCE_DIR}/backends/imgui_impl_dx11.cpp
        # [FIX] Removed app-specific components from here
    )
 
    target_include_directories(imgui_lib PUBLIC 
        ${imgui_SOURCE_DIR} 
        ${imgui_SOURCE_DIR}/backends
    )
endif()

# 3. Project Sources
set(SRC_FILES
    src/main.cpp
    
    # Engine
    src/Engine/Application/Application.cpp
    src/Engine/Platform/WMI/WmiWrapper.cpp

    # Hardware Tool Core
    src/Features/HardwareTool/HardwareView.cpp
    src/Features/HardwareTool/HardwareScanner.cpp
    
    # Hardware Components
    src/Features/HardwareTool/Components/CpuComponent.cpp
    src/Features/HardwareTool/Components/MemoryComponent.cpp
    src/Features/HardwareTool/Components/DiskComponent.cpp
    src/Features/HardwareTool/Components/NetworkComponent.cpp
    src/Features/HardwareTool/Components/SecurityComponent.cpp
    src/Features/HardwareTool/Components/SystemComponent.cpp
    src/Features/HardwareTool/Components/UpdateComponent.cpp
    src/Features/HardwareTool/Components/GpuComponent.cpp
    src/Features/HardwareTool/Components/BatteryComponent.cpp
    src/Features/HardwareTool/Components/MonitorComponent.cpp # [FIX] Moved here

    # Process Tool (New Refactored Files)
    src/Features/ProcessTool/ProcessTool.cpp
    src/Features/ProcessTool/Scanners/NetworkScanner.cpp
    src/Features/ProcessTool/Scanners/SecurityScanner.cpp
    src/Features/ProcessTool/Views/ProcessTableView.cpp
    src/Features/ProcessTool/Views/Debugger/ProcessDebuggerView.cpp
    src/Features/ProcessTool/Views/Debugger/HandlesTab.cpp
    src/Features/ProcessTool/Views/Debugger/ModulesTab.cpp
    src/Features/ProcessTool/Views/Debugger/MemoryTab.cpp
    src/Features/ProcessTool/Views/Debugger/NetworkTab.cpp

    # Service Tool
    src/Features/ServiceTool/ServiceView.cpp

    # Input Tool
    src/Features/InputTool/InputView.cpp

    # Window Tool
    src/Features/WindowTool/WindowTool.cpp
    
    # Autorun Tool
    src/Features/AutorunTool/AutorunView.cpp
)

add_executable (TinyDiagTool ${SRC_FILES} "src/Features/InputTool/InputManager.h" "src/Features/WindowTool/WindowScanner.h" "src/Features/WindowTool/WindowTool.cpp" "src/Features/AutorunTool/AutorunScanner.h" "src/Features/HardwareTool/Components/MonitorComponent.h" "src/Features/ProcessTool/MemoryEditor.h")

# 4. Include Directories
target_include_directories(TinyDiagTool PRIVATE
    src
    src/Engine
    src/Engine/Platform
    src/Features
)

# 5. Link Libraries
target_link_libraries(TinyDiagTool PRIVATE 
    imgui_lib 
    d3d11 
    dxgi
    d3dcompiler 
    dwmapi 
    wbemuuid 
    ole32 
    oleaut32 
    shell32 
    advapi32
    dbghelp
    ws2_32
    iphlpapi
)