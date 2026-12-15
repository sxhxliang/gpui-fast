use std::sync::Arc;

#[cfg(not(all(feature = "win7", target_vendor = "win7")))]
use anyhow::Context;
use anyhow::Result;
use gpui::{PlatformInput, PlatformTextSystem};
use windows::{
    Win32::{
        Foundation::{HWND, WPARAM},
        Graphics::DirectWrite::{
            DWRITE_FACTORY_TYPE_SHARED, DWRITE_PIXEL_GEOMETRY_BGR, DWriteCreateFactory,
            IDWriteFactory, IDWriteRenderingParams1,
        },
    },
    core::Interface,
};

use crate::{
    direct_manipulation::DirectManipulationHandler, direct_write::FontRenderingParams,
    fast::frame_schedule::FrameRequest,
};

pub(crate) fn text_system() -> Result<Arc<dyn PlatformTextSystem>> {
    #[cfg(all(feature = "win7", target_vendor = "win7"))]
    return Ok(Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new(
        "Segoe UI",
    )));

    #[cfg(not(all(feature = "win7", target_vendor = "win7")))]
    return Ok(Arc::new(
        crate::direct_write::DirectWriteTextSystem::new()
            .context("Error creating DirectWriteTextSystem")?,
    ));
}

pub(crate) fn disable_direct_composition() -> bool {
    cfg!(all(feature = "win7", target_vendor = "win7"))
        || std::env::var("GPUI_DISABLE_DIRECT_COMPOSITION")
            .is_ok_and(|value| value == "true" || value == "1")
}

pub(crate) fn font_rendering_params() -> FontRenderingParams {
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
        FontRenderingParams {
            gamma_ratios: gpui::get_gamma_correction_ratios(params.GetGamma()),
            grayscale_enhanced_contrast,
            #[cfg(feature = "d3d11")]
            subpixel_enhanced_contrast: params.GetEnhancedContrast(),
            #[cfg(feature = "d3d11")]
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
