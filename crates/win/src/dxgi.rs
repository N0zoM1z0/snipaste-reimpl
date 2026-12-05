//! Screen capture through DXGI desktop duplication (one output). Used when
//! it measures faster than BitBlt; see `--bench-capture`.

use sp_core::Rect;
use sp_image::{Image, Order};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTPUT_DESC, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

pub struct Duplication {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    dupl: IDXGIOutputDuplication,
    /// Output rectangle in screen coordinates.
    pub rect: Rect,
    staging: Option<ID3D11Texture2D>,
}

impl Duplication {
    /// Duplicates the primary output (adapter 0, output 0).
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let adapter = factory.EnumAdapters1(0)?;
            let output = adapter.EnumOutputs(0)?;
            let desc: DXGI_OUTPUT_DESC = output.GetDesc()?;
            let r = desc.DesktopCoordinates;
            let mut device = None;
            let mut ctx = None;
            D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, None, D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let device = device.unwrap();
            let ctx = ctx.unwrap();
            let output1: IDXGIOutput1 = output.cast()?;
            let dupl = output1.DuplicateOutput(&device)?;
            Ok(Self { device, ctx, dupl, rect: Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top), staging: None })
        }
    }

    /// The current desktop image of this output. A new frame is copied to
    /// the staging texture when the desktop changed; when it did not (the
    /// acquire times out), the staging texture still holds the current image.
    pub fn capture(&mut self, timeout_ms: u32) -> windows::core::Result<Image> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res: Option<IDXGIResource> = None;
            match self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut res) {
                Ok(()) => {
                    let copied = (|| -> windows::core::Result<()> {
                        let tex: ID3D11Texture2D = res.as_ref().unwrap().cast()?;
                        let mut desc = D3D11_TEXTURE2D_DESC::default();
                        tex.GetDesc(&mut desc);
                        if self.staging.is_none() {
                            let sd = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, BindFlags: 0, MiscFlags: 0, ..desc };
                            let mut st = None;
                            self.device.CreateTexture2D(&sd, None, Some(&mut st))?;
                            self.staging = st;
                        }
                        self.ctx.CopyResource(self.staging.as_ref().unwrap(), &tex);
                        Ok(())
                    })();
                    let _ = self.dupl.ReleaseFrame();
                    copied?;
                }
                Err(e) if e.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAIT_TIMEOUT && self.staging.is_some() => {}
                Err(e) => return Err(e),
            }
            let staging = self.staging.as_ref().unwrap();
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            staging.GetDesc(&mut desc);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (w, h) = (desc.Width as usize, desc.Height as usize);
            let mut data = vec![0u8; w * h * 4];
            for y in 0..h {
                let src = std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), w * 4);
                data[y * w * 4..(y + 1) * w * 4].copy_from_slice(src);
            }
            self.ctx.Unmap(staging, 0);
            for px in data.chunks_exact_mut(4) {
                px[3] = 255;
            }
            Ok(Image::from_raw(w as u32, h as u32, Order::Bgra, data).unwrap())
        }
    }
}
