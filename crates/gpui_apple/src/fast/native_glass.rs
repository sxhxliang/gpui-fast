//! Transparent foreground passes sharing the window renderer's atlas and queue.

use std::mem;

use gpui::Scene;
use objc2::{Message, rc::Retained};
use objc2_quartz_core::CAMetalLayer;

use crate::metal_renderer::MetalRenderer;

impl MetalRenderer {
    /// Create a transparent surface sharing this renderer's device and atlas.
    pub fn new_foreground_layer(&self) -> Retained<CAMetalLayer> {
        let layer = CAMetalLayer::new();
        Self::configure_layer(&layer, &self.device, true, false);
        if let Some(background) = self.layer.as_ref() {
            layer.setColorspace(background.colorspace().as_deref());
        }
        layer
    }

    /// Draw into a transparent foreground with this renderer's atlas and queue.
    pub fn draw_foreground(&mut self, scene: &Scene, layer: &CAMetalLayer) {
        layer.setPresentsWithTransaction(self.presents_with_transaction());
        let previous_layer = self.layer.replace(layer.retain());
        let previous_opaque = mem::replace(&mut self.opaque, false);
        let previous_native_views = mem::replace(&mut self.shows_native_views, false);
        let background_missed = self.fast_missed_present();
        self.draw(scene);
        if background_missed && let Some(background) = previous_layer.as_ref() {
            crate::fast::missed_present::no_drawable(&self.fast_missed_present, background);
        }
        self.shows_native_views = previous_native_views;
        self.opaque = previous_opaque;
        self.layer = previous_layer;
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use anyhow::{Context as _, Result};
    use gpui::{DevicePixels, Scene, size};
    use objc2::Message;
    use objc2_core_foundation::CGSize;

    use crate::metal_renderer::MetalRenderer;

    #[test]
    fn foreground_drawing_restores_the_background_layer() -> Result<()> {
        let mut renderer = MetalRenderer::new(Default::default(), false, false)?;
        renderer.update_drawable_size(size(DevicePixels(64), DevicePixels(64)));
        let background = renderer
            .layer()
            .context("missing background layer")?
            .retain();
        let foreground = renderer.new_foreground_layer();
        foreground.setDrawableSize(CGSize::new(64., 64.));
        renderer.draw_foreground(&Scene::default(), &foreground);
        assert!(ptr::eq(
            renderer
                .layer()
                .context("missing restored background layer")?,
            &*background,
        ));
        Ok(())
    }
}
