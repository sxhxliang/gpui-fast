use std::sync::Arc;

use anyhow::{Context, Result};
use gpui::{PlatformInput, PlatformTextSystem};
use windows::Win32::{
    Foundation::{HWND, WPARAM},
    Graphics::DirectWrite::*,
};

use crate::{direct_manipulation::DirectManipulationHandler, fast::frame_schedule::FrameRequest};

pub(crate) fn text_system() -> Result<Arc<dyn PlatformTextSystem>> {
    #[cfg(target_vendor = "win7")]
    return Ok(Arc::new(gpui_wgpu::CosmicTextSystem::new("Segoe UI")));

    #[cfg(not(target_vendor = "win7"))]
    return Ok(Arc::new(
        crate::direct_write::DirectWriteTextSystem::new()
            .context("Error creating DirectWriteTextSystem")?,
    ));
}

pub(crate) fn disable_direct_composition() -> bool {
    cfg!(target_vendor = "win7")
        || std::env::var("GPUI_DISABLE_DIRECT_COMPOSITION")
            .is_ok_and(|value| value == "true" || value == "1")
}

pub(crate) fn rendering_params() -> IDWriteRenderingParams {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        factory.CreateRenderingParams().unwrap()
    }
}

pub(crate) struct OptionalDirectManipulation(Option<DirectManipulationHandler>);

impl OptionalDirectManipulation {
    pub(crate) fn new(hwnd: HWND, scale_factor: f32, request: Arc<FrameRequest>) -> Result<Self> {
        if cfg!(target_vendor = "win7") {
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

pub(crate) fn grayscale_contrast(params: &IDWriteRenderingParams) -> f32 {
    use windows::core::Interface;
    params
        .cast::<IDWriteRenderingParams1>()
        .map_or(0.0, |params| unsafe {
            params.GetGrayscaleEnhancedContrast()
        })
}
