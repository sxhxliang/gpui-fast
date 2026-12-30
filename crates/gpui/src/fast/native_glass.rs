//! Native AppKit material between GPUI's background and transparent controls.
//! The operation log retains every boundary so cached painting preserves it.

use std::hash::Hasher;
use std::time::Duration;

use crate::{
    Bounds, MonochromeSprite, PaintOperation, Pixels, Point, Primitive, ScaledPixels, Scene,
    SpriteAnimation, SpriteAnimationId, Window,
};

/// A native material inserted between the background and foreground surfaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeGlass {
    /// Pane bounds in logical window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Pane corner radius in logical pixels.
    pub radius: Pixels,
    /// Pane opacity, synchronized with foreground presence animations.
    pub opacity: f32,
    /// Whether to use the dark material appearance.
    pub dark: bool,
}

/// The scale at paint time lets retained scroll content move logical bounds
/// by a translation expressed in device pixels.
#[derive(Clone, Copy)]
pub(crate) struct GlassPaint {
    glass: NativeGlass,
    scale: f32,
}

impl GlassPaint {
    pub(crate) fn translated(mut self, delta: Point<ScaledPixels>) -> Self {
        self.glass.bounds.origin.x += Pixels(delta.x.0 / self.scale);
        self.glass.bounds.origin.y += Pixels(delta.y.0 / self.scale);
        self
    }

    pub(crate) fn hash(&self, hasher: &mut impl Hasher) {
        hasher.write_u8(4);
        for value in [
            self.glass.bounds.origin.x.0,
            self.glass.bounds.origin.y.0,
            self.glass.bounds.size.width.0,
            self.glass.bounds.size.height.0,
            self.glass.radius.0,
            self.glass.opacity,
            self.scale,
        ] {
            hasher.write_u32(value.to_bits());
        }
        hasher.write_u8(u8::from(self.glass.dark));
    }
}

impl Scene {
    /// Start a transparent foreground above this native material. Subsequent
    /// painting, including cached controls and deferred menus, stays above it.
    pub fn begin_native_glass(&mut self, glass: NativeGlass) {
        begin(self, GlassPaint { glass, scale: 1. });
    }
}

pub(crate) fn begin(scene: &mut Scene, paint: GlassPaint) {
    if let Some(foreground) = scene.native_foreground.as_mut() {
        begin(foreground, paint);
    } else {
        let mut foreground = Scene::default();
        let mut layers = Vec::new();
        for operation in &scene.paint_operations {
            match operation {
                PaintOperation::StartLayer(bounds) => layers.push(*bounds),
                PaintOperation::EndLayer => {
                    layers.pop();
                }
                _ => {}
            }
        }
        // Flush any open background layers before handing subsequent pops to
        // the foreground surface, so primitives painted before the glass
        // boundary land in the background scene and `layer_stack` stays empty.
        scene.layer_stack.clear();
        while let Some(layer) = scene.pending_layers.pop_front() {
            scene.insert_layer(layer);
        }
        for bounds in layers {
            foreground.push_layer(bounds);
        }
        crate::fast::rounded_clip::inherit_native_glass_clips(scene, &mut foreground);
        scene.native_glass = Some(paint.glass);
        scene.native_foreground = Some(Box::new(foreground));
    }
    scene
        .paint_operations
        .push(PaintOperation::FastNativeGlass(paint));
}

impl Window {
    /// Insert native glass above painting so far. Call during paint, before
    /// the pane's controls. Platforms without native glass keep one surface.
    pub fn paint_native_glass(&mut self, glass: NativeGlass) {
        self.invalidator.debug_assert_paint();
        #[cfg(target_os = "macos")]
        {
            let scale = self.scale_factor();
            begin(&mut self.next_frame.scene, GlassPaint { glass, scale });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = glass;
    }
}

pub(crate) fn clear(scene: &mut Scene) {
    scene.native_glass = None;
    scene.native_foreground = None;
}

// Popup operations are copied to a separate native window at presentation.
// Track their band in each foreground's own operation coordinates so the
// window can omit those primitives even when replaying cached painting.
fn paint_foreground(scene: &mut Scene) -> Option<&mut Scene> {
    let foreground = scene.native_foreground.as_deref_mut()?;
    let band = scene.fast_popups.band_at(scene.paint_operations.len());
    let index = foreground.len();
    foreground.fast_popups.operations.switch_to(index, band);
    Some(foreground)
}

pub(crate) fn push_layer(scene: &mut Scene, bounds: Bounds<ScaledPixels>) -> bool {
    let Some(foreground) = paint_foreground(scene) else {
        return false;
    };
    foreground.push_layer(bounds);
    scene
        .paint_operations
        .push(PaintOperation::StartLayer(bounds));
    true
}

pub(crate) fn pop_layer(scene: &mut Scene) {
    if let Some(foreground) = scene.native_foreground.as_mut() {
        foreground.pop_layer();
    } else {
        scene.layer_stack.pop();
    }
}

pub(crate) fn insert_primitive(scene: &mut Scene, primitive: &Primitive) -> bool {
    let Some(foreground) = paint_foreground(scene) else {
        return false;
    };
    foreground.insert_primitive(primitive.clone());
    scene
        .paint_operations
        .push(PaintOperation::Primitive(primitive.clone()));
    true
}

pub(crate) fn insert_animated_sprite(
    scene: &mut Scene,
    mut sprite: MonochromeSprite,
    mut animation: SpriteAnimation,
) -> bool {
    let Some(foreground) = paint_foreground(scene) else {
        return false;
    };
    foreground.insert_animated_sprite(sprite, animation);
    sprite.animation = SpriteAnimationId(scene.animations.len() as u32);
    animation.sprite_index = usize::MAX;
    scene.animations.push(animation);
    scene
        .paint_operations
        .push(PaintOperation::Primitive(Primitive::MonochromeSprite(
            sprite,
        )));
    true
}

pub(crate) fn animation_frame_interval(
    scene: &Scene,
    interval: Option<Duration>,
) -> Option<Duration> {
    let foreground = scene
        .native_foreground
        .as_deref()
        .and_then(Scene::animation_frame_interval);
    match (interval, foreground) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

pub(crate) fn advance_animations(scene: &mut Scene, elapsed: Duration) {
    if let Some(foreground) = scene.native_foreground.as_mut() {
        foreground.advance_animations(elapsed);
    }
}

pub(crate) fn finish_foreground(scene: &mut Scene) {
    if let Some(foreground) = scene.native_foreground.as_mut() {
        // Scroll-layer tiles are recorded on the window's root scene. Every
        // foreground drawing those tiles needs the same renderer metadata.
        for frame in &scene.layers.frames {
            if !foreground
                .layers
                .frames
                .iter()
                .any(|own| own.key == frame.key)
            {
                foreground.layers.frames.push(frame.clone());
            }
        }
        foreground.finish();
    }
}
