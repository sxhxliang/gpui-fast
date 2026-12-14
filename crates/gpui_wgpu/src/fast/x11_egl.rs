//! Compatibility fallbacks for Linux X11 GPUs and older display stacks.
//!
//! Enabled by the `x11-egl-compat` feature. Two gaps keep older Linux desktops
//! (such as Kylin V10 / UOS V20 on Ubuntu 20.04 with `libglvnd < 1.3.3` and
//! Mesa 21.2) from configuring a wgpu surface:
//!
//! - `gpui_linux` hands wgpu `RawDisplayHandle::Xcb` / `RawWindowHandle::Xcb`,
//!   so `wgpu-hal` requires `EGL_EXT_platform_xcb` for OpenGL/EGL. `libglvnd`
//!   only exposed `EGL_EXT_platform_xcb` in 1.3.3; on older systems `wgpu-hal`
//!   falls back to `EGL_MESA_platform_surfaceless`, which cannot present to a
//!   window. Retrying OpenGL with `RawDisplayHandle::Xlib(None, screen)` and
//!   `RawWindowHandle::Xlib` selects `EGL_EXT_platform_x11` (supported since
//!   Mesa 10.2 / libglvnd 1.0) without linking `libX11`.
//! - Older Lavapipe (Mesa 21.2) and some vendor Vulkan drivers report
//!   `conformanceVersion = 0.0.0.0`, which `wgpu-hal` hides unless
//!   `ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER` is set on the instance.

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
use std::ffi::{c_int, c_ulong};
#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
use std::rc::Rc;
#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
use std::sync::Arc;

