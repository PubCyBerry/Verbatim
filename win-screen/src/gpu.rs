//! 그리는 장치와 그릴 곳.

use std::{mem::ManuallyDrop, path::Path};

use windows::{
    Win32::{
        Foundation::{GENERIC_WRITE, HMODULE},
        Graphics::{
            Direct2D::{
                Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_OPTIONS, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ,
                D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_MAP_OPTIONS_READ, D2D1CreateFactory, ID2D1Bitmap1,
                ID2D1DeviceContext, ID2D1Factory1,
            },
            Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device},
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
            Imaging::{
                CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
                WICBitmapEncoderNoCache,
            },
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{HSTRING, Interface, Result},
};

/// Direct2D의 단위를 px과 같게 하는 dpi. 화면이 이미 배율을 곱한 자리를 준다.
pub(crate) const PLAIN: f32 = 96.0;

/// 그리는 장치. 만든 스레드에서만 쓴다.
pub struct Gpu {
    pub(crate) device: IDXGIDevice,
    pub(crate) factory: ID2D1Factory1,
    pub(crate) context: ID2D1DeviceContext,
    /// 그리는 도중에 모양을 따로 그릴 때 쓴다.
    pub(crate) aside: ID2D1DeviceContext,
}

/// 메모리에 있는 그림. 창 없이 그릴 때 쓴다.
pub struct Sheet {
    pub(crate) bitmap: ID2D1Bitmap1,
    size: D2D_SIZE_U,
}

impl Gpu {
    /// 그래픽 카드를 쓰고, 쓸 수 없으면 CPU로 그린다.
    pub fn new() -> Result<Self> {
        Self::open(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Self::software())
    }

    /// 어느 PC에서나 같은 그림이 나오게 CPU로만 그린다.
    pub fn software() -> Result<Self> {
        Self::open(D3D_DRIVER_TYPE_WARP)
    }

    fn open(kind: D3D_DRIVER_TYPE) -> Result<Self> {
        let mut device: Option<ID3D11Device> = None;
        // SAFETY: 받은 것은 모두 참조를 세는 COM 객체이고, 결과를 적을 자리는 부르는 동안 살아 있다.
        unsafe {
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let version = D3D11_SDK_VERSION;
            D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, version, Some(&mut device), None, None)?;
            let device: IDXGIDevice = device.expect("the call succeeded").cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let painter = factory.CreateDevice(&device)?;
            let context = painter.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let aside = painter.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            context.SetDpi(PLAIN, PLAIN);
            aside.SetDpi(PLAIN, PLAIN);
            Ok(Self { device, factory, context, aside })
        }
    }

    pub fn sheet(&self, width: u32, height: u32) -> Result<Sheet> {
        let size = D2D_SIZE_U { width, height };
        Ok(Sheet { bitmap: self.bitmap(size, D2D1_BITMAP_OPTIONS_TARGET)?, size })
    }

    fn bitmap(&self, size: D2D_SIZE_U, options: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
        let kind = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: PLAIN,
            dpiY: PLAIN,
            bitmapOptions: options,
            colorContext: ManuallyDrop::new(None),
        };
        // SAFETY: 처음 내용을 주지 않으므로 읽을 메모리가 없다.
        unsafe { self.context.CreateBitmap(size, None, 0, &kind) }
    }

    /// 그림의 점들. 위에서부터 한 줄씩, 점마다 파랑, 초록, 빨강, 불투명도의 차례다. 색에는 불투명도를 곱하지 않았다.
    pub fn read(&self, sheet: &Sheet) -> Result<Vec<u8>> {
        let copy = self.bitmap(sheet.size, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
        let (row, rows) = (sheet.size.width as usize * 4, sheet.size.height as usize);
        let mut out = Vec::with_capacity(row * rows);
        // SAFETY: `Map`이 준 주소는 `Unmap`할 때까지 `pitch` 바이트씩 `rows`줄을 읽을 수 있다.
        unsafe {
            copy.CopyFromBitmap(None, &sheet.bitmap, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            for y in 0..rows {
                out.extend_from_slice(std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), row));
            }
            copy.Unmap()?;
        }
        for point in out.as_chunks_mut::<4>().0 {
            let alpha = u32::from(point[3]);
            if (1..255).contains(&alpha) {
                point[..3].iter_mut().for_each(|part| *part = (u32::from(*part) * 255 / alpha).min(255) as u8);
            }
        }
        Ok(out)
    }

    /// 그림을 PNG로 저장한다. 부르는 스레드에서 COM을 열어 두어야 한다.
    pub fn save(&self, sheet: &Sheet, path: &Path) -> Result<()> {
        let pixels = self.read(sheet)?;
        // SAFETY: 받은 것은 참조를 세는 COM 객체이고, 넘긴 값은 부르는 동안 살아 있다.
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.expect("the call succeeded");
            frame.Initialize(None)?;
            frame.SetSize(sheet.size.width, sheet.size.height)?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            frame.WritePixels(sheet.size.height, sheet.size.width * 4, &pixels)?;
            frame.Commit()?;
            encoder.Commit()
        }
    }
}
