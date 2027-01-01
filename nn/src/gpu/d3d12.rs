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
                IDXGIDevice, IDXGIFactory4,
            },
        },
        System::Threading::{CreateEventW, WaitForSingleObject},
    },
    core::Interface,
};

use super::{Gpu, NUMBERS, READS, Shader, WRITES, usage::dedicated_usage};
use crate::Result;

/// 끝나기를 기다리지 않고 넘겨 두는 list의 수. 다른 프로그램이 CPU를 많이 쓰면 이 스레드가 늦게 깨어나므로, 그동안 GPU가 쉬지 않게
/// 넉넉히 둔다.
const LISTS: usize = 8;
/// list 하나가 걸리게 할 시간(초)의 범위. 화면이 한두 번 늦게 그려지는 것보다 길어지지 않게 한다.
const TAKES: [f64; 2] = [0.004, 0.015];
/// list 하나에 담는 계산의 수의 한도.
const MOST: usize = 256;
/// 처음에 list 하나에 담는 일의 크기. 느린 내장 GPU에서도 몇 ms에 끝날 만큼 작게 시작한다.
const START: usize = 1 << 29;
/// 아무리 작은 계산도 이만큼의 일로 센다. 계산을 시작하고 앞의 계산을 기다리는 시간이다.
const LEAST: usize = 1 << 22;
/// list 하나에 담는, GPU로 옮길 바이트의 한도.
const MOST_UPLOAD: usize = 32 << 20;
/// GPU로 옮길 값을 담아 두는 메모리의 한도. 넘으면 앞의 것을 옮기기를 기다려 다시 쓴다.
const MOST_STAGING: usize = 128 << 20;
/// 모델을 다 연 뒤에도 남겨 두는, CPU가 쓰는 버퍼의 크기의 한도.
const MOST_SPARE: usize = 8 << 20;
/// 여러 가중치가 나눠 쓰는 메모리의 크기.
const BLOCK: usize = 64 << 20;
/// 이만큼까지 옮긴 list는 계산한 시간만 걸린 것으로 본다.
const LITTLE_UPLOAD: usize = 1 << 20;
/// 답을 기다리는 시간. Windows는 2초 동안 답이 없는 GPU를 다시 시작하므로 이보다 길면 돌아오지 않는다.
const PATIENCE_MS: u32 = 10_000;

/// 모델을 실행할 수 있는 GPU 하나. 장치를 붙잡고 있으므로 [`D3d12`]를 연 뒤에는 버린다. 그러지 않으면 잃은 장치를 다시 열 수 없다.
pub struct Adapter {
    /// 앱을 다시 켜도 같은 GPU를 가리키는 이름. 제조사와 제품의 번호이고, 같은 제품이 여럿이면 차례를 붙인다.
    pub id: String,
    pub name: String,
    /// 드라이버의 버전. 바뀌면 결과를 다시 확인해야 한다.
    pub driver: String,
    /// CPU와 메모리를 함께 쓰는 내장 GPU인지 여부.
    pub integrated: bool,
    /// GPU에만 달린 메모리의 바이트 수. 내장 GPU는 작거나 0이다.
    pub memory: u64,
    inner: IDXGIAdapter1,
    /// 여는 데 시간이 걸려 갖고 있는다.
    device: ID3D12Device,
}

/// 이 PC에서 모델을 실행할 수 있는 GPU를 운영체제가 정한 순서로 찾는다. CPU로 흉내 내는 장치는 뺀다. GPU마다 장치를 연다.
pub fn adapters() -> Result<Vec<Adapter>> {
    Ok(hardware()?.into_iter().filter_map(|(id, inner)| inspect(id, inner).ok()).collect())
}

/// [`adapters`]에서 빠진 GPU의 이름과 그 까닭. GPU마다 장치를 연다.
pub fn unfit() -> Result<Vec<(String, String)>> {
    let why = |(id, inner): (String, IDXGIAdapter1)| {
        // SAFETY: 묻기만 한다.
        let name = unsafe { inner.GetDesc1() }.map(|desc| String::from_utf16_lossy(&desc.Description));
        let why = inspect(id.clone(), inner).err()?.to_string();
        Some((name.map_or(id, |name| name.trim_end_matches('\0').to_owned()), why))
    };
    Ok(hardware()?.into_iter().filter_map(why).collect())
}

