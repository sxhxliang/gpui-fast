//! Transparent foreground passes sharing the window renderer's atlas and queue.

use std::mem;

use gpui::Scene;
use objc2::{Message, rc::Retained};
use objc2_quartz_core::CAMetalLayer;

use crate::metal_renderer::{DisplayLinkMode, MetalRenderer};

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
        // Display-link drawables belong to the background. The foreground
        // acquires its own drawable without consuming that pending frame.
        let previous_display_link_mode =
            mem::replace(&mut self.display_link_mode, DisplayLinkMode::Detached);
        self.draw(scene);
        self.display_link_mode = previous_display_link_mode;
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
    fn foreground_drawing_preserves_background_display_link_drawable() -> Result<()> {
        let mut renderer = MetalRenderer::new(Default::default(), false, false)?;
        renderer.update_drawable_size(size(DevicePixels(64), DevicePixels(64)));
        let background_layer = renderer
            .layer()
            .context("missing background layer")?
            .retain();
        let drawable = background_layer
            .nextDrawable()
            .context("background layer must supply a drawable")?;
        renderer.set_display_link_attached(true);
        renderer.set_frame_drawable(Some(drawable.clone()));

        let foreground_layer = renderer.new_foreground_layer();
        foreground_layer.setDrawableSize(CGSize::new(64., 64.));
        renderer.draw_foreground(&Scene::default(), &foreground_layer);

        let remaining = renderer
            .set_frame_drawable(None)
            .context("foreground drawing consumed the background drawable")?;
        assert!(ptr::eq(&*remaining, &*drawable));
        assert!(ptr::eq(
            renderer
                .layer()
                .context("missing restored background layer")?,
            &*background_layer,
        ));
        renderer.set_frame_drawable(Some(remaining));
        renderer.draw(&Scene::default());
        assert!(renderer.set_frame_drawable(None).is_none());
        Ok(())
    }
}
