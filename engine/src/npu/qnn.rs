//! QNN context binary를 Hexagon NPU(HTP 백엔드)에서 실행한다.
//!
//! context binary는 SoC 하나에 맞춰 미리 컴파일한 그래프다. 입력과 출력의 크기가 정해져 있고 가중치가 들어 있다.
//! QNN 라이브러리는 실행 중에 연다. 라이브러리가 없거나 NPU를 지원하지 않는 기기에서는 [`init`]이 실패하고,
//! 그러면 그래프도 열 수 없다.

use std::{
    env,
    ffi::{CStr, CString, c_void},
    fs::File,
    mem,
    path::Path,
    ptr, slice,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use half::{f16, slice::HalfFloatSliceExt};
use libloading::os::unix::{Library, RTLD_GLOBAL, RTLD_LOCAL, RTLD_NOW};
use memmap2::{MmapMut, MmapOptions};

use self::api::*;
use super::known;
use crate::{Result, error, info};

/// 빌드할 때 QNN header에서 만든 정의.
#[allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unreachable_pub, clippy::all)]
mod api {
    include!(concat!(env!("OUT_DIR"), "/qnn.rs"));
}

const TAG: &str = "verbatim-npu";
const SUCCESS: Qnn_ErrorHandle_t = QNN_SUCCESS as Qnn_ErrorHandle_t;

static BACKEND: OnceLock<Result<Backend>> = OnceLock::new();

/// NPU에 연결하고 한 줄짜리 설명을 돌려준다. 예: "Hexagon HTP v79, SoC 69, QNN 2.53.0"
///
/// 처음 부를 때만 연결하고, 그 뒤에는 처음 결과를 다시 돌려준다. `library_dir`은 앱의 native 라이브러리가 있는 폴더다.
pub fn init(library_dir: &Path) -> Result<&'static str> {
    let backend = BACKEND.get_or_init(|| {
        let opened = Backend::open(library_dir);
        match &opened {
            Ok(b) => info!(TAG, "{}, power votes {}", b.description, if b.power.is_some() { "on" } else { "off" }),
            Err(e) => info!(TAG, "NPU unavailable: {e}"),
        }
        opened
    });
    backend.as_ref().map(|b| b.description.as_str()).map_err(Clone::clone)
}

struct Backend {
    api: QnnInterface_ImplementationV2_42_t,
    /// 구성을 모르는 context binary를 열 때만 쓰므로 그때 연다.
    system: OnceLock<Result<QnnSystemInterface_ImplementationV1_16_t>>,
    backend: Qnn_BackendHandle_t,
    device: Qnn_DeviceHandle_t,
    power: Option<Power>,
    description: String,
}

struct Power {
    infrastructure: QnnHtpDevice_PerfInfrastructure_t,
    id: u32,
}

// SAFETY: 만든 뒤에는 바뀌지 않고, QNN의 함수는 여러 스레드에서 불러도 된다.
unsafe impl Send for Backend {}
// SAFETY: 위와 같다.
unsafe impl Sync for Backend {}

