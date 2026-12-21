//! ggml의 OpenCL 백엔드가 호출하는 OpenCL 함수.
//!
//! Android에는 링크할 OpenCL 라이브러리가 없으므로 기기의 libOpenCL.so를 실행 중에 찾아 호출을 넘긴다.
//! 라이브러리가 없으면 clGetPlatformIDs가 실패하고 OpenCL 장치는 목록에 나오지 않는다.

#![allow(non_snake_case)]

use std::{
    ffi::{c_char, c_int, c_uchar, c_uint, c_void},
    ptr,
    sync::LazyLock,
};

use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

use crate::info;

/// 이름만 적은 파일은 제조사가 공개한 라이브러리에서 찾는다(manifest의 uses-native-library). 경로를 적은 파일은
/// 라이브러리를 공개하지 않은 기기에서 쓴다.
const LIBRARIES: [&str; 6] = [
    "libOpenCL.so",
    "libOpenCL-pixel.so",
    "libOpenCL-car.so",
    "/vendor/lib64/libOpenCL.so",
    "/system/vendor/lib64/libOpenCL.so",
    "/system/lib64/libOpenCL.so",
];

const CL_DEVICE_NOT_AVAILABLE: c_int = -2;

static LIBRARY: LazyLock<Option<Library>> = LazyLock::new(|| {
    for name in LIBRARIES {
        // SAFETY: 기기 제조사의 OpenCL 라이브러리다.
        if let Ok(library) = unsafe { Library::open(Some(name), RTLD_NOW | RTLD_LOCAL) } {
            info!("verbatim-opencl", "using {name}");
            return Some(library);
        }
    }
    info!("verbatim-opencl", "no OpenCL library on this device");
    None
});

/// OpenCL의 객체(cl_mem, cl_kernel, cl_event 등). 모두 불투명한 포인터다.
type Object = *mut c_void;
type Objects = *const Object;
/// cl_mem_flags, cl_command_queue_properties, cl_map_flags, cl_device_type.
type Bits = u64;
type Sizes = *const usize;
type ErrorOut = *mut c_int;

