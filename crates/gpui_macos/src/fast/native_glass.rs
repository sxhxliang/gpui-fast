//! A pass-through AppKit material between two GPUI Metal surfaces.
//! Both surfaces belong to the original window; input/IME stay on GPUIView.

use gpui::{NativeGlass, Scene};
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyClass,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAutoresizingMaskOptions, NSGlassEffectView, NSGlassEffectViewStyle, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindowOrderingMode,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CAMetalLayer, CATransaction};

use crate::renderer::Renderer;

define_class!(
    // SAFETY: NSView supports subclassing. This class owns no ivars and only
    // overrides hitTest: with its documented ABI and a nullable return value.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct GlassOverlayHost;

    impl GlassOverlayHost {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            // All mouse input must reach the original GPUIView, including
            // input aimed at material subviews and the transparent foreground.
            std::ptr::null_mut()
        }
    }
);

enum Material {
    Liquid(Retained<NSGlassEffectView>),
    Vibrancy(Retained<NSVisualEffectView>),
}

impl Material {
    fn new(mtm: MainThreadMarker) -> Self {
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        if AnyClass::get(c"NSGlassEffectView").is_some() {
            let view = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), frame);
            view.setStyle(NSGlassEffectViewStyle::Regular);
            Self::Liquid(view)
        } else {
            let view = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
            view.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
            view.setMaterial(NSVisualEffectMaterial::Popover);
            view.setState(NSVisualEffectState::FollowsWindowActiveState);
            view.setWantsLayer(true);
            Self::Vibrancy(view)
        }
    }

    fn view(&self) -> &NSView {
        match self {
            Self::Liquid(view) => view,
            Self::Vibrancy(view) => view,
        }
    }

    fn set_radius(&self, radius: f64) {
        match self {
            Self::Liquid(view) => view.setCornerRadius(radius),
            Self::Vibrancy(view) => {
                if let Some(layer) = view.layer() {
                    layer.setCornerRadius(radius);
                    layer.setMasksToBounds(true);
                }
            }
        }
    }
}

pub(crate) struct NativeGlassOverlay {
    host: Retained<GlassOverlayHost>,
    material: Material,
    foreground: Retained<NSView>,
    layer: Retained<CAMetalLayer>,
}

impl NativeGlassOverlay {
    pub(crate) fn new(renderer: &Renderer, mtm: MainThreadMarker) -> Self {
        // SAFETY: GlassOverlayHost is an NSView subclass with no additional
        // initialization requirements, allocated and initialized on main thread.
        let host: Retained<GlassOverlayHost> = unsafe {
            msg_send![GlassOverlayHost::alloc(mtm), initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.))]
        };
        let material = Material::new(mtm);
        let layer = renderer.new_foreground_layer();
        let foreground = NSView::initWithFrame(NSView::alloc(mtm), host.bounds());
        foreground.setLayer(Some(&layer));
        foreground.setWantsLayer(true);
        let sizable = NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewHeightSizable;
        host.setAutoresizingMask(sizable);
        foreground.setAutoresizingMask(sizable);
        host.addSubview(material.view());
        host.addSubview(&foreground);
        Self {
            host,
            material,
            foreground,
            layer,
        }
    }

    pub(crate) fn view(&self) -> &NSView {
        &self.host
    }

    pub(crate) fn draw(
        &self,
        gpui_view: &NSView,
        behind_view: &NSView,
        glass: NativeGlass,
        scene: &Scene,
        renderer: &mut Renderer,
        scale: f32,
    ) {
        // SAFETY: Called by MacWindow::draw on main thread while its GPUIView
        // and parent are retained by the live window.
        let Some(parent) = (unsafe { gpui_view.superview() }) else {
            return;
        };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.host.setFrame(gpui_view.frame());
        self.foreground.setFrame(self.host.bounds());
        // Add every frame to keep the foreground above newly attached native
        // chrome. No view here accepts input or changes first responder.
        parent.addSubview_positioned_relativeTo(
            &self.host,
            NSWindowOrderingMode::Above,
            Some(behind_view),
        );
        let height = self.host.bounds().size.height;
        let bounds = glass.bounds;
        let y = if self.host.isFlipped() {
            f64::from(bounds.top())
        } else {
            height - f64::from(bounds.bottom())
        };
        self.material.view().setFrame(NSRect::new(
            NSPoint::new(f64::from(bounds.left()), y),
            NSSize::new(f64::from(bounds.size.width), f64::from(bounds.size.height)),
        ));
        let radius = f64::from(glass.radius)
            .min(f64::from(bounds.size.width) / 2.)
            .min(f64::from(bounds.size.height) / 2.);
        self.material.set_radius(radius);
        self.material
            .view()
            .setAlphaValue(f64::from(glass.opacity.clamp(0., 1.)));
        // SAFETY: these exported NSAppearance names are valid on every
        // supported macOS version and are borrowed only during this call.
        let appearance = NSAppearance::appearanceNamed(if glass.dark {
            unsafe { NSAppearanceNameDarkAqua }
        } else {
            unsafe { NSAppearanceNameAqua }
        });
        self.material.view().setAppearance(appearance.as_deref());
        self.layer.setContentsScale(f64::from(scale));
        let size = self.host.bounds().size;
        self.layer.setDrawableSize(NSSize::new(
            (size.width * f64::from(scale)).ceil(),
            (size.height * f64::from(scale)).ceil(),
        ));
        renderer.draw_foreground(scene, &self.layer);
        CATransaction::commit();
    }
}

impl Drop for NativeGlassOverlay {
    fn drop(&mut self) {
        self.host.removeFromSuperview();
    }
}

#[derive(Default)]
pub(crate) struct NativeGlassOverlays {
    overlays: Vec<NativeGlassOverlay>,
}

impl NativeGlassOverlays {
    pub(crate) fn clear(&mut self) {
        self.overlays.clear();
    }
}

pub(crate) fn draw(this: &mut crate::window::MacWindowState, scene: &Scene) {
    let mut overlays = std::mem::take(&mut this.fast_native_glass.overlays);
    let scale = this.scale_factor();
    let marker = MainThreadMarker::new().expect("AppKit drawing on main thread");
    // SAFETY: the live window retains its NSView, and the main-thread marker
    // above prevents drawing or borrowing it off AppKit's main thread.
    let view = unsafe { &*this.native_view.as_ptr().cast::<NSView>() };
    let mut current = scene;
    let mut index = 0;
    while let (Some(glass), Some(foreground)) =
        (current.native_glass, current.native_foreground.as_deref())
    {
        if index == overlays.len() {
            overlays.push(NativeGlassOverlay::new(&this.renderer, marker));
        }
        let behind = if index == 0 {
            view
        } else {
            overlays[index - 1].view()
        };
        overlays[index].draw(view, behind, glass, foreground, &mut this.renderer, scale);
        current = foreground;
        index += 1;
    }
    // Dropping unused overlays detaches their native views immediately.
    overlays.truncate(index);
    this.fast_native_glass.overlays = overlays;
}