impl Backend {
    fn open(library_dir: &Path) -> Result<Self> {
        // DSP는 libQnnHtp*Skel.so를 이 폴더들에서 찾는다.
        let dsp_path = format!(
            "{};/system/lib/rfsa/adsp;/system/vendor/lib/rfsa/adsp;/vendor/dsp/cdsp;/dsp",
            library_dir.display()
        );
        // SAFETY: 앱은 시작할 때 한 스레드에서만 환경 변수를 바꾼다.
        unsafe { env::set_var("ADSP_LIBRARY_PATH", dsp_path) };

        let api = provider(
            "libQnnHtp.so",
            RTLD_GLOBAL,
            "QnnInterface_getProviders",
            |p: &QnnInterface_t| p.apiVersion.coreApiVersion,
            (QNN_API_VERSION_MAJOR, QNN_API_VERSION_MINOR),
        )?;
        // SAFETY: provider가 header와 같은 판인지 확인했다.
        let api = unsafe { api.__bindgen_anon_1.v2_42 };

        let mut backend = Self {
            api,
            system: OnceLock::new(),
            backend: ptr::null_mut(),
            device: ptr::null_mut(),
            power: None,
            description: String::new(),
        };
        let mut log = ptr::null_mut();
        // SAFETY: 받은 함수를 QNN 문서대로 부르고, 인자는 모두 호출이 끝날 때까지 살아 있다.
        unsafe {
            // 콜백을 주지 않으면 QNN이 logcat에 직접 쓴다. INFO부터는 그래프의 노드마다 한 줄씩 나온다.
            if need(api.logCreate)?(None, QNN_LOG_LEVEL_WARN, &mut log) != SUCCESS {
                log = ptr::null_mut();
            }
            let code = need(api.backendCreate)?(log, ptr::null_mut(), &mut backend.backend);
            backend.check("QnnBackend_create", code)?;
            let code = need(api.deviceCreate)?(log, ptr::null_mut(), &mut backend.device);
            if error_code(code) != u64::from(QNN_DEVICE_ERROR_UNSUPPORTED_FEATURE) {
                backend.check("QnnDevice_create", code)?;
            }
            backend.description = backend.describe(log)?;
            backend.power = backend.open_power();
        }
        Ok(backend)
    }

    unsafe fn describe(&self, log: Qnn_LogHandle_t) -> Result<String> {
        let mut chip = None;
        let mut platform = ptr::null();
        let mut build = ptr::null();
        // SAFETY: QNN이 채운 구조체를 version에 맞는 필드로 읽는다.
        unsafe {
            if need(self.api.deviceGetPlatformInfo)?(log, &mut platform) == SUCCESS {
                chip = platform.as_ref().and_then(|p| chip_of(p));
                need(self.api.deviceFreePlatformInfo)?(log, platform);
            }
            need(self.api.backendGetBuildId)?(&mut build);
            let build = if build.is_null() { "?".into() } else { CStr::from_ptr(build).to_string_lossy() };
            let (arch, soc) = chip.unwrap_or_default();
            Ok(format!("Hexagon HTP v{arch}, SoC {soc}, QNN {build}"))
        }
    }

    /// NPU의 동작 속도를 요청하는 데 필요한 것. 요청할 수 없는 기기에서도 그래프는 느리게 실행된다.
    unsafe fn open_power(&self) -> Option<Power> {
        let mut infrastructure: QnnDevice_Infrastructure_t = ptr::null_mut();
        let mut id = 0;
        // SAFETY: HTP 백엔드는 QnnHtpDevice_Infrastructure_t를 돌려준다.
        unsafe {
            if self.api.deviceGetInfrastructure?(&mut infrastructure) != SUCCESS {
                return None;
            }
            let htp = infrastructure.as_ref()?;
            if htp.infraType != QNN_HTP_DEVICE_INFRASTRUCTURE_TYPE_PERF {
                return None;
            }
            let infrastructure = htp.__bindgen_anon_1.perfInfra;
            (infrastructure.createPowerConfigId?(0, 0, &mut id) == SUCCESS).then_some(Power { infrastructure, id })
        }
    }