/// [`Adapter::id`]가 `id`인 GPU만 연다. 없으면 `None`이다.
pub fn find(id: &str) -> Result<Option<Adapter>> {
    let found = hardware()?.into_iter().find(|(other, _)| other == id);
    found.map(|(id, inner)| inspect(id, inner)).transpose()
}

/// [`Adapter::id`]가 `id`인 GPU에 남은 메모리의 바이트 수. 장치는 열지 않는다. 없으면 `None`이고, 다른
/// 프로그램이 쓰는 양을 알 수 없으면 오류다.
///
/// 다른 프로그램이 쓰는 것까지 뺀 값이다. [`Gpu::room`]은 메모리가 모자라기 전까지는 다른 프로그램의 몫을 빼지 않는다. 내장 GPU는 전용
/// 메모리만 세므로 거의 0이다.
pub fn room(id: &str) -> Result<Option<u64>> {
    let Some((_, inner)) = hardware()?.into_iter().find(|(other, _)| other == id) else { return Ok(None) };
    // SAFETY: 묻기만 한다.
    let (desc, info) = unsafe {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        inner.cast::<IDXGIAdapter3>()?.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)?;
        (inner.GetDesc1()?, info)
    };
    let own = info.Budget.saturating_sub(info.CurrentUsage);
    // 이 프로그램의 몫만으로는 메모리가 가득 차도 넉넉해 보이므로 어림하지 않는다.
    let used = dedicated_usage(desc.AdapterLuid).ok_or("the graphics memory in use is unknown")?;
    Ok(Some((desc.DedicatedVideoMemory as u64).saturating_sub(used).min(own)))
}

/// 장치를 열지 않고 GPU와 그 이름만 찾는다.
fn hardware() -> Result<Vec<(String, IDXGIAdapter1)>> {
    // SAFETY: COM 객체를 만들고 묻기만 한다.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let mut found: Vec<(String, IDXGIAdapter1)> = Vec::new();
        for index in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else { break };
            let desc = adapter.GetDesc1()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let id = format!("{:04x}-{:04x}-{:08x}", desc.VendorId, desc.DeviceId, desc.SubSysId);
            let before = found.iter().filter(|(other, _)| other.split('/').next() == Some(&id)).count();
            found.push((if before > 0 { format!("{id}/{before}") } else { id }, adapter));
        }
        Ok(found)
    }
}

/// 필요한 기능이 모두 있으면 장치를 연다.
fn inspect(id: String, inner: IDXGIAdapter1) -> Result<Adapter> {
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
        // 드라이버의 버전은 16비트 숫자 네 개다. 알 수 없으면 비워 둔다.
        let version = inner.CheckInterfaceSupport(&IDXGIDevice::IID).map(|version| {
            let part = |at: u32| version >> (at * 16) & 0xffff;
            format!("{}.{}.{}.{}", part(3), part(2), part(1), part(0))
        });
        Ok(Adapter {
            id,
            driver: version.unwrap_or_default(),
            name: name.trim_end_matches('\0').to_owned(),
            integrated: kind.UMA.as_bool(),
            memory: desc.DedicatedVideoMemory as u64,
            inner,
            device,
        })
    }
}

/// GPU나 CPU가 읽고 쓰는 메모리.
pub struct Buffer {
    resource: ID3D12Resource,
    /// `resource`에서 시작하는 자리. 가중치가 아니면 0이다.
    start: usize,
    len: usize,
    /// shader가 쓸 수 있는지 여부.
    writable: bool,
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
    /// 담은 계산의 크기의 합.
    work: usize,
    uploaded: usize,
    /// GPU로 옮길 값이 든 버퍼. list가 끝나면 다시 쓴다.
    staging: Vec<Buffer>,
}

