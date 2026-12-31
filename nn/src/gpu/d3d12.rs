//! Direct3D 12로 실행하는 [`Gpu`].
//!
//! 명령은 list 하나에 모아 넘긴다. 한 번에 넘기는 양은 앞서 걸린 시간을 보고 정해, 느린 GPU에서도 화면을 그리는 일이 끼어들
//! 수 있게 한다. 넘긴 list가 끝날 때까지 그 list가 쓰는 버퍼를 붙잡아 둔다.
//!
//! 버퍼는 list가 끝날 때마다 COMMON 상태로 돌아가고, list에서 처음 쓸 때 필요한 상태로 저절로 바뀐다. 그래서 상태는 list
//! 안에서만 기억한다.

use std::{collections::HashMap, ffi::c_void, mem::ManuallyDrop, ptr, slice};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        Graphics::{
            Direct3D::D3D_FEATURE_LEVEL_11_0,
            Direct3D12::*,
            Dxgi::{
                Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
                CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS,
                DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3,
                IDXGIFactory4,
            },
        },
        System::Threading::{CreateEventW, WaitForSingleObject},
    },
    core::Interface,
};

use super::{Gpu, NUMBERS, READS, Shader, WRITES};
use crate::Result;

/// 끝나기를 기다리지 않고 넘겨 두는 list의 수.
const LISTS: usize = 3;
/// list 하나가 걸리게 할 시간(초)의 범위. 화면이 한두 번 늦게 그려지는 것보다 길어지지 않게 한다.
const TAKES: [f64; 2] = [0.004, 0.015];
/// list 하나에 담는 계산의 수의 한도.
const MOST: usize = 256;
/// list 하나에 담는, GPU로 옮길 바이트의 한도.
const MOST_UPLOAD: usize = 64 << 20;
/// 답을 기다리는 시간. Windows는 2초 동안 답이 없는 GPU를 다시 시작하므로 이보다 길면 돌아오지 않는다.
const PATIENCE_MS: u32 = 10_000;

/// 모델을 실행할 수 있는 GPU 하나.
pub struct Adapter {
    pub name: String,
    /// CPU와 메모리를 함께 쓰는 내장 GPU인지 여부.
    pub integrated: bool,
    /// GPU에만 달린 메모리의 바이트 수. 내장 GPU는 작거나 0이다.
    pub memory: u64,
    inner: IDXGIAdapter1,
}

/// 이 PC에서 모델을 실행할 수 있는 GPU를 운영체제가 정한 순서로 찾는다. CPU로 흉내 내는 장치는 뺀다.
pub fn adapters() -> Result<Vec<Adapter>> {
    // SAFETY: COM 객체를 만들고 묻기만 한다.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let mut found = Vec::new();
        for index in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else { break };
            if adapter.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                && let Ok((adapter, _)) = inspect(adapter)
            {
                found.push(adapter);
            }
        }
        Ok(found)
    }
}

/// 필요한 기능이 모두 있으면 장치를 연다.
fn inspect(inner: IDXGIAdapter1) -> Result<(Adapter, ID3D12Device)> {
    // SAFETY: 묻는 구조체의 크기를 함께 넘긴다.
    unsafe {
        let desc = inner.GetDesc1()?;
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&inner, D3D_FEATURE_LEVEL_11_0, &mut device)?;
        let device = device.ok_or("no Direct3D 12 device")?;
        let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_4 };
        device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32)?;
        if model.HighestShaderModel.0 < D3D_SHADER_MODEL_6_4.0 {
            return Err("the GPU does not support shader model 6.4".into());
        }
        let mut kind = D3D12_FEATURE_DATA_ARCHITECTURE1::default();
        device.CheckFeatureSupport(D3D12_FEATURE_ARCHITECTURE1, (&raw mut kind).cast(), size_of_val(&kind) as u32)?;
        let name = String::from_utf16_lossy(&desc.Description);
        let adapter = Adapter {
            name: name.trim_end_matches('\0').to_owned(),
            integrated: kind.UMA.as_bool(),
            memory: desc.DedicatedVideoMemory as u64,
            inner,
        };
        Ok((adapter, device))
    }
}