    /// NPU의 동작 속도를 요청한다. 실행하기 전에는 가장 빠르게 하고, 구간과 구간 사이가 실행 시간보다 훨씬 길므로
    /// 끝나면 다시 느리게 한다.
    fn vote(&self, busy: bool) {
        let Some(Power { infrastructure, id }) = &self.power else { return };
        let (low, high) = if busy {
            (DCVS_VOLTAGE_VCORNER_MAX_VOLTAGE_CORNER, DCVS_VOLTAGE_VCORNER_MAX_VOLTAGE_CORNER)
        } else {
            (DCVS_VOLTAGE_VCORNER_SVS2, DCVS_VOLTAGE_VCORNER_SVS)
        };
        let speed = QnnHtpPerfInfrastructure_DcvsV3_t {
            contextId: *id,
            setDcvsEnable: 1,
            dcvsEnable: u32::from(!busy),
            powerMode: if busy {
                QNN_HTP_PERF_INFRASTRUCTURE_POWERMODE_PERFORMANCE_MODE
            } else {
                QNN_HTP_PERF_INFRASTRUCTURE_POWERMODE_POWER_SAVER_MODE
            },
            setSleepLatency: 1,
            sleepLatency: if busy { 40 } else { 1000 }, // 마이크로초
            setSleepDisable: 0,
            sleepDisable: 0,
            setBusParams: 1,
            busVoltageCornerMin: low,
            busVoltageCornerTarget: low,
            busVoltageCornerMax: high,
            setCoreParams: 1,
            coreVoltageCornerMin: low,
            coreVoltageCornerTarget: low,
            coreVoltageCornerMax: high,
        };
        let speed = QnnHtpPerfInfrastructure_PowerConfig_t {
            option: QNN_HTP_PERF_INFRASTRUCTURE_POWER_CONFIGOPTION_DCVS_V3,
            __bindgen_anon_1: QnnHtpPerfInfrastructure_PowerConfig_t__bindgen_ty_1 { dcvsV3Config: speed },
        };
        // CPU가 잠들지 않고 DSP의 응답을 계속 확인하는 시간(마이크로초).
        let polling = QnnHtpPerfInfrastructure_PowerConfig_t {
            option: QNN_HTP_PERF_INFRASTRUCTURE_POWER_CONFIGOPTION_RPC_POLLING_TIME,
            __bindgen_anon_1: QnnHtpPerfInfrastructure_PowerConfig_t__bindgen_ty_1 {
                rpcPollingTimeConfig: if busy { 9999 } else { 0 },
            },
        };
        let mut configs = [ptr::from_ref(&speed), ptr::from_ref(&polling), ptr::null()];
        let Some(set) = infrastructure.setPowerConfig else { return };
        // SAFETY: configs는 null로 끝나고 호출이 끝날 때까지 살아 있다.
        let code = unsafe { set(*id, configs.as_mut_ptr()) };
        if code != SUCCESS {
            error!(TAG, "setPowerConfig(busy={busy}) failed (QNN error {})", error_code(code));
        }
    }

    fn system(&self) -> Result<QnnSystemInterface_ImplementationV1_16_t> {
        let open = || {
            let system = provider(
                "libQnnSystem.so",
                RTLD_LOCAL,
                "QnnSystemInterface_getProviders",
                |p: &QnnSystemInterface_t| p.systemApiVersion,
                (QNN_SYSTEM_API_VERSION_MAJOR, QNN_SYSTEM_API_VERSION_MINOR),
            )?;
            // SAFETY: provider가 header와 같은 판인지 확인했다.
            Ok(unsafe { system.__bindgen_anon_1.v1_16 })
        };
        self.system.get_or_init(open).clone()
    }

    /// context binary의 header에 적힌 그래프.
    fn read_header(&self, binary: &mut MmapMut) -> Result<Vec<GraphInfo>> {
        let system = self.system()?;
        let mut context = ptr::null_mut();
        let mut info = ptr::null();
        let mut size = 0;
        // SAFETY: header의 내용은 systemContextFree를 부르기 전까지 유효하고, 그 전에 모두 복사한다.
        unsafe {
            self.check("QnnSystemContext_create", need(system.systemContextCreate)?(&mut context))?;
            let code = need(system.systemContextGetBinaryInfo)?(
                context,
                binary.as_mut_ptr().cast(),
                binary.len() as u64,
                &mut info,
                &mut size,
            );
            let graphs = self.check("QnnSystemContext_getBinaryInfo", code).and_then(|()| {
                let info: &QnnSystemContext_BinaryInfo_t = info.as_ref().ok_or("the context binary has no header")?;
                GraphInfo::all(info)
            });
            need(system.systemContextFree)?(context);
            graphs
        }
    }