pub struct D3d12 {
    name: String,
    adapter: IDXGIAdapter3,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    commands: ID3D12GraphicsCommandList,
    root: ID3D12RootSignature,
    /// [`Shader`]의 순서대로, 처음 쓸 때 만든다.
    pipelines: [Option<ID3D12PipelineState>; Shader::COUNT],
    fence: ID3D12Fence,
    event: HANDLE,
    last: u64,
    lists: Vec<List>,
    /// CPU가 적는 버퍼와 읽는 버퍼 가운데 지금 쓰지 않는 것. 만드는 시간이 옮기는 시간보다 길어서 다시 쓴다.
    spare: [Vec<Buffer>; 2],
    /// 가중치를 이어서 둘 메모리와 다음 자리.
    block: Option<(ID3D12Resource, usize)>,
    /// 가중치가 든 메모리 전부와, 지금 그래픽 메모리에서 내보냈는지 여부.
    blocks: Vec<ID3D12Resource>,
    resting: bool,
    now: usize,
    open: bool,
    /// list 하나에 담을 일의 크기.
    most: usize,
    /// 기다려도 답이 없었는지 여부. 그 뒤로는 아무것도 맡기지 않는다.
    stuck: bool,
    stamps: ID3D12QueryHeap,
    stamps_read: Buffer,
    frequency: f64,
}

// SAFETY: Direct3D 12의 객체는 어느 스레드에서나 부를 수 있고, 명령을 적는 함수는 모두 `&mut self`를 받는다.
unsafe impl Send for D3d12 {}

impl D3d12 {
    pub fn new(adapter: &Adapter) -> Result<Self> {
        Self::open(adapter)
    }