#[cfg(not(target_family = "wasm"))]
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
use raw_window_handle::{
    DisplayHandle, HandleError, RawDisplayHandle, RawWindowHandle, XlibDisplayHandle,
    XlibWindowHandle,
};

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
use crate::wgpu_renderer::{RendererState, create_surface};
#[cfg(not(target_family = "wasm"))]
use crate::{CompositorGpuHint, GpuContext, WgpuRenderer, WgpuSurfaceConfig};
#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
use crate::{WgpuAtlas, WgpuContext};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SurfaceCompat {
    #[cfg(feature = "x11-egl-compat")]
    xlib_gl_surface: bool,
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn instance_flags() -> wgpu::InstanceFlags {
    #[cfg(all(feature = "x11-egl-compat", target_os = "linux"))]
    {
        wgpu::InstanceFlags::default() | wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER
    }
    #[cfg(not(all(feature = "x11-egl-compat", target_os = "linux")))]
    {
        wgpu::InstanceFlags::default()
    }
}

#[cfg(all(not(feature = "x11-egl-compat"), not(target_family = "wasm")))]
pub(crate) fn new<W>(
    gpu_context: &GpuContext,
    _window: &W,
    _config: &WgpuSurfaceConfig,
    _compositor_gpu: Option<CompositorGpuHint>,
) -> anyhow::Result<Option<WgpuRenderer>>
where
    W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
{
    let _ = gpu_context.borrow().as_ref().map(|ctx| ctx.fast_x11_egl);
    Ok(None)
}

#[cfg(all(not(feature = "x11-egl-compat"), not(target_family = "wasm")))]
pub(crate) fn recover<W>(_renderer: &mut WgpuRenderer, _window: &W) -> anyhow::Result<bool>
where
    W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
{
    Ok(false)
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
#[derive(Debug)]
struct XlibDefaultDisplay {
    screen: c_int,
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
impl HasDisplayHandle for XlibDefaultDisplay {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let handle = XlibDisplayHandle::new(None, self.screen);
        // SAFETY: `None` requests `EGL_DEFAULT_DISPLAY` per `EGL_EXT_platform_x11`.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Xlib(handle)) })
    }
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
pub(crate) fn new<W>(
    gpu_context: &GpuContext,
    window: &W,
    config: &WgpuSurfaceConfig,
    compositor_gpu: Option<CompositorGpuHint>,
) -> anyhow::Result<Option<WgpuRenderer>>
where
    W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
{
    let raw_window_handle = window
        .window_handle()
        .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?
        .as_raw();
    let raw_display_handle = window.display_handle().ok().map(|handle| handle.as_raw());
    let Some(xlib_handles) = xcb_to_xlib_handles(raw_display_handle, raw_window_handle) else {
        return Ok(None);
    };

    crate::fast::wgpu_context::note_gpu_context(gpu_context);
    let mut ctx_ref = gpu_context.borrow_mut();
    let (surface, surface_configured, context) = match ctx_ref.as_mut() {
        Some(context) => {
            let handle = surface_window_handle(context.fast_x11_egl, raw_window_handle);
            let surface = create_surface(&context.instance, handle)
                .map_err(|e| anyhow::anyhow!("Failed to create surface: {e}"))?;
            context.check_compatible_with_surface(&surface)?;
            (surface, false, context)
        }
        None => {
            let (context, surface, configured) = init_xcb_or_xlib(
                window,
                raw_window_handle,
                xlib_handles,
                config,
                compositor_gpu,
            )?;
            (surface, configured, ctx_ref.insert(context))
        }
    };

    let atlas = Arc::new(WgpuAtlas::from_context(context));
    let owned_config = WgpuSurfaceConfig {
        size: config.size,
        transparent: config.transparent,
        preferred_present_mode: config.preferred_present_mode,
    };
    let renderer = WgpuRenderer::new_internal(
        Some(Rc::clone(gpu_context)),
        context,
        surface,
        owned_config,
        surface_configured,
        compositor_gpu,
        atlas,
    )?;
    Ok(Some(renderer))
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
pub(crate) fn recover<W>(renderer: &mut WgpuRenderer, window: &W) -> anyhow::Result<bool>
where
    W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
{
    let raw_window_handle = window
        .window_handle()
        .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?
        .as_raw();
    let raw_display_handle = window.display_handle().ok().map(|handle| handle.as_raw());
    let Some(xlib_handles) = xcb_to_xlib_handles(raw_display_handle, raw_window_handle) else {
        return Ok(false);
    };

    let gpu_context = renderer
        .context
        .as_ref()
        .expect("recover requires gpu_context");
    let needs_new_context = gpu_context
        .borrow()
        .as_ref()
        .is_none_or(|ctx| ctx.device_lost());

    let config = WgpuSurfaceConfig {
        size: gpui::Size {
            width: gpui::DevicePixels(renderer.surface_config.width as i32),
            height: gpui::DevicePixels(renderer.surface_config.height as i32),
        },
        transparent: renderer.surface_config.alpha_mode != wgpu::CompositeAlphaMode::Opaque,
        preferred_present_mode: Some(renderer.surface_config.present_mode),
    };

    let surface = if needs_new_context {
        log::warn!("GPU device lost, recreating context...");
        renderer.state = RendererState::Released;
        *gpu_context.borrow_mut() = None;
        crate::fast::dynamic_textures::release_lost_device();
        std::thread::sleep(std::time::Duration::from_millis(350));

        let instance = WgpuContext::instance(Some(Box::new(window.clone())));
        let surface = create_surface(&instance, raw_window_handle)?;
        let (new_context, surface) = match WgpuContext::new_rejecting_software(
            instance,
            &surface,
            &config,
            renderer.compositor_gpu,
        ) {
            Ok(context) => (context, surface),
            Err(primary_error) => {
                drop(surface);
                try_xlib_gl(xlib_handles, &config, renderer.compositor_gpu, true).map_err(
                    |fallback_error| {
                        log::warn!(
                            "EGL_EXT_platform_x11 recovery fallback failed: {fallback_error:#}"
                        );
                        primary_error
                    },
                )?
            }
        };
        *gpu_context.borrow_mut() = Some(new_context);
        surface
    } else {
        let ctx_ref = gpu_context.borrow();
        let context = ctx_ref.as_ref().unwrap();
        let handle = surface_window_handle(context.fast_x11_egl, raw_window_handle);
        create_surface(&context.instance, handle)?
    };

    let gpu_context = Rc::clone(gpu_context);
    let ctx_ref = gpu_context.borrow();
    let context = ctx_ref.as_ref().expect("context should exist");

    renderer.state = RendererState::Released;
    renderer.atlas.handle_device_lost(context);
    crate::fast::dynamic_textures::handle_device_lost(context);

    let is_bgr = renderer.is_bgr;
    *renderer = WgpuRenderer::new_internal(
        Some(gpu_context.clone()),
        context,
        surface,
        config,
        needs_new_context,
        renderer.compositor_gpu,
        renderer.atlas.clone(),
    )?;
    renderer.set_subpixel_layout(is_bgr);

    log::info!("GPU recovery complete");
    Ok(true)
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
fn init_xcb_or_xlib<W>(
    window: &W,
    raw_window_handle: RawWindowHandle,
    xlib_handles: (c_int, RawWindowHandle),
    config: &WgpuSurfaceConfig,
    compositor_gpu: Option<CompositorGpuHint>,
) -> anyhow::Result<(WgpuContext, wgpu::Surface<'static>, bool)>
where
    W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
{
    let instance = WgpuContext::instance(Some(Box::new(window.clone())));
    let surface = create_surface(&instance, raw_window_handle)
        .map_err(|e| anyhow::anyhow!("Failed to create surface: {e}"))?;
    match WgpuContext::new(instance, &surface, config, compositor_gpu) {
        Ok(context) => {
            if context.adapter.get_info().device_type != wgpu::DeviceType::Cpu {
                return Ok((context, surface, true));
            }
            // Drop the configured surface before probing X11 EGL on the same
            // window so a Vulkan swapchain does not hold DRI3/Present ownership.
            drop(surface);
            match try_xlib_gl(xlib_handles, config, compositor_gpu, true) {
                Ok((xlib_context, xlib_surface)) => {
                    log::info!(
                        "Preferring hardware X11 EGL adapter {:?} over software adapter {:?}",
                        xlib_context.adapter.get_info().name,
                        context.adapter.get_info().name,
                    );
                    Ok((xlib_context, xlib_surface, true))
                }
                Err(error) => {
                    log::debug!("X11 EGL hardware probe did not beat software adapter: {error:#}");
                    let surface = create_surface(&context.instance, raw_window_handle)
                        .map_err(|e| anyhow::anyhow!("Failed to create surface: {e}"))?;
                    Ok((context, surface, false))
                }
            }
        }
        Err(primary_error) => {
            drop(surface);
            log::warn!(
                "Primary GPU initialization failed ({primary_error:#}); \
                 retrying OpenGL with EGL_EXT_platform_x11"
            );
            try_xlib_gl(xlib_handles, config, compositor_gpu, false)
                .map(|(context, surface)| (context, surface, true))
                .map_err(|fallback_error| {
                    log::warn!("EGL_EXT_platform_x11 fallback also failed: {fallback_error:#}");
                    primary_error
                })
        }
    }
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
fn try_xlib_gl(
    (screen, xlib_window_handle): (c_int, RawWindowHandle),
    config: &WgpuSurfaceConfig,
    compositor_gpu: Option<CompositorGpuHint>,
    reject_software: bool,
) -> anyhow::Result<(WgpuContext, wgpu::Surface<'static>)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::GL,
        flags: instance_flags(),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: Some(Box::new(XlibDefaultDisplay { screen })),
    });
    let surface = create_surface(&instance, xlib_window_handle)
        .map_err(|e| anyhow::anyhow!("Failed to create X11 EGL surface: {e}"))?;
    let mut context = if reject_software {
        WgpuContext::new_rejecting_software(instance, &surface, config, compositor_gpu)?
    } else {
        WgpuContext::new(instance, &surface, config, compositor_gpu)?
    };
    context.fast_x11_egl = SurfaceCompat {
        xlib_gl_surface: true,
    };
    Ok((context, surface))
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
fn surface_window_handle(
    compat: SurfaceCompat,
    raw_window_handle: RawWindowHandle,
) -> RawWindowHandle {
    if compat.xlib_gl_surface {
        xcb_to_xlib_window_handle(raw_window_handle).unwrap_or(raw_window_handle)
    } else {
        raw_window_handle
    }
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
fn xcb_to_xlib_handles(
    raw_display_handle: Option<RawDisplayHandle>,
    raw_window_handle: RawWindowHandle,
) -> Option<(c_int, RawWindowHandle)> {
    let Some(RawDisplayHandle::Xcb(display)) = raw_display_handle else {
        return None;
    };
    let xlib_window = xcb_to_xlib_window_handle(raw_window_handle)?;
    Some((display.screen, xlib_window))
}

#[cfg(all(feature = "x11-egl-compat", not(target_family = "wasm")))]
fn xcb_to_xlib_window_handle(raw_window_handle: RawWindowHandle) -> Option<RawWindowHandle> {
    let RawWindowHandle::Xcb(handle) = raw_window_handle else {
        return None;
    };
    let mut xlib = XlibWindowHandle::new(c_ulong::from(handle.window.get()));
    xlib.visual_id = handle.visual_id.map_or(0, |id| c_ulong::from(id.get()));
    Some(RawWindowHandle::Xlib(xlib))
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::instance_flags;

    #[test]
    fn instance_flags_follow_x11_egl_compat_feature() {
        let flags = instance_flags();
        assert_eq!(
            flags.contains(wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER),
            cfg!(all(feature = "x11-egl-compat", target_os = "linux"))
        );
    }

    #[cfg(feature = "x11-egl-compat")]
    mod enabled {
        use std::ffi::c_ulong;
        use std::num::NonZeroU32;

        use raw_window_handle::{
            RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, XcbDisplayHandle,
            XcbWindowHandle,
        };

        use super::super::{SurfaceCompat, surface_window_handle, xcb_to_xlib_handles};

        #[test]
        fn converts_xcb_handles_to_xlib_preserving_screen_window_and_visual() {
            let display = RawDisplayHandle::Xcb(XcbDisplayHandle::new(None, 2));
            let mut window = XcbWindowHandle::new(NonZeroU32::new(0x1234_5678).unwrap());
            window.visual_id = NonZeroU32::new(0x21);
            let raw_window = RawWindowHandle::Xcb(window);

            let (screen, converted) =
                xcb_to_xlib_handles(Some(display), raw_window).expect("xcb handles convert");
            assert_eq!(screen, 2);
            match converted {
                RawWindowHandle::Xlib(xlib) => {
                    assert_eq!(xlib.window, c_ulong::from(0x1234_5678u32));
                    assert_eq!(xlib.visual_id, c_ulong::from(0x21u32));
                }
                other => panic!("expected Xlib window handle, got {other:?}"),
            }
        }

        #[test]
        fn ignores_non_xcb_display_handles() {
            let display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
                std::ptr::NonNull::dangling(),
            ));
            let window = RawWindowHandle::Xcb(XcbWindowHandle::new(NonZeroU32::new(1).unwrap()));
            assert!(xcb_to_xlib_handles(Some(display), window).is_none());
            assert!(xcb_to_xlib_handles(None, window).is_none());
        }

        #[test]
        fn surface_window_handle_only_rewrites_when_xlib_gl_fallback_is_active() {
            let window = RawWindowHandle::Xcb(XcbWindowHandle::new(NonZeroU32::new(42).unwrap()));
            assert_eq!(
                surface_window_handle(SurfaceCompat::default(), window),
                window
            );
            assert!(matches!(
                surface_window_handle(
                    SurfaceCompat {
                        xlib_gl_surface: true
                    },
                    window
                ),
                RawWindowHandle::Xlib(xlib) if xlib.window == c_ulong::from(42u32)
            ));
        }
    }
}