    fn check(&self, what: &str, code: Qnn_ErrorHandle_t) -> Result<()> {
        if code == SUCCESS {
            return Ok(());
        }
        let mut text = format!("{what} failed (QNN error {})", error_code(code));
        let mut message = ptr::null();
        if let Some(get_message) = self.api.errorGetMessage {
            // SAFETY: QNN이 라이브러리 안의 상수 문자열을 돌려준다.
            unsafe {
                if get_message(code, &mut message) == SUCCESS && !message.is_null() {
                    text += &format!(": {}", CStr::from_ptr(message).to_string_lossy());
                }
            }
        }
        Err(text)
    }
}

/// 라이브러리가 제공하는 인터페이스 가운데 빌드할 때 쓴 header와 맞는 것. major가 같고 minor가 같거나 높아야 한다.
fn provider<T: Copy>(
    library: &str,
    flags: i32,
    symbol: &str,
    version: impl Fn(&T) -> Qnn_Version_t,
    (major, minor): (u32, u32),
) -> Result<T> {
    type GetProviders<T> = unsafe extern "C" fn(*mut *mut *const T, *mut u32) -> Qnn_ErrorHandle_t;
    let mut providers = ptr::null_mut();
    let mut count = 0;
    // SAFETY: 앱에 넣은 Qualcomm의 라이브러리이고, symbol의 형식은 header에 있는 것과 같다.
    let providers = unsafe {
        let opened = Library::open(Some(library), RTLD_NOW | flags).map_err(|e| format!("{library}: {e}"))?;
        let get = *opened.get::<GetProviders<T>>(symbol).map_err(|e| format!("{library}: {e}"))?;
        // 받은 함수를 앱이 끝날 때까지 쓰므로 닫지 않는다.
        mem::forget(opened);
        if get(&mut providers, &mut count) != SUCCESS || providers.is_null() {
            return Err(format!("{symbol} failed"));
        }
        slice::from_raw_parts(providers, count as usize)
    };
    providers
        .iter()
        // SAFETY: 목록의 포인터는 null이거나 라이브러리 안의 상수를 가리킨다.
        .filter_map(|&p| unsafe { p.as_ref() })
        .find(|&p| version(p).major == major && version(p).minor >= minor)
        .copied()
        .ok_or_else(|| format!("{library} is older than the QNN API this app was built for"))
}

fn need<F>(function: Option<F>) -> Result<F> {
    function.ok_or_else(|| "the QNN library is missing a function".to_owned())
}

/// header의 QNN_GET_ERROR_CODE macro.
fn error_code(code: Qnn_ErrorHandle_t) -> u64 {
    code & 0xFFFF
}

/// NPU의 세대와 SoC 번호.
unsafe fn chip_of(platform: &QnnDevice_PlatformInfo_t) -> Option<(u32, u32)> {
    if platform.version != QNN_DEVICE_PLATFORM_INFO_VERSION_1 {
        return None;
    }
    // SAFETY: version과 devType에 맞는 필드만 읽는다.
    unsafe {
        let platform = platform.__bindgen_anon_1.v1;
        let device = platform.hwDevices.as_ref().filter(|_| platform.numHwDevices > 0)?;
        if device.version != QNN_DEVICE_HARDWARE_DEVICE_INFO_VERSION_1 {
            return None;
        }
        let extension = device.__bindgen_anon_1.v1.deviceInfoExtension.as_ref()?;
        if extension.devType != QNN_HTP_DEVICE_TYPE_ON_CHIP {
            return None;
        }
        let chip = extension.__bindgen_anon_1.onChipDevice;
        Some((chip.arch, chip.socModel))
    }
}

/// context binary의 header에 적힌 그래프 하나.
struct GraphInfo {
    name: CString,
    inputs: Vec<Tensor>,
    outputs: Vec<Tensor>,
}

impl GraphInfo {
    /// 앱에 넣은 표에 적힌 그래프.
    fn known(graph: &known::Graph) -> Result<Self> {
        let tensors = |list: &[known::Tensor], kind: Qnn_TensorType_t| {
            list.iter().map(|tensor| Tensor::known(tensor, kind)).collect::<Result<Vec<_>>>()
        };
        Ok(Self {
            name: CString::new(graph.name).map_err(|e| e.to_string())?,
            inputs: tensors(&graph.inputs, QNN_TENSOR_TYPE_APP_WRITE)?,
            outputs: tensors(&graph.outputs, QNN_TENSOR_TYPE_APP_READ)?,
        })
    }

