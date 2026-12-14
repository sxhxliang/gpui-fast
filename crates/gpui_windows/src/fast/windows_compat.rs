use std::sync::Arc;

use anyhow::{Context, Result};
use gpui::{PlatformInput, PlatformTextSystem};
use windows::Win32::{
    Foundation::{HWND, WPARAM},
    Graphics::{Direct3D11::ID3D11Device, DirectWrite::*, Dxgi::*},
};

#[cfg(all(feature = "win7", target_vendor = "win7"))]
pub(crate) type DxgiFactory = IDXGIFactory2;
#[cfg(not(all(feature = "win7", target_vendor = "win7")))]
pub(crate) type DxgiFactory = IDXGIFactory6;

use crate::{
    direct_manipulation::DirectManipulationHandler,
    directx_renderer::{DISABLE_DIRECT_COMPOSITION, FontInfo},
    fast::frame_schedule::FrameRequest,
};

pub(crate) fn text_system() -> Result<Arc<dyn PlatformTextSystem>> {
    #[cfg(all(feature = "win7", target_vendor = "win7"))]
    return Ok(Arc::new(gpui_wgpu::CosmicTextSystem::new("Segoe UI")));

    #[cfg(not(all(feature = "win7", target_vendor = "win7")))]
    return Ok(Arc::new(
        crate::direct_write::DirectWriteTextSystem::new()
            .context("Error creating DirectWriteTextSystem")?,
    ));
}

pub(crate) fn disable_direct_composition() -> bool {
    cfg!(all(feature = "win7", target_vendor = "win7"))
        || std::env::var(DISABLE_DIRECT_COMPOSITION)
            .is_ok_and(|value| value == "true" || value == "1")
}

pub(crate) fn create_dxgi_factory(flags: DXGI_CREATE_FACTORY_FLAGS) -> Result<DxgiFactory> {
    #[cfg(all(feature = "win7", target_vendor = "win7"))]
    {
        let _ = flags;
        // Windows 7 SP1 with the Platform Update exposes IDXGIFactory2 but not CreateDXGIFactory2.
        use windows::core::Interface;
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
        Ok(factory
            .cast()
            .context("Windows 7 requires the Platform Update (KB2670838)")?)
    }
    #[cfg(not(all(feature = "win7", target_vendor = "win7")))]
    {
        Ok(unsafe { CreateDXGIFactory2(flags)? })
    }
}

pub(crate) fn create_window_swap_chain(
    factory: &DxgiFactory,
    device: &ID3D11Device,
    hwnd: HWND,
    mut desc: DXGI_SWAP_CHAIN_DESC1,
) -> Result<IDXGISwapChain1> {
    if cfg!(all(feature = "win7", target_vendor = "win7")) {
        desc.Scaling = DXGI_SCALING_STRETCH;
        desc.SwapEffect = DXGI_SWAP_EFFECT_DISCARD;
        desc.BufferCount = 1;
    }
    Ok(unsafe { factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None)? })
}

pub(crate) fn font_rendering_info() -> FontInfo {
    use windows::core::Interface;
    let params = unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        factory.CreateRenderingParams().unwrap()
    };
    let grayscale_enhanced_contrast = params
        .cast::<IDWriteRenderingParams1>()
        .map_or(0.0, |params| unsafe {
            params.GetGrayscaleEnhancedContrast()
        });
    unsafe {
        FontInfo {
            gamma_ratios: gpui::get_gamma_correction_ratios(params.GetGamma()),
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast: params.GetEnhancedContrast(),
            is_bgr: params.GetPixelGeometry() == DWRITE_PIXEL_GEOMETRY_BGR,
        }
    }
}

pub(crate) struct OptionalDirectManipulation(Option<DirectManipulationHandler>);

impl OptionalDirectManipulation {
    pub(crate) fn new(hwnd: HWND, scale_factor: f32, request: Arc<FrameRequest>) -> Result<Self> {
        if cfg!(all(feature = "win7", target_vendor = "win7")) {
            return Ok(Self(None));
        }
        Ok(Self(Some(DirectManipulationHandler::new(
            hwnd,
            scale_factor,
            request,
        )?)))
    }

    pub(crate) fn set_scale_factor(&self, scale_factor: f32) {
        if let Some(handler) = &self.0 {
            handler.set_scale_factor(scale_factor);
        }
    }

    pub(crate) fn on_pointer_hit_test(&self, wparam: WPARAM) {
        if let Some(handler) = &self.0 {
            handler.on_pointer_hit_test(wparam);
        }
    }

    pub(crate) fn update(&self) {
        if let Some(handler) = &self.0 {
            handler.update();
        }
    }

    pub(crate) fn drain_events(&self) -> Vec<PlatformInput> {
        self.0
            .as_ref()
            .map_or_else(Vec::new, DirectManipulationHandler::drain_events)
    }
}

type GraphicsAdapter = (
    IDXGIAdapter1,
    ID3D11Device,
    windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL,
);

pub(crate) fn get_graphics_adapter(
    factory: &DxgiFactory,
    debug_layer: bool,
) -> Result<GraphicsAdapter> {
    let hardware = crate::directx_devices::get_adapter(factory, debug_layer);
    #[cfg(all(feature = "win7", target_vendor = "win7"))]
    return hardware.or_else(|err| {
        log::warn!("Direct3D hardware adapter unavailable: {err:#}. Trying WARP.");
        create_software_device()
    });
    #[cfg(not(all(feature = "win7", target_vendor = "win7")))]
    return hardware;
}

#[cfg(all(feature = "win7", target_vendor = "win7"))]
fn create_software_device() -> Result<GraphicsAdapter> {
    use windows::{
        Win32::{
            Foundation::HMODULE,
            Graphics::{
                Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0},
                Direct3D11::{
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
                },
            },
        },
        core::Interface,
    };
    let mut device = None;
    let mut context = None;
    let mut level = D3D_FEATURE_LEVEL_11_0;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )
        .context("Creating a Windows 7 Direct3D WARP device")?;
        let device = device.context("Direct3D did not return a WARP device")?;
        let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?.cast()?;
        Ok((
            adapter,
            device,
            context.context("Direct3D did not return a device context")?,
            level,
        ))
    }
}

#[inline]
pub(crate) fn check_debug_layer_available() -> bool {
    #[cfg(all(debug_assertions, not(all(feature = "win7", target_vendor = "win7"))))]
    {
        use gpui_util::ResultExt;
        use windows::Win32::Graphics::Dxgi::{DXGIGetDebugInterface1, IDXGIInfoQueue};

        unsafe { DXGIGetDebugInterface1::<IDXGIInfoQueue>(0) }
            .log_err()
            .is_some()
    }
    #[cfg(any(not(debug_assertions), all(feature = "win7", target_vendor = "win7")))]
    {
        false
    }
}

pub(crate) fn resize_buffer_count(default: usize) -> u32 {
    if cfg!(all(feature = "win7", target_vendor = "win7")) {
        0
    } else {
        default as u32
    }
}