/// OpenCL 함수마다 같은 이름의 함수를 정의해 기기의 라이브러리로 호출을 넘긴다.
///
/// `status` 함수는 오류 코드를 돌려주고, `object` 함수는 만든 것을 돌려주면서 마지막 인자에 오류 코드를 쓴다.
macro_rules! forward {
    ($(status $name:ident($($arg:ident: $ty:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $name($($arg: $ty),*) -> c_int {
            type F = unsafe extern "C" fn($($ty),*) -> c_int;
            static FUNCTION: LazyLock<Option<F>> = LazyLock::new(|| {
                // SAFETY: OpenCL 표준에 정의된 함수의 형식이다.
                LIBRARY.as_ref().and_then(|l| unsafe { l.get::<F>(stringify!($name)) }.ok()).map(|f| *f)
            });
            // SAFETY: 받은 인자를 그대로 넘긴다.
            FUNCTION.map_or(CL_DEVICE_NOT_AVAILABLE, |f| unsafe { f($($arg),*) })
        }
    )*};
    ($(object $name:ident($($arg:ident: $ty:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $name($($arg: $ty,)* error: ErrorOut) -> Object {
            type F = unsafe extern "C" fn($($ty,)* ErrorOut) -> Object;
            static FUNCTION: LazyLock<Option<F>> = LazyLock::new(|| {
                // SAFETY: OpenCL 표준에 정의된 함수의 형식이다.
                LIBRARY.as_ref().and_then(|l| unsafe { l.get::<F>(stringify!($name)) }.ok()).map(|f| *f)
            });
            if let Some(f) = *FUNCTION {
                // SAFETY: 받은 인자를 그대로 넘긴다.
                return unsafe { f($($arg,)* error) };
            }
            if !error.is_null() {
                // SAFETY: 호출하는 쪽이 null이거나 쓸 수 있는 주소를 준다.
                unsafe { *error = CL_DEVICE_NOT_AVAILABLE };
            }
            ptr::null_mut()
        }
    )*};
}

type BuildNotify = Option<unsafe extern "C" fn(Object, *mut c_void)>;
type ContextNotify = Option<unsafe extern "C" fn(*const c_char, *const c_void, usize, *mut c_void)>;

forward! {
    object clCreateBuffer(context: Object, flags: Bits, size: usize, host: *mut c_void);
    object clCreateBufferWithProperties(context: Object, properties: *const u64, flags: Bits, size: usize, host: *mut c_void);
    object clCreateCommandQueue(context: Object, device: Object, properties: Bits);
    object clCreateContext(properties: *const isize, n_devices: c_uint, devices: Objects, notify: ContextNotify, user_data: *mut c_void);
    object clCreateImage(context: Object, flags: Bits, format: *const c_void, desc: *const c_void, host: *mut c_void);
    object clCreateKernel(program: Object, name: *const c_char);
    object clCreateProgramWithBinary(context: Object, n_devices: c_uint, devices: Objects, lengths: Sizes, binaries: *const *const c_uchar, status: *mut c_int);
    object clCreateProgramWithSource(context: Object, count: c_uint, strings: *const *const c_char, lengths: Sizes);
    object clCreateSubBuffer(buffer: Object, flags: Bits, create_type: c_uint, info: *const c_void);
    object clEnqueueMapBuffer(queue: Object, buffer: Object, blocking: c_uint, flags: Bits, offset: usize, size: usize, n_wait: c_uint, wait: Objects, event: *mut Object);
}

forward! {
    status clBuildProgram(program: Object, n_devices: c_uint, devices: Objects, options: *const c_char, notify: BuildNotify, user_data: *mut c_void);
    status clEnqueueBarrierWithWaitList(queue: Object, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueCopyBuffer(queue: Object, from: Object, to: Object, from_offset: usize, to_offset: usize, size: usize, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueFillBuffer(queue: Object, buffer: Object, pattern: *const c_void, pattern_size: usize, offset: usize, size: usize, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueMarkerWithWaitList(queue: Object, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueNDRangeKernel(queue: Object, kernel: Object, work_dim: c_uint, offset: Sizes, global: Sizes, local: Sizes, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueReadBuffer(queue: Object, buffer: Object, blocking: c_uint, offset: usize, size: usize, to: *mut c_void, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueUnmapMemObject(queue: Object, object: Object, mapped: *mut c_void, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clEnqueueWriteBuffer(queue: Object, buffer: Object, blocking: c_uint, offset: usize, size: usize, from: *const c_void, n_wait: c_uint, wait: Objects, event: *mut Object);
    status clFinish(queue: Object);
    status clFlush(queue: Object);
    status clGetDeviceIDs(platform: Object, device_type: Bits, n_entries: c_uint, devices: *mut Object, n_devices: *mut c_uint);
    status clGetDeviceInfo(device: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetEventProfilingInfo(event: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetKernelInfo(kernel: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetKernelSubGroupInfo(kernel: Object, device: Object, param: c_uint, input_size: usize, input: *const c_void, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetKernelWorkGroupInfo(kernel: Object, device: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetPlatformIDs(n_entries: c_uint, platforms: *mut Object, n_platforms: *mut c_uint);
    status clGetPlatformInfo(platform: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetProgramBuildInfo(program: Object, device: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clGetProgramInfo(program: Object, param: c_uint, size: usize, value: *mut c_void, size_ret: *mut usize);
    status clReleaseEvent(event: Object);
    status clReleaseKernel(kernel: Object);
    status clReleaseMemObject(object: Object);
    status clReleaseProgram(program: Object);
    status clSetKernelArg(kernel: Object, index: c_uint, size: usize, value: *const c_void);
    status clWaitForEvents(n_events: c_uint, events: Objects);
}