    /// `info`의 포인터는 유효해야 한다.
    unsafe fn all(info: &QnnSystemContext_BinaryInfo_t) -> Result<Vec<Self>> {
        // SAFETY: version에 맞는 필드만 읽고, 배열의 길이는 QNN이 적은 값이다.
        unsafe {
            let versions = info.__bindgen_anon_1;
            let (graphs, count) = match info.version {
                QNN_SYSTEM_CONTEXT_BINARY_INFO_VERSION_1 => {
                    (versions.contextBinaryInfoV1.graphs, versions.contextBinaryInfoV1.numGraphs)
                }
                QNN_SYSTEM_CONTEXT_BINARY_INFO_VERSION_2 => {
                    (versions.contextBinaryInfoV2.graphs, versions.contextBinaryInfoV2.numGraphs)
                }
                QNN_SYSTEM_CONTEXT_BINARY_INFO_VERSION_3 => {
                    (versions.contextBinaryInfoV3.graphs, versions.contextBinaryInfoV3.numGraphs)
                }
                version => return Err(format!("unsupported context binary header (version {version})")),
            };
            (0..count as usize).map(|i| Self::new(&*graphs.add(i))).collect()
        }
    }

    /// `graph`의 포인터는 유효해야 한다.
    unsafe fn new(graph: &QnnSystemContext_GraphInfo_t) -> Result<Self> {
        // SAFETY: version에 맞는 필드만 읽고, 배열의 길이는 QNN이 적은 값이다.
        unsafe {
            let known = QNN_SYSTEM_CONTEXT_GRAPH_INFO_VERSION_1..=QNN_SYSTEM_CONTEXT_GRAPH_INFO_VERSION_3;
            if !known.contains(&graph.version) {
                return Err(format!("unsupported graph description (version {})", graph.version));
            }
            // 세 판의 앞부분 필드가 같다.
            let graph = graph.__bindgen_anon_1.graphInfoV1;
            let tensors = |list: *mut Qnn_Tensor_t, count: u32| {
                (0..count as usize).map(|i| Tensor::new(*list.add(i))).collect::<Result<Vec<_>>>()
            };
            Ok(Self {
                name: CStr::from_ptr(graph.graphName).to_owned(),
                inputs: tensors(graph.graphInputs, graph.numGraphInputs)?,
                outputs: tensors(graph.graphOutputs, graph.numGraphOutputs)?,
            })
        }
    }
}

/// 그래프의 입력이나 출력 하나. 값은 그래프가 쓰는 자료형으로 row-major 순서로 담는다.
pub struct Tensor {
    /// QNN이 알려 준 정의. 포인터는 [`bind`](Self::bind)가 채운다.
    raw: Qnn_Tensor_t,
    name: CString,
    shape: Vec<u32>,
    pub dims: Vec<usize>,
    data: Data,
}

enum Data {
    F32(Vec<f32>),
    F16(Vec<f16>),
    I32(Vec<i32>),
}

impl Tensor {
    /// 앱에 넣은 표에 적힌 입력이나 출력.
    fn known(tensor: &known::Tensor, kind: Qnn_TensorType_t) -> Result<Self> {
        let name = CString::new(tensor.name).map_err(|e| e.to_string())?;
        let mut dims = tensor.dims.clone();
        // SAFETY: C 구조체라 0으로 채운 상태도 유효하다.
        let mut raw: Qnn_Tensor_t = unsafe { mem::zeroed() };
        raw.version = QNN_TENSOR_VERSION_1;
        // SAFETY: version에 맞는 필드만 쓴다. name과 dims는 new가 복사할 때까지 살아 있다.
        unsafe {
            let own = &mut raw.__bindgen_anon_1.v1;
            own.id = tensor.id;
            own.name = name.as_ptr();
            own.type_ = kind;
            own.dataFormat = QNN_TENSOR_DATA_FORMAT_DENSE;
            own.dataType = match tensor.kind {
                known::Kind::F32 => QNN_DATATYPE_FLOAT_32,
                known::Kind::F16 => QNN_DATATYPE_FLOAT_16,
                known::Kind::I32 => QNN_DATATYPE_INT_32,
            };
            own.quantizeParams.encodingDefinition = QNN_DEFINITION_UNDEFINED;
            own.quantizeParams.quantizationEncoding = QNN_QUANTIZATION_ENCODING_UNDEFINED;
            own.rank = dims.len() as u32;
            own.dimensions = dims.as_mut_ptr();
            own.memType = QNN_TENSORMEMTYPE_RAW;
            Self::new(raw)
        }
    }

