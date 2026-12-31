//! 말하는 동안의 작은 창처럼, 층 없이 프레임마다 처음부터 그리는 것.

use std::{collections::HashMap, mem::ManuallyDrop};

use verbatim_core::paint::Color;
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
            },
            DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget},
            Dxgi::{
                Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
                DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice1, IDXGIFactory2,
                IDXGISurface, IDXGISwapChain1,
            },
        },
    },
    core::{Interface, Result},
};

use crate::{
    fonts::Fonts,
    gpu::{Gpu, PLAIN, Sheet},
    pen::{Pen, Tools},
};

const CLEAR: Color = Color(0);

/// 창 없이 메모리의 그림에 그리는 것. 시험과 시안에 쓴다.
pub struct Sketch {
    fonts: Fonts,
    tools: Tools,
}

impl Sketch {
    /// `family`는 글꼴의 이름, `density`는 1 dp의 px, `text`는 글자 크기 설정이다.
    pub fn new(gpu: Gpu, family: &str, density: f32, text: f32) -> Result<Self> {
        Ok(Self { fonts: Fonts::new(family, density * text)?, tools: Tools::new(gpu, density)? })
    }

    pub fn fonts(&mut self) -> &mut Fonts {
        &mut self.fonts
    }

    pub fn gpu(&self) -> &Gpu {
        &self.tools.gpu
    }

    /// `background`를 칠하고 그린다. 투명한 색이면 [`Glass`]와 같은 그림이 나온다.
    pub fn draw(&mut self, sheet: &Sheet, background: Color, draw: impl FnOnce(&mut Pen)) -> Result<()> {
        self.fonts.turn();
        Pen::draw(&mut self.tools, &mut self.fonts, &HashMap::new(), &sheet.bitmap, background, |pen| draw(pen))
    }
}

/// 바탕이 투명한 창에 그리는 것. 그리지 않은 곳에는 뒤의 창이 보이고, 가장자리와 그림자는 뒤의 창에 부드럽게 섞인다.
///
/// 창은 부르는 쪽이 `WS_EX_NOREDIRECTIONBITMAP`으로 만든다. 이것이 없으면 투명한 곳이 검게 보인다. 창을 만든 스레드에서만 쓴다.
pub struct Glass {
    window: HWND,
    fonts: Fonts,
    density: f32,
    /// 그래픽 장치를 잃으면 비우고 다음에 그릴 때 새로 만든다.
    pane: Option<Pane>,
}

struct Pane {
    tools: Tools,
    chain: IDXGISwapChain1,
    size: (u32, u32),
    composer: IDCompositionDevice,
    /// 버리면 창에서 그림이 없어진다.
    _target: IDCompositionTarget,
}

impl Glass {
    /// 인자는 [`Sketch::new`]와 같다. 그래픽 장치는 처음 그릴 때 연다.
    pub fn new(window: HWND, family: &str, density: f32, text: f32) -> Result<Self> {
        Ok(Self { window, fonts: Fonts::new(family, density * text)?, density, pane: None })
    }

    pub fn fonts(&mut self) -> &mut Fonts {
        &mut self.fonts
    }

    /// 배율이 다른 모니터로 옮겼거나 글자 크기 설정이 바뀌었다. 이어서 새 크기로 다시 그려야 흐려지지 않는다.
    pub fn rescale(&mut self, density: f32, text: f32) {
        self.fonts.resize(density * text);
        self.density = density;
        if let Some(pane) = &mut self.pane {
            pane.tools.density = density;
        }
    }

    /// 창의 안쪽 크기(px)에 맞춰 그리고 보인다. 다음 수직 동기화까지 기다릴 수 있다. 실패하면 다음에 그릴 때 장치를 새로 연다.
    pub fn draw(&mut self, (width, height): (u32, u32), draw: impl FnOnce(&mut Pen)) -> Result<()> {
        let size = (width.max(1), height.max(1));
        let mut pane = match self.pane.take() {
            Some(pane) => pane,
            None => Pane::new(self.window, size, self.density)?,
        };
        self.fonts.turn();
        pane.draw(&mut self.fonts, size, draw)?;
        self.pane = Some(pane);
        Ok(())
    }
}

impl Pane {
    fn new(window: HWND, size: (u32, u32), density: f32) -> Result<Self> {
        let gpu = Gpu::new()?;
        let kind = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            // 투명한 그림에는 이것만 쓸 수 있다.
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        // SAFETY: 받은 것은 참조를 세는 COM 객체이고, 창은 부르는 쪽이 이 스레드에서 열어 두었다.
        unsafe {
            let device: IDXGIDevice1 = gpu.device.cast()?;
            device.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = device.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForComposition(&device, &kind, None)?;
            let composer: IDCompositionDevice = DCompositionCreateDevice(&device)?;
            let target = composer.CreateTargetForHwnd(window, true)?;
            let visual = composer.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            composer.Commit()?;
            Ok(Self { tools: Tools::new(gpu, density)?, chain, size, composer, _target: target })
        }
    }

    fn draw(&mut self, fonts: &mut Fonts, size: (u32, u32), draw: impl FnOnce(&mut Pen)) -> Result<()> {
        let kind = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: PLAIN,
            dpiY: PLAIN,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        // SAFETY: 받은 것은 참조를 세는 COM 객체다. 버퍼를 가리키는 `target`은 이 함수가 끝날 때 놓으므로, 크기를 바꿀 때 남아
        // 있지 않다.
        unsafe {
            if self.size != size {
                self.chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
                self.size = size;
            }
            let buffer: IDXGISurface = self.chain.GetBuffer(0)?;
            let target = self.tools.gpu.context.CreateBitmapFromDxgiSurface(&buffer, Some(&kind))?;
            Pen::draw(&mut self.tools, fonts, &HashMap::new(), &target, CLEAR, |pen| draw(pen))?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()?;
            self.composer.Commit()
        }
    }
}
