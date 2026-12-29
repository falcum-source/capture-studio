//! Shared Direct3D software device for synthetic pixel checks.
use super::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

pub(super) unsafe fn warp() -> Result<ID3D11Device> {
    let mut device = None;
    D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_WARP,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )?;
    Ok(device.ok_or(E_FAIL)?)
}

pub(super) unsafe fn texture(
    device: &ID3D11Device,
    desc: D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11Texture2D> {
    let mut tex = None;
    device.CreateTexture2D(&desc, None, Some(&mut tex))?;
    Ok(tex.ok_or(E_FAIL)?)
}
