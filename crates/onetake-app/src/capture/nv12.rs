//! D3D11 video processing keeps scaling and color conversion on the GPU.
//! Only the smaller NV12 surface crosses into CPU memory.
use std::mem::ManuallyDrop;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
    },
    core::{Interface, Result},
};

pub(super) struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    formats: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    target: ID3D11Texture2D,
    output: ID3D11VideoProcessorOutputView,
    staging: ID3D11Texture2D,
    w: usize,
    h: usize,
}

impl Converter {
    pub fn new(
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        input: (usize, usize),
        output: (usize, usize),
        area: (usize, usize),
    ) -> Result<Self> {
        let video: ID3D11VideoDevice = device.cast()?;
        let context: ID3D11VideoContext1 = ctx.cast()?;
        let rate = DXGI_RATIONAL {
            Numerator: 30,
            Denominator: 1,
        };
        let (w, h) = output;
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            OutputFrameRate: rate,
            InputWidth: input.0 as u32,
            InputHeight: input.1 as u32,
            OutputWidth: w as u32,
            OutputHeight: h as u32,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let left = ((w - area.0) / 2) as i32;
        let top = ((h - area.1) / 2) as i32;
        let dest = RECT {
            left,
            top,
            right: left + area.0 as i32,
            bottom: top + area.1 as i32,
        };
        unsafe {
            let formats = video.CreateVideoProcessorEnumerator(&desc)?;
            let processor = video.CreateVideoProcessor(&formats, 0)?;
            context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dest));
            context.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            context.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: w as u32,
                Height: h as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut tex = None;
            device.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let target = tex.unwrap();
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let mut view = None;
            video.CreateVideoProcessorOutputView(
                &target,
                &formats,
                &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                },
                Some(&mut view),
            )?;
            Ok(Self {
                device: video,
                context,
                formats,
                processor,
                target,
                output: view.unwrap(),
                staging: staging.unwrap(),
                w,
                h,
            })
        }
    }
    pub fn read(
        &self,
        ctx: &ID3D11DeviceContext,
        src: &ID3D11Texture2D,
        bytes: &mut Vec<u8>,
    ) -> Result<()> {
        unsafe {
            let mut view = None;
            self.device.CreateVideoProcessorInputView(
                src,
                &self.formats,
                &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                },
                Some(&mut view),
            )?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(view),
                ..Default::default()
            };
            let result = self.context.VideoProcessorBlt(
                &self.processor,
                &self.output,
                0,
                std::slice::from_ref(&stream),
            );
            // windows-rs represents this COM interface field as ManuallyDrop.
            ManuallyDrop::drop(&mut stream.pInputSurface);
            result?;
            ctx.CopyResource(&self.staging, &self.target);
            bytes.resize(self.w * self.h * 3 / 2, 0);
            let mut map = Default::default();
            ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            if map.pData.is_null() || (map.RowPitch as usize) < self.w {
                ctx.Unmap(&self.staging, 0);
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
            // NV12 stores h rows of Y followed by h/2 rows of interleaved UV with the same pitch.
            for (y, row) in bytes.chunks_exact_mut(self.w).enumerate() {
                let source = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                row.copy_from_slice(std::slice::from_raw_parts(source, self.w));
            }
            ctx.Unmap(&self.staging, 0);
            Ok(())
        }
    }
}
