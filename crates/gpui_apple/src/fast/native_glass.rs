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
        let previous_shows_native_views = mem::replace(&mut self.shows_native_views, false);
        let previous_missed_present = self.fast_missed_present();
        self.draw(scene);
        crate::fast::missed_present::merge_prior(
            &self.fast_missed_present,
            previous_missed_present,
        );
        self.shows_native_views = previous_shows_native_views;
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
    fn foreground_drawing_restores_background_layer_and_opacity() -> Result<()> {
        let mut renderer = MetalRenderer::new(Default::default(), false, false)?;
        renderer.update_drawable_size(size(DevicePixels(64), DevicePixels(64)));
        let background_layer = renderer
            .layer()
            .context("missing background layer")?
            .retain();

        let foreground_layer = renderer.new_foreground_layer();
        foreground_layer.setDrawableSize(CGSize::new(64., 64.));
        renderer.draw_foreground(&Scene::default(), &foreground_layer);

        assert!(ptr::eq(
            renderer
                .layer()
                .context("missing restored background layer")?,
            &*background_layer,
        ));
        assert!(renderer.opaque);
        assert!(!renderer.shows_native_views);
        renderer.draw(&Scene::default());
        Ok(())
    }
}