/// GPU나 CPU가 읽고 쓰는 메모리.
pub struct Buffer {
    resource: ID3D12Resource,
    len: usize,
}

// SAFETY: Direct3D 12의 resource는 어느 스레드에서나 부를 수 있다.
unsafe impl Send for Buffer {}

/// 명령을 모으는 자리 하나.
struct List {
    allocator: ID3D12CommandAllocator,
    /// 이 list가 끝나면 fence가 갖는 값. 0이면 넘긴 적이 없다.
    value: u64,
    /// list가 쓰는 버퍼와 지금의 상태.
    used: HashMap<*mut c_void, (ID3D12Resource, D3D12_RESOURCE_STATES)>,
    runs: usize,
    uploaded: usize,
}

pub struct D3d12 {
    name: String,
    adapter: IDXGIAdapter3,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    commands: ID3D12GraphicsCommandList,
    root: ID3D12RootSignature,
    /// [`Shader`]의 순서대로, 처음 쓸 때 만든다.
    pipelines: [Option<ID3D12PipelineState>; 5],
    fence: ID3D12Fence,
    event: HANDLE,
    last: u64,
    lists: Vec<List>,
    now: usize,
    open: bool,
    /// list 하나에 담을 계산의 수.
    most: usize,
    stamps: ID3D12QueryHeap,
    stamps_read: Buffer,
    frequency: f64,
}

// SAFETY: Direct3D 12의 객체는 어느 스레드에서나 부를 수 있고, 명령을 적는 함수는 모두 `&mut self`를 받는다.
unsafe impl Send for D3d12 {}

impl D3d12 {
    pub fn new(adapter: &Adapter) -> Result<Self> {
        let (adapter, device) = inspect(adapter.inner.clone())?;
        Self::open(adapter, device)
    }

