use egui_directx11::{Renderer, RendererOutput};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::Result,
};

pub struct Graphics {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    renderer: Renderer,
    size: (u32, u32),
    view: Option<ID3D11RenderTargetView>,
}
impl Graphics {
    pub fn new(hwnd: HWND) -> Result<Self> {
        // The caller owns the window until the swap chain has been dropped.
        unsafe {
            let (mut device, mut context) = (None, None);
            for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                let result = D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                );
                if result.is_ok() {
                    break;
                }
                if driver == D3D_DRIVER_TYPE_WARP {
                    result?
                }
            }
            let device = device.unwrap();
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            let renderer = Renderer::new(&device)?;
            Ok(Self {
                device,
                context: context.unwrap(),
                swap,
                renderer,
                size: (0, 0),
                view: None,
            })
        }
    }
    pub fn paint(
        &mut self,
        size: (u32, u32),
        ctx: &egui::Context,
        out: RendererOutput,
    ) -> Result<()> {
        unsafe {
            if self.size != size {
                self.context.ClearState();
                self.view = None;
                self.swap.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                let buffer: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                self.device
                    .CreateRenderTargetView(&buffer, None, Some(&mut self.view))?;
                self.size = size;
            }
            let view = self.view.as_ref().unwrap();
            self.context
                .ClearRenderTargetView(view, &[0.04, 0.06, 0.09, 1.]);
            self.renderer.render(&self.context, view, ctx, out)?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}