    /// Windows에 들어 있는, CPU로 흉내 내는 장치. GPU가 없는 PC에서 결과를 시험하는 데 쓴다.
    pub fn software() -> Result<Self> {
        // SAFETY: COM 객체를 만들기만 한다.
        let inner = unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            factory.EnumWarpAdapter()?
        };
        Self::open(&inspect("software".to_owned(), inner)?)
    }

    fn open(adapter: &Adapter) -> Result<Self> {
        let device = adapter.device.clone();
        // SAFETY: 구조체가 가리키는 배열은 부르는 동안 살아 있다.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() })?;
            let lists = (0..LISTS)
                .map(|_| {
                    let allocator = device.CreateCommandAllocator(kind)?;
                    Ok(List {
                        allocator,
                        value: 0,
                        used: HashMap::new(),
                        runs: 0,
                        work: 0,
                        uploaded: 0,
                        staging: Vec::new(),
                    })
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
                name: adapter.name.clone(),
                root: root_signature(&device)?,
                pipelines: [const { None }; Shader::COUNT],
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                last: 0,
                lists,
                spare: Default::default(),
                block: None,
                blocks: Vec::new(),
                resting: false,
                now: 0,
                open: false,
                most: START,
                stuck: false,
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
    fn wait(&mut self, value: u64) -> Result<()> {
        // SAFETY: event는 이 객체가 닫을 때까지 살아 있다.
        unsafe {
            if self.fence.GetCompletedValue() < value {
                self.fence.SetEventOnCompletion(value, self.event)?;
                if self.stuck || WaitForSingleObject(self.event, PATIENCE_MS) != WAIT_OBJECT_0 {
                    self.stuck = true;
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
        self.wake()?;
        let value = self.lists[self.now].value;
        if value > 0 {
            self.wait(value)?;
            self.adjust()?;
        }
        let list = &mut self.lists[self.now];
        list.used.clear();
        self.spare[0].append(&mut list.staging);
        (list.runs, list.work, list.uploaded) = (0, 0, 0);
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

    /// 끝난 list가 걸린 시간을 보고 다음부터 담을 일의 크기를 정한다.
    fn adjust(&mut self) -> Result<()> {
        let list = &self.lists[self.now];
        // 값을 옮긴 시간이 섞이면 계산의 빠르기를 알 수 없다.
        if list.runs == 0 || list.uploaded > LITTLE_UPLOAD {
            return Ok(());
        }
        let mut stamps = [0; 16];
        self.stamps_read.load(16 * self.now, &mut stamps)?;
        let [from, to] = [0, 8].map(|at| u64::from_le_bytes(std::array::from_fn(|i| stamps[at + i])));
        let taken = to.saturating_sub(from) as f64 / self.frequency;
        self.most = next_size(self.most, list.work, taken);
        Ok(())
    }

    /// 끝난 list가 붙잡고 있던 버퍼를 놓는다. 걸린 시간을 읽는 데 쓰는 값은 남긴다.
    fn release(&mut self) {
        // SAFETY: 값을 읽기만 한다.
        let done = unsafe { self.fence.GetCompletedValue() };
        // 지금 모으는 list의 값은 앞서 그 자리를 쓴 list의 것이다.
        let collecting = self.open.then_some(self.now);
        for (index, list) in self.lists.iter_mut().enumerate() {
            if Some(index) == collecting || list.value > done {
                continue;
            }
            list.used.clear();
            self.spare[0].append(&mut list.staging);
        }
    }

    /// CPU가 쓰는 버퍼를 꺼낸다. `kind`는 [`spare`](Self::spare)의 자리다.
    fn staging(&mut self, kind: usize, len: usize) -> Result<Buffer> {
        self.release();
        let waiting = |lists: &[List]| lists.iter().flat_map(|list| &list.staging).map(|b| b.len).sum::<usize>();
        while kind == 0 && waiting(&self.lists) + len > MOST_STAGING {
            self.submit()?;
            let first = self.lists.iter().filter(|list| !list.staging.is_empty()).map(|list| list.value).min();
            let Some(first) = first else { break };
            self.wait(first)?;
            self.release();
        }
        let spare = &mut self.spare[kind];
        // 큰 버퍼를 작은 일에 쓰면 큰 일을 할 때 또 만들게 되므로 맞는 것 가운데 가장 작은 것을 쓴다.
        let fits = spare.iter().enumerate().filter(|(_, buffer)| buffer.len >= len);
        if let Some((at, _)) = fits.min_by_key(|(_, buffer)| buffer.len) {
            return Ok(spare.swap_remove(at));
        }
        // 모자란 것은 앞으로도 쓰지 못하므로 버리고 넉넉히 만든다.
        if spare.iter().map(|buffer| buffer.len).sum::<usize>() + len > MOST_STAGING {
            spare.clear();
        }
        let kind = [D3D12_HEAP_TYPE_UPLOAD, D3D12_HEAP_TYPE_READBACK][kind];
        buffer(&self.device, len.next_power_of_two().max(1 << 16), kind)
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

    /// 버퍼마다 적힌 상태로 쓰겠다고 알린다. 앞의 명령이 쓴 값을 읽거나 덮어쓸 때는 그 명령이 끝나기를 기다리게 한다.
    ///
    /// 하나씩 알리면 GPU가 그때마다 멈추므로 한 번에 알린다.
    fn prepare<'a>(&mut self, buffers: impl Iterator<Item = (&'a Buffer, D3D12_RESOURCE_STATES)>) {
        let used = &mut self.lists[self.now].used;
        let mut barriers = Vec::with_capacity(READS + WRITES);
        for (Buffer { resource, .. }, state) in buffers {
            let Some((_, before)) = used.get_mut(&resource.as_raw()) else {
                used.insert(resource.as_raw(), (resource.clone(), state));
                continue;
            };
            let before = std::mem::replace(before, state);
            // SAFETY: 아래에서 부르는 동안만 쓰이고, 참조 수를 늘리지 않은 resource는 `ManuallyDrop`이라 줄이지도 않는다.
            let resource = unsafe { ptr::read((&raw const *resource).cast::<ManuallyDrop<Option<ID3D12Resource>>>()) };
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
                continue;
            };
            barriers.push(D3D12_RESOURCE_BARRIER {
                Type: kind,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: what,
            });
        }
        if !barriers.is_empty() {
            // SAFETY: 버퍼는 `used`가 붙잡고 있다.
            unsafe { self.commands.ResourceBarrier(&barriers) };
        }
    }

    fn usage(&self) -> Result<DXGI_QUERY_VIDEO_MEMORY_INFO> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: 구조체 하나를 채운다.
        unsafe { self.adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)? };
        Ok(info)
    }

    fn pageable(&self) -> Result<Vec<Option<ID3D12Pageable>>> {
        self.blocks.iter().map(|block| Ok(Some(block.cast()?))).collect()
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

    fn held(&self) -> Result<u64> {
        Ok(self.usage()?.CurrentUsage)
    }

    fn room(&self) -> Result<u64> {
        let usage = self.usage()?;
        Ok(usage.Budget.saturating_sub(usage.CurrentUsage))
    }

    fn buffer(&mut self, bytes: usize) -> Result<Buffer> {
        buffer(&self.device, bytes, D3D12_HEAP_TYPE_DEFAULT)
    }

    fn weights(&mut self, bytes: usize) -> Result<Buffer> {
        let size = bytes.max(1).next_multiple_of(D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT as usize);
        let (resource, start) = match &mut self.block {
            Some((resource, next)) if *next + size <= BLOCK => {
                let start = *next;
                *next += size;
                (resource.clone(), start)
            }
            block => {
                let made = memory(&self.device, size.max(BLOCK), D3D12_HEAP_TYPE_DEFAULT, false)?;
                *block = Some((made.clone(), size));
                self.blocks.push(made.clone());
                (made, 0)
            }
        };
        Ok(Buffer { resource, start, len: bytes, writable: false })
    }

    fn len(&self, buffer: &Buffer) -> usize {
        buffer.len
    }

    fn fill(&mut self, to: &Buffer, at: usize, len: usize, write: &mut dyn FnMut(&mut [u8])) -> Result<()> {
        to.check(at, len)?;
        if len == 0 {
            return Ok(());
        }
        let from = self.staging(0, len)?;
        self.begin()?;
        from.store(len, write)?;
        self.prepare([(to, D3D12_RESOURCE_STATE_COPY_DEST)].into_iter());
        // SAFETY: 두 범위가 버퍼 안에 있다.
        unsafe { self.commands.CopyBufferRegion(&to.resource, (to.start + at) as u64, &from.resource, 0, len as u64) };
        let list = &mut self.lists[self.now];
        list.staging.push(from);
        list.uploaded += len;
        if list.uploaded >= MOST_UPLOAD { self.submit() } else { Ok(()) }
    }

    fn run(
        &mut self,
        shader: Shader,
        work: usize,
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
        if writes.iter().any(|to| !to.writable) {
            return Err("a shader cannot write to weights".into());
        }
        let is_same = |a: &&Buffer, b: &&Buffer| a.resource == b.resource;
        if writes.iter().enumerate().any(|(i, to)| reads.iter().chain(&writes[..i]).any(|from| is_same(to, from))) {
            return Err("a shader cannot write to a buffer it also uses elsewhere".into());
        }
        let work = work.max(LEAST);
        // 넘치게 할 계산은 다음 list에 담는다.
        let list = &self.lists[self.now];
        if self.open && list.runs > 0 && list.work + work > self.most {
            self.submit()?;
        }
        let pipeline = self.pipeline(shader)?;
        self.begin()?;
        let reading = reads.iter().map(|x| (*x, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
        self.prepare(reading.chain(writes.iter().map(|x| (*x, D3D12_RESOURCE_STATE_UNORDERED_ACCESS))));
        // SAFETY: 버퍼는 `used`가 붙잡고 있다. shader가 버퍼 밖을 읽거나 쓰지 않는 것은 숫자를 정하는 쪽이 확인한다.
        unsafe {
            self.commands.SetPipelineState(&pipeline);
            self.commands.SetComputeRoot32BitConstants(0, numbers.len() as u32, numbers.as_ptr().cast(), 0);
            for (i, x) in (1..).zip(reads) {
                self.commands.SetComputeRootShaderResourceView(i, x.address());
            }
            for (i, x) in (1 + READS as u32..).zip(writes) {
                self.commands.SetComputeRootUnorderedAccessView(i, x.address());
            }
            self.commands.Dispatch(groups[0], groups[1], 1);
        }
        let list = &mut self.lists[self.now];
        list.runs += 1;
        list.work += work;
        if list.runs >= MOST || list.work >= self.most { self.submit() } else { Ok(()) }
    }

    fn flush(&mut self) -> Result<()> {
        self.submit()
    }

    fn finish(&mut self) -> Result<()> {
        self.submit()?;
        self.wait(self.last)?;
        self.release();
        self.block = None;
        self.spare.iter_mut().for_each(|spare| spare.retain(|buffer| buffer.len <= MOST_SPARE));
        Ok(())
    }

    fn rest(&mut self) -> Result<()> {
        self.finish()?;
        if !self.resting && !self.blocks.is_empty() {
            // SAFETY: 이 메모리를 쓰는 일은 위에서 모두 끝났다.
            unsafe { self.device.Evict(&self.pageable()?)? };
            self.resting = true;
        }
        Ok(())
    }

    fn wake(&mut self) -> Result<()> {
        if self.resting {
            // SAFETY: 내보낸 것과 같은 메모리다.
            unsafe {
                self.device.MakeResident(&self.pageable()?)?;
                // 장치를 잃었어도 위의 함수는 성공할 수 있다.
                self.device.GetDeviceRemovedReason()?;
            }
            self.resting = false;
        }
        Ok(())
    }

    fn read(&mut self, from: &Buffer, at: usize, to: &mut [u8]) -> Result<()> {
        from.check(at, to.len())?;
        if to.is_empty() {
            return Ok(());
        }
        let back = self.staging(1, to.len())?;
        self.begin()?;
        self.prepare([(from, D3D12_RESOURCE_STATE_COPY_SOURCE)].into_iter());
        // SAFETY: 두 범위가 버퍼 안에 있고, `back`은 아래에서 끝나기를 기다릴 때까지 살아 있다.
        unsafe {
            self.commands.CopyBufferRegion(&back.resource, 0, &from.resource, (from.start + at) as u64, to.len() as u64)
        };
        let kept = (back.resource.clone(), D3D12_RESOURCE_STATE_COPY_DEST);
        self.lists[self.now].used.insert(back.resource.as_raw(), kept);
        self.submit()?;
        self.wait(self.last)?;
        back.load(0, to)?;
        self.spare[1].push(back);
        self.release();
        Ok(())
    }
}

impl Drop for D3d12 {
    fn drop(&mut self) {
        // 맡긴 일이 끝났거나 장치를 잃었으면 GPU가 더 쓰는 것이 없다. 이미 답이 없었으면 다시 기다리지 않는다.
        // SAFETY: 묻기만 한다.
        let lost = |device: &ID3D12Device| unsafe { device.GetDeviceRemovedReason() }.is_err();
        if self.wait(self.last).is_ok() || lost(&self.device) {
            // SAFETY: event를 기다리는 곳이 없다.
            _ = unsafe { CloseHandle(self.event) };
            return;
        }
        // 답이 없는 GPU는 아래의 것을 아직 쓸 수 있으므로 참조를 하나씩 남겨 프로세스가 끝날 때까지 둔다.
        self.lists.drain(..).for_each(std::mem::forget);
        std::mem::forget(self.pipelines.clone());
        std::mem::forget((self.queue.clone(), self.commands.clone(), self.root.clone(), self.fence.clone()));
        std::mem::forget((self.stamps.clone(), self.stamps_read.resource.clone()));
    }
}

/// 크기가 `work`인 list가 `taken`초 걸렸을 때 다음 list의 크기. 지금은 `most`다.
///
/// 늘릴 때는 두 배까지만 늘린다. 계산의 종류에 따라 같은 크기라도 걸리는 시간이 다르기 때문이다.
fn next_size(most: usize, work: usize, taken: f64) -> usize {
    let [short, long] = TAKES;
    if taken > long {
        // 계산 하나가 길면 더 나눌 수 없으므로 하나씩 넘긴다.
        ((work as f64 * long / taken) as usize).clamp(1, most)
    } else if taken < short && work >= most / 2 {
        most.saturating_mul(2)
    } else {
        most
    }
}

impl Buffer {
    fn address(&self) -> u64 {
        // SAFETY: 묻기만 한다.
        (unsafe { self.resource.GetGPUVirtualAddress() }) + self.start as u64
    }

    fn check(&self, at: usize, len: usize) -> Result<()> {
        match at.checked_add(len) {
            Some(end) if end <= self.len => Ok(()),
            _ => Err(format!("{len} bytes at {at} do not fit in a buffer of {}", self.len).into()),
        }
    }

    /// CPU가 쓸 수 있는 버퍼의 앞 `len`바이트를 `write`가 채운다.
    fn store(&self, len: usize, write: &mut dyn FnMut(&mut [u8])) -> Result<()> {
        self.check(0, len)?;
        let mut to = ptr::null_mut();
        // SAFETY: `Map`이 돌려준 주소부터 버퍼의 길이만큼 쓸 수 있고, 아직 아무도 이 버퍼를 쓰지 않는다.
        unsafe {
            self.resource.Map(0, Some(&D3D12_RANGE::default()), Some(&mut to))?;
            write(slice::from_raw_parts_mut(to.cast(), len));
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
        Shader::Norm => include_bytes!("shaders/norm.dxil"),
        Shader::Gate => include_bytes!("shaders/gate.dxil"),
        Shader::Sum => include_bytes!("shaders/sum.dxil"),
        Shader::Heads => include_bytes!("shaders/heads.dxil"),
        Shader::Attend4 => include_bytes!("shaders/attend4.dxil"),
        Shader::Attend1 => include_bytes!("shaders/attend1.dxil"),
        Shader::Taps => include_bytes!("shaders/taps.dxil"),
        Shader::Image => include_bytes!("shaders/image.dxil"),
        Shader::Flip => include_bytes!("shaders/flip.dxil"),
        Shader::Side => include_bytes!("shaders/side.dxil"),
        Shader::Pick => include_bytes!("shaders/pick.dxil"),
        Shader::Best => include_bytes!("shaders/best.dxil"),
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
    let writable = heap == D3D12_HEAP_TYPE_DEFAULT;
    Ok(Buffer { resource: memory(device, len, heap, writable)?, start: 0, len, writable })
}

/// `writable`이면 shader가 쓸 수 있다. 그러면 Windows가 그래픽 메모리에 먼저 남기는 것이 되므로 필요한 것만 그렇게 만든다.
fn memory(device: &ID3D12Device, len: usize, heap: D3D12_HEAP_TYPE, writable: bool) -> Result<ID3D12Resource> {
    let (flags, state) = match heap {
        D3D12_HEAP_TYPE_UPLOAD => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ),
        D3D12_HEAP_TYPE_READBACK => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST),
        _ if writable => (D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON),
        _ => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COMMON),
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
    Ok(resource.ok_or("no buffer")?)
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Once;

    use windows::Win32::Graphics::Direct3D12::{
        D3D12_MESSAGE_SEVERITY_WARNING, D3D12GetDebugInterface, ID3D12Debug, ID3D12InfoQueue,
    };

    use super::{super::Gpu, D3d12, Interface, next_size};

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
    fn lists_shrink_at_once_and_grow_slowly() {
        // 빠르면 두 배까지만 늘리고, 가득 차지 않은 list로는 늘리지 않는다.
        assert_eq!(next_size(1000, 1000, 0.001), 2000);
        assert_eq!(next_size(1000, 400, 0.001), 1000);
        assert_eq!(next_size(1000, 1000, 0.010), 1000);
        // 0.3초가 걸렸으면 한 번에 15 ms에 맞춘다.
        assert_eq!(next_size(1 << 30, 1 << 30, 0.3), ((1u64 << 30) as f64 * 0.05) as usize);
        assert_eq!(next_size(1000, 10, 100.0), 1);
    }

    #[test]
    fn weights_come_back_after_a_rest() {
        let mut gpu = device();
        let weights = gpu.weights(1000).unwrap();
        gpu.upload(&weights, 0, &[7; 1000]).unwrap();
        gpu.rest().unwrap();
        gpu.rest().unwrap();
        let mut out = [0; 1000];
        gpu.read(&weights, 0, &mut out).unwrap();
        assert_eq!(out, [7; 1000]);
        gpu.rest().unwrap();
        gpu.wake().unwrap();
        gpu.read(&weights, 0, &mut out).unwrap();
        assert_eq!((out, gpu.resting), ([7; 1000], false));
        assert_eq!(complaints(&gpu).unwrap_or_default(), Vec::<String>::new());
    }

    #[test]
    fn finished_work_holds_no_memory() {
        let mut gpu = device();
        let buffer = gpu.buffer(20 << 20).unwrap();
        for _ in 0..5 {
            gpu.fill(&buffer, 0, 20 << 20, &mut |space| space.fill(1)).unwrap();
        }
        gpu.flush().unwrap();
        assert!(gpu.lists.iter().any(|list| !list.used.is_empty()));
        gpu.finish().unwrap();
        assert!(gpu.lists.iter().all(|list| list.used.is_empty()));
        // 올리기만 한 list는 담을 양을 바꾸지 않는다.
        for _ in 0..2 * super::LISTS {
            gpu.fill(&buffer, 0, 4, &mut |space| space.fill(2)).unwrap();
            gpu.flush().unwrap();
        }
        assert_eq!(gpu.most, super::START);
        let mut out = [0; 5];
        gpu.read(&buffer, 0, &mut out).unwrap();
        assert_eq!(out, [2, 2, 2, 2, 1]);
    }

    /// Direct3D 12는 한 프로세스에서 어댑터마다 장치를 하나만 만든다. 다른 시험의 장치까지 잃지 않게 새 프로세스에서 실행한다.
    #[test]
    fn a_lost_device_is_an_error() {
        let name = "gpu::d3d12::tests::loses_the_device";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", name])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && text.contains("1 passed"), "{text}");
    }

    /// 장치를 잃으면 오류를 돌려주고, 기다리지 않고 놓는다.
    #[test]
    #[ignore = "a_lost_device_is_an_error runs this in its own process"]
    fn loses_the_device() {
        use windows::Win32::Graphics::Direct3D12::ID3D12Device5;
        let mut gpu = device();
        let buffer = gpu.buffer(16).unwrap();
        gpu.upload(&buffer, 0, &[1; 16]).unwrap();
        // 하나는 쉬는 동안에 장치를 잃는다.
        let mut resting = D3d12::software().unwrap();
        let weights = resting.weights(16).unwrap();
        resting.upload(&weights, 0, &[1; 16]).unwrap();
        resting.rest().unwrap();
        // SAFETY: 이 프로세스의 장치만 잃는다.
        unsafe { gpu.device.cast::<ID3D12Device5>().unwrap().RemoveDevice() };
        assert!(resting.wake().is_err());
        assert!(resting.read(&weights, 0, &mut [0; 16]).is_err());
        drop((resting, weights));
        assert!(gpu.read(&buffer, 0, &mut [0; 16]).is_err());
        assert!(gpu.upload(&buffer, 0, &[1; 16]).and_then(|()| gpu.finish()).is_err());
        let started = std::time::Instant::now();
        drop(gpu);
        assert!(started.elapsed().as_secs() < 2);
        // 버퍼 하나라도 남아 있으면 잃은 장치가 다시 나온다. 모두 놓으면 새 장치가 열린다.
        let works = |gpu: super::Result<D3d12>| gpu.and_then(|mut gpu| gpu.buffer(16)).is_ok();
        assert!(!works(D3d12::software()));
        drop(buffer);
        assert!(works(D3d12::software()));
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

    /// 쉬는 동안에는 운영체제가 가중치를 이 프로그램의 몫으로 세지 않는다. 소프트웨어 장치에서는 볼 수 없다.
    #[test]
    #[ignore = "needs a GPU"]
    fn resting_weights_are_not_held() {
        const SIZE: usize = 256 << 20;
        let adapter = super::adapters().unwrap().into_iter().next().expect("a GPU");
        let mut gpu = D3d12::new(&adapter).unwrap();
        let before = gpu.held().unwrap();
        let weights = gpu.weights(SIZE).unwrap();
        gpu.fill(&weights, 0, 4, &mut |space| space.fill(1)).unwrap();
        gpu.finish().unwrap();
        let held = gpu.held().unwrap();
        gpu.rest().unwrap();
        let resting = gpu.held().unwrap();
        gpu.wake().unwrap();
        let again = gpu.held().unwrap();
        println!("held {before}, with weights {held}, resting {resting}, again {again}");
        assert!(held >= before + SIZE as u64);
        assert!(resting + SIZE as u64 <= held);
        assert!(again >= resting + SIZE as u64);
    }
}