    /// `raw`의 포인터는 유효해야 한다.
    unsafe fn new(raw: Qnn_Tensor_t) -> Result<Self> {
        if !matches!(raw.version, QNN_TENSOR_VERSION_1 | QNN_TENSOR_VERSION_2) {
            return Err(format!("unsupported tensor description (version {})", raw.version));
        }
        // SAFETY: 두 판의 앞부분 필드가 같다. 2판은 그 뒤에 필드를 더했다.
        let (data_type, name, shape) = unsafe {
            let common = raw.__bindgen_anon_1.v1;
            let shape = slice::from_raw_parts(common.dimensions, common.rank as usize).to_vec();
            (common.dataType, CStr::from_ptr(common.name).to_owned(), shape)
        };
        let dims: Vec<usize> = shape.iter().map(|&d| d as usize).collect();
        let len = dims.iter().product();
        let data = match data_type {
            QNN_DATATYPE_FLOAT_32 => Data::F32(vec![0.0; len]),
            QNN_DATATYPE_FLOAT_16 => Data::F16(vec![f16::ZERO; len]),
            QNN_DATATYPE_INT_32 => Data::I32(vec![0; len]),
            other => return Err(format!("{name:?} has an unsupported type ({other:#x})")),
        };
        Ok(Self { raw, name, shape, dims, data })
    }

    /// QNN에 넘기는 형식. 안에 든 포인터는 이 tensor를 다시 빌리기 전까지 유효하다.
    fn bind(&mut self) -> Qnn_Tensor_t {
        let (data, bytes) = match &mut self.data {
            Data::F32(v) => (v.as_mut_ptr().cast::<c_void>(), size_of_val(v.as_slice())),
            Data::F16(v) => (v.as_mut_ptr().cast::<c_void>(), size_of_val(v.as_slice())),
            Data::I32(v) => (v.as_mut_ptr().cast::<c_void>(), size_of_val(v.as_slice())),
        };
        let mut raw = self.raw;
        // SAFETY: 두 판의 앞부분 필드가 같고, isDynamicDimensions는 2판에만 쓴다.
        unsafe {
            let common = &mut raw.__bindgen_anon_1.v1;
            common.name = self.name.as_ptr();
            common.dimensions = self.shape.as_mut_ptr();
            common.memType = QNN_TENSORMEMTYPE_RAW;
            common.__bindgen_anon_1.clientBuf = Qnn_ClientBuffer_t { data, dataSize: bytes as u32 };
            if raw.version == QNN_TENSOR_VERSION_2 {
                raw.__bindgen_anon_1.v2.isDynamicDimensions = ptr::null_mut();
            }
        }
        raw
    }

    pub fn name(&self) -> &str {
        self.name.to_str().unwrap_or_default()
    }

    /// 원소의 수.
    pub fn len(&self) -> usize {
        self.dims.iter().product()
    }

    /// 앞에서부터 `values`로 채우고 나머지는 0으로 둔다.
    pub fn set(&mut self, values: &[f32]) {
        match &mut self.data {
            Data::F32(v) => {
                v[..values.len()].copy_from_slice(values);
                v[values.len()..].fill(0.0);
            }
            Data::F16(v) => {
                v[..values.len()].convert_from_f32_slice(values);
                v[values.len()..].fill(f16::ZERO);
            }
            Data::I32(v) => {
                v.iter_mut().zip(values).for_each(|(to, &from)| *to = from as i32);
                v[values.len()..].fill(0);
            }
        }
    }

