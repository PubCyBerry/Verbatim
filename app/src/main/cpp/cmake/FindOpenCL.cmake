# ggml's OpenCL backend calls find_package(OpenCL). Android has no OpenCL
# library to link against: the headers come from the Khronos checkout in
# third_party, and the "library" is verbatim_opencl_loader (opencl_loader.c),
# which finds the device's libOpenCL.so at run time.
set(OpenCL_FOUND TRUE)
set(OpenCL_INCLUDE_DIRS "${VERBATIM_OPENCL_HEADERS}")
set(OpenCL_LIBRARIES verbatim_opencl_loader)
