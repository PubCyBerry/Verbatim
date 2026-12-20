cmake_minimum_required(VERSION 3.22)
project(verbatim_jni LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

set(TRANSCRIBE_CPP_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../../../third_party/transcribe.cpp"
    CACHE PATH "transcribe.cpp source tree")
if(NOT EXISTS "${TRANSCRIBE_CPP_DIR}/CMakeLists.txt")
    message(FATAL_ERROR
        "transcribe.cpp not found at ${TRANSCRIBE_CPP_DIR}. Run scripts/setup.ps1 first.")
endif()

set(TRANSCRIBE_BUILD_TESTS    OFF CACHE BOOL "" FORCE)
set(TRANSCRIBE_BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(TRANSCRIBE_BUILD_TOOLS    OFF CACHE BOOL "" FORCE)

# ---------------------------------------------------------------------------
# GPU backend (ggml Vulkan)
# ---------------------------------------------------------------------------
#
# The NDK has the Vulkan C headers and glslc, but not vulkan.hpp or the SPIR-V
# headers that ggml's Vulkan backend includes; those come from the Khronos
# checkouts scripts/setup.ps1 puts in third_party. Compiling the shaders needs
# a small generator program that runs on the build machine, so the build also
# needs a host C++ compiler (MSVC on Windows, gcc or clang elsewhere).
# -DVERBATIM_VULKAN=OFF builds a CPU-only library without either.
option(VERBATIM_VULKAN "Build ggml's Vulkan backend" ON)

set(VERBATIM_THIRD_PARTY "${CMAKE_CURRENT_SOURCE_DIR}/../../../../third_party")

if(VERBATIM_VULKAN)
    # Qualcomm's driver miscompiles 8-bit vector pack/unpack, which every
    # quantized weight goes through. The shaders are compiled here, so the
    # workaround is on for every device (patches/transcribe.cpp/0002).
    set(GGML_VULKAN_AVOID_8BIT_VECTORS ON CACHE BOOL "" FORCE)

    set(_vulkan_headers "${VERBATIM_THIRD_PARTY}/Vulkan-Headers/include")
    set(VERBATIM_SPIRV_HEADERS_INCLUDE "${VERBATIM_THIRD_PARTY}/SPIRV-Headers/include")
    if(NOT EXISTS "${_vulkan_headers}/vulkan/vulkan.hpp" OR
       NOT EXISTS "${VERBATIM_SPIRV_HEADERS_INCLUDE}/spirv/unified1/spirv.hpp")
        message(FATAL_ERROR
            "Vulkan-Headers or SPIRV-Headers not found in ${VERBATIM_THIRD_PARTY}. "
            "Run scripts/setup.ps1, or configure with -DVERBATIM_VULKAN=OFF.")
    endif()

    if(CMAKE_HOST_WIN32)
        set(_host_exe ".exe")
        set(_host_cc_names cl clang-cl clang gcc)
        set(_host_cxx_names cl clang-cl clang++ g++)
    else()
        set(_host_exe "")
        set(_host_cc_names cc gcc clang)
        set(_host_cxx_names c++ g++ clang++)
    endif()
    find_program(VERBATIM_HOST_CC NAMES ${_host_cc_names} NO_CMAKE_FIND_ROOT_PATH)
    find_program(VERBATIM_HOST_CXX NAMES ${_host_cxx_names} NO_CMAKE_FIND_ROOT_PATH)
    if(NOT VERBATIM_HOST_CC OR NOT VERBATIM_HOST_CXX)
        message(FATAL_ERROR
            "No host C++ compiler on PATH for the Vulkan shader generator. On Windows "
            "build with scripts/build.ps1 (it loads the Visual Studio environment), "
            "or configure with -DVERBATIM_VULKAN=OFF.")
    endif()
    file(TO_CMAKE_PATH "${CMAKE_MAKE_PROGRAM}" VERBATIM_HOST_MAKE_PROGRAM)
    configure_file("${CMAKE_CURRENT_SOURCE_DIR}/cmake/host-toolchain.cmake.in"
                   "${CMAKE_BINARY_DIR}/verbatim-host-toolchain.cmake" @ONLY)

    set(Vulkan_INCLUDE_DIR "${_vulkan_headers}" CACHE PATH "" FORCE)
    set(Vulkan_GLSLC_EXECUTABLE "${ANDROID_NDK}/shader-tools/${ANDROID_HOST_TAG}/glslc${_host_exe}"
        CACHE FILEPATH "" FORCE)
    set(SPIRV-Headers_DIR "${CMAKE_CURRENT_SOURCE_DIR}/cmake" CACHE PATH "" FORCE)
    set(GGML_VULKAN_SHADERS_GEN_TOOLCHAIN "${CMAKE_BINARY_DIR}/verbatim-host-toolchain.cmake"
        CACHE FILEPATH "" FORCE)
    set(TRANSCRIBE_VULKAN ON CACHE BOOL "" FORCE)
else()
    set(TRANSCRIBE_VULKAN OFF CACHE BOOL "" FORCE)
endif()

# ---------------------------------------------------------------------------
# GPU backend (ggml OpenCL, for Adreno)
# ---------------------------------------------------------------------------
#
# ggml's OpenCL backend only accepts Adreno and Intel GPUs. It needs the Khronos
# OpenCL headers (third_party, scripts/setup.ps1) and Python to embed its kernel
# sources. -DVERBATIM_OPENCL=OFF leaves it out.
option(VERBATIM_OPENCL "Build ggml's OpenCL backend" ON)

if(VERBATIM_OPENCL)
    set(VERBATIM_OPENCL_HEADERS "${VERBATIM_THIRD_PARTY}/OpenCL-Headers")
    if(NOT EXISTS "${VERBATIM_OPENCL_HEADERS}/CL/cl.h")
        message(FATAL_ERROR
            "OpenCL-Headers not found in ${VERBATIM_THIRD_PARTY}. "
            "Run scripts/setup.ps1, or configure with -DVERBATIM_OPENCL=OFF.")
    endif()
    list(PREPEND CMAKE_MODULE_PATH "${CMAKE_CURRENT_SOURCE_DIR}/cmake")

    add_library(verbatim_opencl_loader STATIC opencl_loader.c)
    target_include_directories(verbatim_opencl_loader PRIVATE "${VERBATIM_OPENCL_HEADERS}")
    target_compile_definitions(verbatim_opencl_loader PRIVATE CL_TARGET_OPENCL_VERSION=300)
    target_link_libraries(verbatim_opencl_loader PRIVATE dl log)

    set(GGML_OPENCL ON CACHE BOOL "" FORCE)
    # The precompiled Adreno kernel library is only published for Windows.
    set(GGML_OPENCL_USE_ADRENO_BIN_KERNELS OFF CACHE BOOL "" FORCE)
else()
    set(GGML_OPENCL OFF CACHE BOOL "" FORCE)
endif()

if(ANDROID_ABI STREQUAL "arm64-v8a")
    # Snapdragon 8 Elite (Galaxy S25) supports dotprod and fp16. i8mm is left
    # out on purpose: ggml drops its tinyBLAS GEMM kernels when
    # __ARM_FEATURE_MATMUL_INT8 is defined, which makes Q8_0 inference slower
    # (transcribe.cpp ships its Apple Silicon builds the same way).
    set(GGML_CPU_ARM_ARCH "armv8.2-a+dotprod+fp16" CACHE STRING "" FORCE)
elseif(ANDROID_ABI STREQUAL "x86_64")
    # Emulator-only ABI. ggml turns every x86 SIMD tier off when it is
    # cross-compiled, so turn on the ones the Android Emulator exposes on a
    # host with AVX2. Set VERBATIM_X86_BASELINE=ON for an SSE2-only build.
    option(VERBATIM_X86_BASELINE "Build the x86_64 ABI without AVX2" OFF)
    if(NOT VERBATIM_X86_BASELINE)
        foreach(simd GGML_SSE42 GGML_AVX GGML_AVX2 GGML_BMI2 GGML_FMA GGML_F16C)
            set(${simd} ON CACHE BOOL "" FORCE)
        endforeach()
    endif()
endif()

add_subdirectory("${TRANSCRIBE_CPP_DIR}" transcribe.cpp EXCLUDE_FROM_ALL)

# transcribe.cpp publishes its headers as ${CMAKE_SOURCE_DIR}/include, which
# points at this directory when it is built as a subproject. Add the real one.
target_include_directories(transcribe PUBLIC "${TRANSCRIBE_CPP_DIR}/include")

# ---------------------------------------------------------------------------
# NPU (Qualcomm QNN, Hexagon HTP)
# ---------------------------------------------------------------------------
#
# The NPU runs a model's encoder from a QNN context binary (npu/). The code
# compiles against the QNN C headers and loads the QNN libraries at run time,
# so it builds for every ABI and reports "no NPU" where they are missing. The
# headers are Qualcomm's and stay out of the repository:
# scripts/fetch_qnn_headers.py puts them in .toolchain/qnn/include.
# -DVERBATIM_QNN=OFF builds without the NPU.
option(VERBATIM_QNN "Build the NPU runner (Qualcomm QNN)" ON)
set(VERBATIM_QNN_INCLUDE "${CMAKE_CURRENT_SOURCE_DIR}/../../../../.toolchain/qnn/include"
    CACHE PATH "directory that holds QNN/QnnInterface.h")

add_library(verbatim_npu STATIC npu/qnn_runner.cpp npu/whisper_npu.cpp npu/cohere_npu.cpp npu/qwen_npu.cpp)
target_compile_options(verbatim_npu PRIVATE -Wall -Wextra -fvisibility=hidden)
target_include_directories(verbatim_npu PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
if(VERBATIM_QNN)
    if(NOT EXISTS "${VERBATIM_QNN_INCLUDE}/QNN/QnnInterface.h")
        message(FATAL_ERROR
            "QNN headers not found in ${VERBATIM_QNN_INCLUDE}. "
            "Run scripts/setup.ps1, or configure with -DVERBATIM_QNN=OFF.")
    endif()
    target_include_directories(verbatim_npu PRIVATE "${VERBATIM_QNN_INCLUDE}/QNN")
    target_compile_definitions(verbatim_npu PRIVATE VERBATIM_HAVE_QNN=1)
endif()
target_link_libraries(verbatim_npu PRIVATE dl log)

add_library(verbatim_jni SHARED verbatim_jni.cpp)
target_compile_options(verbatim_jni PRIVATE -Wall -Wextra -fvisibility=hidden)
target_link_libraries(verbatim_jni PRIVATE transcribe verbatim_npu android log)