    /// Windows에 들어 있는, CPU로 흉내 내는 장치. GPU가 없는 PC에서 결과를 시험하는 데 쓴다.
    pub fn software() -> Result<Self> {
        // SAFETY: COM 객체를 만들기만 한다.
        let inner = unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            factory.EnumWarpAdapter()?
        };
        let (adapter, device) = inspect(inner)?;
        Self::open(adapter, device)
    }

    fn open(adapter: Adapter, device: ID3D12Device) -> Result<Self> {
        // SAFETY: 구조체가 가리키는 배열은 부르는 동안 살아 있다.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() })?;
            let lists = (0..LISTS)
                .map(|_| {
                    let allocator = device.CreateCommandAllocator(kind)?;
                    Ok(List { allocator, value: 0, used: HashMap::new(), runs: 0, uploaded: 0 })
                })
                .collect::<Result<Vec<_>>>()?;
            let commands: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &lists[0].allocator, None)?;
            commands.Close()?;

            let heap =
                D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * LISTS as u32, NodeMask: 0 };
            let mut stamps = None;
            device.CreateQueryHeap(&heap, &mut stamps)?;
            Ok(Self {
                adapter: adapter.inner.cast()?,
                name: adapter.name,
                root: root_signature(&device)?,
                pipelines: [const { None }; 5],
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                last: 0,
                lists,
                now: 0,
                open: false,
                most: 4,
                stamps: stamps.ok_or("no query heap")?,
                stamps_read: buffer(&device, 16 * LISTS, D3D12_HEAP_TYPE_READBACK)?,
                frequency: queue.GetTimestampFrequency()? as f64,
                event: CreateEventW(None, false, false, None)?,
                device,
                queue,
                commands,
            })
        }
    }

    /// 넘긴 list의 fence가 `value`가 되기를 기다린다.
    fn wait(&self, value: u64) -> Result<()> {
        // SAFETY: event는 이 객체가 닫을 때까지 살아 있다.
        unsafe {
            if self.fence.GetCompletedValue() < value {
                self.fence.SetEventOnCompletion(value, self.event)?;
                if WaitForSingleObject(self.event, PATIENCE_MS) != WAIT_OBJECT_0 {
                    return Err("the GPU did not answer".into());
                }
            }
            // 장치를 잃으면 fence가 가장 큰 값이 되어 기다림이 끝난다.
            Ok(self.device.GetDeviceRemovedReason()?)
        }
    }

    /// 명령을 적을 list를 연다. 자리가 없으면 가장 먼저 넘긴 list가 끝나기를 기다린다.
    fn begin(&mut self) -> Result<()> {
        if self.open {
            return Ok(());
        }
        let list = &self.lists[self.now];
        if list.value > 0 {
            self.wait(list.value)?;
            self.adjust()?;
        }
        let list = &mut self.lists[self.now];
        list.used.clear();
        (list.runs, list.uploaded) = (0, 0);
        // SAFETY: 이 allocator의 명령은 위에서 끝난 것을 확인했다.
        unsafe {
            list.allocator.Reset()?;
            self.commands.Reset(&list.allocator, None)?;
            self.commands.SetComputeRootSignature(&self.root);
            self.commands.EndQuery(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * self.now as u32);
        }
        self.open = true;
        Ok(())
    }

    /// 끝난 list가 걸린 시간을 보고 다음부터 담을 계산의 수를 정한다.
    fn adjust(&mut self) -> Result<()> {
        let mut stamps = [0; 16];
        self.stamps_read.load(16 * self.now, &mut stamps)?;
        let [from, to] = [0, 8].map(|at| u64::from_le_bytes(std::array::from_fn(|i| stamps[at + i])));
        let taken = to.saturating_sub(from) as f64 / self.frequency;
        let runs = self.lists[self.now].runs;
        if taken > TAKES[1] {
            self.most = (runs / 2).clamp(1, self.most);
        } else if taken < TAKES[0] && runs >= self.most {
            self.most = (self.most * 2).min(MOST);
        }
        Ok(())
    }

    /// 모은 명령을 GPU에 넘긴다.
    fn submit(&mut self) -> Result<()> {
        if !self.open {
            return Ok(());
        }
        self.open = false;
        let first = 2 * self.now as u32;
        // SAFETY: 명령이 쓰는 버퍼는 `used`가 붙잡고 있다.
        unsafe {
            let kind = D3D12_QUERY_TYPE_TIMESTAMP;
            self.commands.EndQuery(&self.stamps, kind, first + 1);
            let to = 16 * self.now as u64;
            self.commands.ResolveQueryData(&self.stamps, kind, first, 2, &self.stamps_read.resource, to);
            self.commands.Close()?;
            self.queue.ExecuteCommandLists(&[Some(self.commands.cast()?)]);
            self.last += 1;
            self.lists[self.now].value = self.last;
            self.queue.Signal(&self.fence, self.last)?;
        }
        self.now = (self.now + 1) % LISTS;
        Ok(())
    }

    /// 버퍼를 `state`로 쓰겠다고 알린다. 앞의 명령이 쓴 값을 읽거나 덮어쓸 때는 그 명령이 끝나기를 기다리게 한다.
    fn prepare(&mut self, resource: &ID3D12Resource, state: D3D12_RESOURCE_STATES) {
        let used = &mut self.lists[self.now].used;
        let Some((_, before)) = used.get_mut(&resource.as_raw()) else {
            used.insert(resource.as_raw(), (resource.clone(), state));
            return;
        };
        let before = std::mem::replace(before, state);
        // SAFETY: 구조체는 부르는 동안만 쓰이고, 참조 수를 늘리지 않은 resource는 `ManuallyDrop`이라 줄이지도 않는다.
        unsafe {
            let resource = ptr::read((&raw const *resource).cast::<ManuallyDrop<Option<ID3D12Resource>>>());
            let (kind, what) = if before != state {
                let change = D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: resource,
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: before,
                    StateAfter: state,
                };
                let what = D3D12_RESOURCE_BARRIER_0 { Transition: ManuallyDrop::new(change) };
                (D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, what)
            } else if state == D3D12_RESOURCE_STATE_UNORDERED_ACCESS {
                let what = D3D12_RESOURCE_UAV_BARRIER { pResource: resource };
                (D3D12_RESOURCE_BARRIER_TYPE_UAV, D3D12_RESOURCE_BARRIER_0 { UAV: ManuallyDrop::new(what) })
            } else {
                return;
            };
            self.commands.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: kind,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: what,
            }]);
        }
    }

    fn pipeline(&mut self, shader: Shader) -> Result<ID3D12PipelineState> {
        let place = &mut self.pipelines[shader as usize];
        if let Some(pipeline) = place {
            return Ok(pipeline.clone());
        }
        let code = code(shader);
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(self.root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: `code`는 프로그램이 끝날 때까지 살아 있고, root signature는 부른 뒤에 한 번만 놓는다.
        let made = unsafe {
            let made = self.device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            made?
        };
        Ok(place.insert(made).clone())
    }
}

