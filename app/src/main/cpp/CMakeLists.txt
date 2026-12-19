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
set(TRANSCRIBE_VULKAN         OFF CACHE BOOL "" FORCE)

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

add_library(verbatim_jni SHARED verbatim_jni.cpp)
target_compile_options(verbatim_jni PRIVATE -Wall -Wextra -fvisibility=hidden)
target_link_libraries(verbatim_jni PRIVATE transcribe android log)
