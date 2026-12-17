struct Capture(Direct3D11CaptureFramePool, GraphicsCaptureSession);
impl Capture {
    fn start(device: &IDirect3DDevice, item: GraphicsCaptureItem) -> Result<Self> {
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            item.Size()?,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        session.SetIsCursorCaptureEnabled(false)?;
        session.StartCapture()?;
        Ok(Self(pool, session))
    }
    fn next(&self) -> Result<Direct3D11CaptureFrame> {
        let start = Instant::now();
        loop {
            pump_messages();
            if let Ok(frame) = self.0.TryGetNextFrame() {
                if frame.as_raw() != std::ptr::null_mut() {
                    return Ok(frame);
                }
            }
            if start.elapsed() > Duration::from_secs(3) {
                return Err(windows::core::Error::new(E_FAIL, "No capture frame"));
            }
            sleep(Duration::from_millis(1));
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.1.Close();
        let _ = self.0.Close();
    }
}
fn texture(
    d: &ID3D11Device,
    width: u32,
    height: u32,
    bind: D3D11_BIND_FLAG,
) -> Result<ID3D11Texture2D> {
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BindFlags: bind.0 as u32,
        ..Default::default()
    };
    if bind.0 == 0 {
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    }
    let mut t = None;
    unsafe {
        d.CreateTexture2D(&desc, None, Some(&mut t))?;
    }
    Ok(t.unwrap())
}
fn surface(f: &Direct3D11CaptureFrame) -> Result<ID3D11Texture2D> {
    unsafe {
        f.Surface()?
            .cast::<IDirect3DDxgiInterfaceAccess>()?
            .GetInterface()
    }
}
// Only one monitor pixel is read back. The video always uses a dedicated test window.
fn sample(c: &Capture, ctx: &ID3D11DeviceContext, staging: &ID3D11Texture2D) -> Result<u8> {
    let frame = c.next()?;
    unsafe {
        let area = D3D11_BOX {
            left: 300,
            top: 150,
            right: 301,
            bottom: 151,
            front: 0,
            back: 1,
        };
        ctx.CopySubresourceRegion(staging, 0, 0, 0, 0, &surface(&frame)?, 0, Some(&area));
        let mut map = Default::default();
        ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let value = *(map.pData as *const u8);
        ctx.Unmap(staging, 0);
        Ok(value)
    }
}

