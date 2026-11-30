//! Bounded diagnostics for observed D3D12 raster dimensions.

use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_RD_RENDER_TRACE").is_some_and(|v| v == "1"))
}

fn first(kind: &'static str, fields: [u64; 5]) -> bool {
    static SEEN: Mutex<Vec<(&str, [u64; 5])>> = Mutex::new(Vec::new());
    let Ok(mut seen) = SEEN.try_lock() else {
        return false;
    };
    if seen.len() >= 192 || seen.contains(&(kind, fields)) {
        return false;
    }
    seen.push((kind, fields));
    true
}

fn target(kind: &'static str, resource: &ID3D12Resource, mip: Option<u32>, format: Option<i32>) {
    // SAFETY: the resource is the live target in the binding being reported.
    let desc = unsafe { resource.GetDesc() };
    let format = format.unwrap_or(desc.Format.0);
    let [width, height] = [desc.Width, u64::from(desc.Height)];
    if first(
        kind,
        [
            width,
            height,
            mip.map_or(u64::MAX, u64::from),
            format as u64,
            desc.SampleDesc.Count.into(),
        ],
    ) {
        let extent = mip.map(|m| {
            [
                width.checked_shr(m).unwrap_or(0).max(1),
                height.checked_shr(m).unwrap_or(0).max(1),
            ]
        });
        tracing::info!(
            target: "victory_gpu::rd_render",
            title_frame = crate::frame::current(), kind, width, height, mip = ?mip,
            binding_extent = ?extent, format, samples = desc.SampleDesc.Count,
            "render target binding observed"
        );
    }
}

pub(crate) fn color(resource: &ID3D12Resource, view: Option<&D3D12_RENDER_TARGET_VIEW_DESC>) {
    let mip = view.and_then(|v| unsafe {
        // SAFETY: select the active union member from the dimension.
        match v.ViewDimension {
            D3D12_RTV_DIMENSION_TEXTURE2D => Some(v.Anonymous.Texture2D.MipSlice),
            D3D12_RTV_DIMENSION_TEXTURE2DARRAY => Some(v.Anonymous.Texture2DArray.MipSlice),
            _ => None,
        }
    });
    target("rtv", resource, mip, view.map(|v| v.Format.0));
}

pub(crate) fn depth(resource: &ID3D12Resource, view: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>) {
    let mip = view.and_then(|v| unsafe {
        // SAFETY: select the active union member from the dimension.
        match v.ViewDimension {
            D3D12_DSV_DIMENSION_TEXTURE2D => Some(v.Anonymous.Texture2D.MipSlice),
            D3D12_DSV_DIMENSION_TEXTURE2DARRAY => Some(v.Anonymous.Texture2DArray.MipSlice),
            _ => None,
        }
    });
    target("dsv", resource, mip, view.map(|v| v.Format.0));
}

pub(crate) fn viewports(viewports: &[D3D12_VIEWPORT]) {
    for v in viewports {
        let [x, y, width, height] = [v.TopLeftX, v.TopLeftY, v.Width, v.Height];
        let bits = [x, y, width, height, 0.0].map(|f| u64::from(f.to_bits()));
        if first("viewport", bits) {
            tracing::info!(
                target: "victory_gpu::rd_render",
                title_frame = crate::frame::current(), x, y, width, height,
                "host raster viewport observed"
            );
        }
    }
}