    /// 앞에서부터 `values`의 길이만큼 읽는다.
    pub fn get(&self, values: &mut [f32]) {
        match &self.data {
            Data::F32(v) => values.copy_from_slice(&v[..values.len()]),
            Data::F16(v) => v[..values.len()].convert_to_f32_slice(values),
            Data::I32(v) => values.iter_mut().zip(v).for_each(|(to, &from)| *to = from as f32),
        }
    }

    /// `from`의 값을 그대로 옮긴다. 크기와 자료형이 같아야 한다.
    pub fn copy_from(&mut self, from: &Self) -> Result<()> {
        match (&mut self.data, &from.data) {
            (Data::F32(to), Data::F32(from)) if to.len() == from.len() => to.copy_from_slice(from),
            (Data::F16(to), Data::F16(from)) if to.len() == from.len() => to.copy_from_slice(from),
            (Data::I32(to), Data::I32(from)) if to.len() == from.len() => to.copy_from_slice(from),
            _ => return Err(format!("{:?} does not fit {:?}", from.name, self.name)),
        }
        Ok(())
    }
}

/// NPU에 올린 그래프 하나.
pub struct Graph {
    pub name: String,
    context: Arc<Context>,
    graph: Qnn_GraphHandle_t,
    inputs: Vec<Tensor>,
    outputs: Vec<Tensor>,
}

// SAFETY: 한 번에 한 스레드에서만 쓰면 되고, 실행은 &mut self를 거친다.
unsafe impl Send for Graph {}

/// NPU에 올린 context binary 하나. 그 안의 그래프가 함께 쓴다.
struct Context {
    backend: &'static Backend,
    handle: Qnn_ContextHandle_t,
}

// SAFETY: 만든 뒤에는 바뀌지 않고, QNN의 함수는 여러 스레드에서 불러도 된다.
unsafe impl Send for Context {}
// SAFETY: 위와 같다.
unsafe impl Sync for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(free) = self.backend.api.contextFree {
            // SAFETY: 이 context를 쓰는 그래프가 모두 없어진 뒤에 한 번만 부른다.
            unsafe { free(self.handle, ptr::null_mut()) };
        }
    }
}