impl Gpu for D3d12 {
    type Buffer = Buffer;

    fn name(&self) -> &str {
        &self.name
    }

    fn room(&self) -> Result<u64> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: 구조체 하나를 채운다.
        unsafe { self.adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)? };
        Ok(info.Budget.saturating_sub(info.CurrentUsage))
    }

    fn buffer(&mut self, bytes: usize) -> Result<Buffer> {
        buffer(&self.device, bytes, D3D12_HEAP_TYPE_DEFAULT)
    }

    fn len(&self, buffer: &Buffer) -> usize {
        buffer.len
    }

    fn upload(&mut self, to: &Buffer, at: usize, data: &[u8]) -> Result<()> {
        to.check(at, data.len())?;
        if data.is_empty() {
            return Ok(());
        }
        let from = buffer(&self.device, data.len(), D3D12_HEAP_TYPE_UPLOAD)?;
        from.store(data)?;
        self.begin()?;
        self.prepare(&to.resource, D3D12_RESOURCE_STATE_COPY_DEST);
        // SAFETY: 두 범위가 버퍼 안에 있다.
        unsafe { self.commands.CopyBufferRegion(&to.resource, at as u64, &from.resource, 0, data.len() as u64) };
        let list = &mut self.lists[self.now];
        list.used.insert(from.resource.as_raw(), (from.resource, D3D12_RESOURCE_STATE_GENERIC_READ));
        list.uploaded += data.len();
        if list.uploaded >= MOST_UPLOAD { self.submit() } else { Ok(()) }
    }

    fn run(
        &mut self,
        shader: Shader,
        numbers: &[u32],
        reads: &[&Buffer],
        writes: &[&Buffer],
        groups: [u32; 2],
    ) -> Result<()> {
        if numbers.len() > NUMBERS || reads.len() > READS || writes.len() > WRITES {
            return Err("too many arguments for a shader".into());
        }
        if groups.iter().any(|&count| count > D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION) {
            return Err("too many thread groups".into());
        }
        let is_same = |a: &&Buffer, b: &&Buffer| a.resource == b.resource;
        if writes.iter().enumerate().any(|(i, to)| reads.iter().chain(&writes[..i]).any(|from| is_same(to, from))) {
            return Err("a shader cannot write to a buffer it also uses elsewhere".into());
        }
        let pipeline = self.pipeline(shader)?;
        self.begin()?;
        reads.iter().for_each(|x| self.prepare(&x.resource, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
        writes.iter().for_each(|x| self.prepare(&x.resource, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
        // SAFETY: 버퍼는 `used`가 붙잡고 있다. shader가 버퍼 밖을 읽거나 쓰지 않는 것은 숫자를 정하는 쪽이 확인한다.
        unsafe {
            self.commands.SetPipelineState(&pipeline);
            self.commands.SetComputeRoot32BitConstants(0, numbers.len() as u32, numbers.as_ptr().cast(), 0);
            for (i, x) in (1..).zip(reads) {
                self.commands.SetComputeRootShaderResourceView(i, x.resource.GetGPUVirtualAddress());
            }
            for (i, x) in (1 + READS as u32..).zip(writes) {
                self.commands.SetComputeRootUnorderedAccessView(i, x.resource.GetGPUVirtualAddress());
            }
            self.commands.Dispatch(groups[0], groups[1], 1);
        }
        let list = &mut self.lists[self.now];
        list.runs += 1;
        if list.runs >= self.most { self.submit() } else { Ok(()) }
    }

    fn read(&mut self, from: &Buffer, at: usize, to: &mut [u8]) -> Result<()> {
        from.check(at, to.len())?;
        if to.is_empty() {
            return Ok(());
        }
        let back = buffer(&self.device, to.len(), D3D12_HEAP_TYPE_READBACK)?;
        self.begin()?;
        self.prepare(&from.resource, D3D12_RESOURCE_STATE_COPY_SOURCE);
        // SAFETY: 두 범위가 버퍼 안에 있고, `back`은 아래에서 끝나기를 기다릴 때까지 살아 있다.
        unsafe { self.commands.CopyBufferRegion(&back.resource, 0, &from.resource, at as u64, to.len() as u64) };
        let kept = (back.resource.clone(), D3D12_RESOURCE_STATE_COPY_DEST);
        self.lists[self.now].used.insert(back.resource.as_raw(), kept);
        self.submit()?;
        self.wait(self.last)?;
        back.load(0, to)
    }
}

impl Drop for D3d12 {
    fn drop(&mut self) {
        if self.wait(self.last).is_ok() {
            // SAFETY: 마지막 list까지 끝나 event를 쓰는 곳이 없다.
            _ = unsafe { CloseHandle(self.event) };
        } else {
            // 답이 없는 GPU는 버퍼를 아직 쓸 수 있으므로 놓지 않는다.
            self.lists.drain(..).for_each(std::mem::forget);
        }
    }
}

impl Buffer {
    fn check(&self, at: usize, len: usize) -> Result<()> {
        match at.checked_add(len) {
            Some(end) if end <= self.len => Ok(()),
            _ => Err(format!("{len} bytes at {at} do not fit in a buffer of {}", self.len).into()),
        }
    }

    /// CPU가 쓸 수 있는 버퍼에 적는다.
    fn store(&self, data: &[u8]) -> Result<()> {
        self.check(0, data.len())?;
        let mut to = ptr::null_mut();
        // SAFETY: `Map`이 돌려준 주소부터 버퍼의 길이만큼 쓸 수 있다.
        unsafe {
            self.resource.Map(0, Some(&D3D12_RANGE::default()), Some(&mut to))?;
            ptr::copy_nonoverlapping(data.as_ptr(), to.cast(), data.len());
            self.resource.Unmap(0, None);
        }
        Ok(())
    }

    /// CPU가 읽을 수 있는 버퍼에서 읽는다.
    fn load(&self, at: usize, to: &mut [u8]) -> Result<()> {
        self.check(at, to.len())?;
        let mut from = ptr::null_mut();
        // SAFETY: `Map`이 돌려준 주소부터 버퍼의 길이만큼 읽을 수 있다.
        unsafe {
            self.resource.Map(0, Some(&D3D12_RANGE { Begin: at, End: at + to.len() }), Some(&mut from))?;
            ptr::copy_nonoverlapping(from.cast::<u8>().add(at), to.as_mut_ptr(), to.len());
            self.resource.Unmap(0, Some(&D3D12_RANGE::default()));
        }
        Ok(())
    }
}

/// 미리 컴파일한 shader. 소스와 만드는 방법은 `scripts/shaders.sh`에 있다.
fn code(shader: Shader) -> &'static [u8] {
    match shader {
        Shader::Quantize => include_bytes!("shaders/quantize.dxil"),
        Shader::Many8 => include_bytes!("shaders/many8.dxil"),
        Shader::Many4 => include_bytes!("shaders/many4.dxil"),
        Shader::Few8 => include_bytes!("shaders/few8.dxil"),
        Shader::Few4 => include_bytes!("shaders/few4.dxil"),
    }
}

/// 모든 shader가 함께 쓰는 인자의 모양: 숫자, 읽는 버퍼, 쓰는 버퍼의 순서다.
fn root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let numbers = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: NUMBERS as u32 },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let buffers = |kind, count: usize| {
        (0..count as u32).map(move |register| D3D12_ROOT_PARAMETER {
            ParameterType: kind,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        })
    };
    let all: Vec<_> = std::iter::once(numbers)
        .chain(buffers(D3D12_ROOT_PARAMETER_TYPE_SRV, READS))
        .chain(buffers(D3D12_ROOT_PARAMETER_TYPE_UAV, WRITES))
        .collect();
    let desc =
        D3D12_ROOT_SIGNATURE_DESC { NumParameters: all.len() as u32, pParameters: all.as_ptr(), ..Default::default() };
    // SAFETY: `all`은 부르는 동안 살아 있고, blob의 주소와 길이는 blob이 알려 준 것이다.
    unsafe {
        let mut blob = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or("no root signature")?;
        let bytes = slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize());
        Ok(device.CreateRootSignature(0, bytes)?)
    }
}

