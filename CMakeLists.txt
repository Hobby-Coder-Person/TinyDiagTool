cmake_minimum_required (VERSION 3.14)

project ("TinyDiagTool")

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_compile_definitions(UNICODE _UNICODE)

include(FetchContent)

# 1. Fetch ImGui (Docking Branch)
FetchContent_Declare(
  imgui
  GIT_REPOSITORY https://github.com/ocornut/imgui
  GIT_TAG        docking
)
FetchContent_MakeAvailable(imgui)

# 2. Build ImGui Library
if(NOT TARGET imgui_lib)
    add_library(imgui_lib STATIC
        ${imgui_SOURCE_DIR}/imgui.cpp
        ${imgui_SOURCE_DIR}/imgui_demo.cpp
        ${imgui_SOURCE_DIR}/imgui_draw.cpp
        ${imgui_SOURCE_DIR}/imgui_tables.cpp
        ${imgui_SOURCE_DIR}/imgui_widgets.cpp
        ${imgui_SOURCE_DIR}/backends/imgui_impl_win32.cpp
        ${imgui_SOURCE_DIR}/backends/imgui_impl_dx11.cpp
     "src/Win32/NtApiDefs.h" "src/Features/ServiceTool/ServiceController.h"  "src/Features/HardwareTool/HardwareScanner.h" "src/Features/HardwareTool/HardwareView.cpp" "src/Engine/Core/WmiWrapper.cpp" "src/Features/HardwareTool/HardwareView.h" "src/Engine/Core/WmiWrapper.h")
    target_include_directories(imgui_lib PUBLIC 
        ${imgui_SOURCE_DIR} 
        ${imgui_SOURCE_DIR}/backends
    )
endif()

# 3. Explicit Source List (Safer than GLOB)
set(SRC_FILES
    src/main.cpp
    src/Engine/Application.cpp
    src/Engine/Application.h
    src/Engine/Core/Utils.h
    src/Engine/Framework/IDiagnosticTool.h
    src/Engine/Framework/ToolRegistry.h
    src/Features/ProcessTool/ProcessDebugger.h
    src/Features/ProcessTool/ProcessModel.h
    src/Features/ProcessTool/ProcessScanner.h
    src/Features/ProcessTool/ProcessView.cpp
    src/Features/ServiceTool/ServiceScanner.h
    src/Features/ServiceTool/ServiceView.cpp
    src/Win32/Security.h
    src/Win32/Win32Defines.h
    src/Engine/Core/WmiWrapper.cpp
    src/Features/HardwareTool/HardwareView.cpp
)

add_executable (TinyDiagTool ${SRC_FILES} "src/Win32/NtApiDefs.h" "src/Features/ServiceTool/ServiceController.h"  "src/Features/HardwareTool/HardwareScanner.h" "src/Features/HardwareTool/HardwareView.cpp" "src/Engine/Core/WmiWrapper.cpp" "src/Features/HardwareTool/HardwareView.h" "src/Engine/Core/WmiWrapper.h")

# 4. Link
target_link_libraries(TinyDiagTool PRIVATE imgui_lib d3d11 d3dcompiler dwmapi)