impl Graph {
    /// 그래프가 하나인 파일을 연다.
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_all(path)?.pop().ok_or_else(|| format!("no graph in {}", path.display()))
    }

    /// 파일에 있는 그래프를 모두 연다. 가중치를 DSP에 넘기므로 큰 파일은 몇 초가 걸린다.
    pub fn load_all(path: &Path) -> Result<Vec<Self>> {
        let backend = BACKEND.get().ok_or("the NPU is not initialised")?.as_ref().map_err(Clone::clone)?;
        let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        // QNN은 header를 읽을 때도 쓸 수 있는 buffer를 요구한다. 이렇게 열면 실제로 쓴 page만 복사된다.
        // SAFETY: 앱만 쓰는 파일이고, 여는 동안 바꾸지 않는다.
        let binary = unsafe { MmapOptions::new().map_copy(&file) };
        let mut binary = binary.map_err(|e| format!("cannot map {}: {e}", path.display()))?;
        let infos = match known::graphs(&binary) {
            Some(graphs) => graphs.iter().map(GraphInfo::known).collect::<Result<_>>()?,
            None => {
                info!(TAG, "{} is not in the table, reading its header", path.display());
                backend.read_header(&mut binary)?
            }
        };

        let started = Instant::now();
        let mut handle = ptr::null_mut();
        backend.vote(true);
        // SAFETY: binary는 호출이 끝날 때까지 살아 있고, QNN은 필요한 내용을 복사한다.
        let code = unsafe {
            need(backend.api.contextCreateFromBinary)?(
                backend.backend,
                backend.device,
                ptr::null_mut(),
                binary.as_ptr().cast(),
                binary.len() as u64,
                &mut handle,
                ptr::null_mut(),
            )
        };
        backend.vote(false);
        backend.check("QnnContext_createFromBinary", code)?;
        let context = Arc::new(Context { backend, handle });
        let megabytes = binary.len() as f64 / f64::from(1 << 20);
        let names: Vec<_> = infos.iter().map(|info| info.name.to_string_lossy()).collect();
        info!(TAG, "context {names:?}: {megabytes:.1} MB loaded in {} ms", started.elapsed().as_millis());

        let retrieve = |GraphInfo { name, inputs, outputs }| {
            let mut graph = ptr::null_mut();
            // SAFETY: name은 호출이 끝날 때까지 살아 있고, 그래프는 context가 있는 동안 유효하다.
            let code = unsafe { need(backend.api.graphRetrieve)?(handle, name.as_ptr(), &mut graph) };
            backend.check("QnnGraph_retrieve", code)?;
            let name = name.to_string_lossy().into_owned();
            Ok(Self { name, context: context.clone(), graph, inputs, outputs })
        };
        infos.into_iter().map(retrieve).collect()
    }

    pub fn input(&mut self, name: &str) -> Result<&mut Tensor> {
        find(&mut self.inputs, name)
    }

    pub fn output(&mut self, name: &str) -> Result<&mut Tensor> {
        find(&mut self.outputs, name)
    }

    pub fn inputs(&self) -> &[Tensor] {
        &self.inputs
    }

    pub fn outputs(&self) -> &[Tensor] {
        &self.outputs
    }

    /// 입력에 지금 들어 있는 값으로 그래프를 실행해 출력을 채운다.
    pub fn run(&mut self) -> Result<()> {
        let mut inputs: Vec<_> = self.inputs.iter_mut().map(Tensor::bind).collect();
        let mut outputs: Vec<_> = self.outputs.iter_mut().map(Tensor::bind).collect();
        let backend = self.context.backend;
        backend.vote(true);
        // SAFETY: 배열과 그 안의 포인터는 호출이 끝날 때까지 살아 있다.
        let code = unsafe {
            need(backend.api.graphExecute)?(
                self.graph,
                inputs.as_mut_ptr(),
                inputs.len() as u32,
                outputs.as_mut_ptr(),
                outputs.len() as u32,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        backend.vote(false);
        backend.check("QnnGraph_execute", code)
    }
}

/// 출력의 이름과 값.
pub type Outputs = Vec<(String, Vec<f32>)>;

/// context binary에 있는 그래프 `name`을 `runs`번 실행하고 마지막 출력과 실행마다 걸린 시간을 돌려준다. `input`은 이름에 해당하는
/// 입력의 값을 돌려준다. 이름을 주지 않으면 첫 그래프를 실행한다.
pub fn run_graph(
    path: &Path,
    name: Option<&str>,
    input: impl Fn(&str) -> Result<Vec<f32>>,
    runs: usize,
) -> Result<(Outputs, Vec<Duration>)> {
    let mut graphs = Graph::load_all(path)?.into_iter();
    let mut graph = graphs.find(|graph| name.is_none_or(|name| graph.name == name)).ok_or("no such graph")?;
    for tensor in &mut graph.inputs {
        let name = tensor.name.to_string_lossy();
        let values = input(&name)?;
        if values.len() != tensor.len() {
            return Err(format!("{name} takes {} values, not {}", tensor.len(), values.len()));
        }
        tensor.set(&values);
    }
    let times = (0..runs)
        .map(|_| {
            let started = Instant::now();
            graph.run().map(|()| started.elapsed())
        })
        .collect::<Result<_>>()?;
    let read = |tensor: &Tensor| {
        let mut values = vec![0.0; tensor.len()];
        tensor.get(&mut values);
        (tensor.name.to_string_lossy().into_owned(), values)
    };
    Ok((graph.outputs.iter().map(read).collect(), times))
}

fn find<'a>(tensors: &'a mut [Tensor], name: &str) -> Result<&'a mut Tensor> {
    tensors
        .iter_mut()
        .find(|t| t.name.to_bytes() == name.as_bytes())
        .ok_or_else(|| format!("the NPU graph has no tensor named {name}"))
}