fn buffer(device: &ID3D12Device, len: usize, heap: D3D12_HEAP_TYPE) -> Result<Buffer> {
    let (flags, state) = match heap {
        D3D12_HEAP_TYPE_UPLOAD => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ),
        D3D12_HEAP_TYPE_READBACK => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST),
        _ => (D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON),
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        // shader는 4바이트씩 읽는다.
        Width: len.max(1).next_multiple_of(4) as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let mut resource = None;
    // SAFETY: 구조체는 부르는 동안 살아 있다.
    unsafe { device.CreateCommittedResource(&properties, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource)? };
    Ok(Buffer { resource: resource.ok_or("no buffer")?, len })
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Once;

    use windows::Win32::Graphics::Direct3D12::{
        D3D12_MESSAGE_SEVERITY_WARNING, D3D12GetDebugInterface, ID3D12Debug, ID3D12InfoQueue,
    };

    use super::{super::Gpu, D3d12, Interface};

    /// CPU로 흉내 내는 장치. Windows의 "그래픽 도구"가 설치되어 있으면 API를 바르게 쓰는지도 검사한다.
    pub fn device() -> D3d12 {
        // 장치가 있을 때 검사를 켜면 그 장치를 잃으므로 맨 처음에 한 번만 켠다.
        static CHECKS: Once = Once::new();
        CHECKS.call_once(|| {
            let mut debug: Option<ID3D12Debug> = None;
            // SAFETY: 아직 장치를 만들지 않았다.
            unsafe {
                if D3D12GetDebugInterface(&mut debug).is_ok()
                    && let Some(debug) = debug
                {
                    debug.EnableDebugLayer();
                }
            }
        });
        D3d12::software().expect("Windows 11's software device")
    }

    /// 검사가 찾은 잘못을 모은다. 검사가 꺼져 있으면 `None`이다.
    pub fn complaints(gpu: &D3d12) -> Option<Vec<String>> {
        let queue: ID3D12InfoQueue = gpu.device.cast().ok()?;
        // SAFETY: 메시지의 크기를 먼저 묻고 그만큼의 정렬된 메모리에 받는다.
        unsafe {
            let all = (0..queue.GetNumStoredMessages()).map(|i| {
                let mut len = 0;
                queue.GetMessage(i, None, &mut len).unwrap();
                let mut space = vec![0u64; len.div_ceil(8)];
                let message = space.as_mut_ptr().cast();
                queue.GetMessage(i, Some(message), &mut len).unwrap();
                let message = &*message;
                let text = std::slice::from_raw_parts(message.pDescription, message.DescriptionByteLength);
                (message.Severity.0 <= D3D12_MESSAGE_SEVERITY_WARNING.0, String::from_utf8_lossy(text).into_owned())
            });
            Some(all.filter(|(bad, _)| *bad).map(|(_, text)| text).collect())
        }
    }

    #[test]
    fn keeps_the_order_of_uploads_and_reads() {
        let mut gpu = device();
        let buffer = gpu.buffer(1000).unwrap();
        gpu.upload(&buffer, 0, &[1; 1000]).unwrap();
        gpu.upload(&buffer, 10, &[2; 20]).unwrap();
        let mut out = [0; 40];
        gpu.read(&buffer, 1, &mut out).unwrap();
        assert_eq!(
            (out[..9].to_vec(), out[9..29].to_vec(), out[29..].to_vec()),
            (vec![1; 9], vec![2; 20], vec![1; 11])
        );
        gpu.upload(&buffer, 0, &[3; 1000]).unwrap();
        gpu.read(&buffer, 960, &mut out).unwrap();
        assert_eq!(out, [3; 40]);
        assert!(gpu.upload(&buffer, 990, &[0; 11]).is_err());
        assert!(gpu.read(&buffer, usize::MAX, &mut out).is_err());
        assert_eq!(complaints(&gpu).unwrap_or_default(), Vec::<String>::new());
    }
}
