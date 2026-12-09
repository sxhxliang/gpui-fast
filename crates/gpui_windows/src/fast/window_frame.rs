use std::{cell::Cell, sync::Once};

use anyhow::Result;
use gpui::{Hsla, Rgba, ScaledPixels, Scene, WindowAppearance, WindowKind, point, rgb};
use gpui_util::ResultExt;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute},
            Gdi::{
                CreateRoundRectRgn, CreateSolidBrush, DeleteObject, FrameRect, FrameRgn,
                GetMonitorInfoW, GetWindowDC, HBRUSH, HRGN, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromRect, ReleaseDC, SetWindowRgn,
            },
        },
        UI::{Input::KeyboardAndMouse::GetActiveWindow, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

use crate::{
    events::WM_GPUI_FORCE_UPDATE_WINDOW,
    window::{
        WINDOW_CLASS_NAME, WindowsWindow, WindowsWindowInner, get_module_handle, window_procedure,
    },
};

const OUTLINE_WIDTH: i32 = 1;
const CORNER_RADIUS: f32 = 8.0;
pub(crate) const WINDOW_WITH_SHADOW: PCWSTR = w!("GpuiFast::Win7Window");

pub(crate) struct Frame {
    outline: bool,
    surface: Cell<Option<Hsla>>,
    shape: Cell<Option<RoundedFrame>>,
    first_show: Cell<Option<SHOW_WINDOW_CMD>>,
}

impl Frame {
    pub(crate) fn new(outline: bool) -> Self {
        Self {
            outline,
            surface: Cell::new(None),
            shape: Cell::new(None),
            first_show: Cell::new(None),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RoundedFrame {
    width: i32,
    height: i32,
    diameter: i32,
}

impl RoundedFrame {
    fn region(self) -> HRGN {
        // GDI's rounded region drops the final row and column of these bounds.
        unsafe {
            CreateRoundRectRgn(
                0,
                0,
                self.width + 1,
                self.height + 1,
                self.diameter,
                self.diameter,
            )
        }
    }
}

pub(crate) fn position_changed(window: &WindowsWindowInner) -> Option<isize> {
    sync_shape(window);
    None
}

fn sync_shape(window: &WindowsWindowInner) {
    let hwnd = window.hwnd;
    if !window.fast_frame.outline || unsafe { IsIconic(hwnd) }.as_bool() {
        return;
    }
    let shape = if window.state.is_maximized() || window.state.is_fullscreen() {
        None
    } else {
        let mut bounds = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_err() {
            return;
        }
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let diameter = (2.0 * CORNER_RADIUS * window.state.scale_factor.get()).round() as i32;
        Some(RoundedFrame {
            width,
            height,
            diameter: diameter.min(width).min(height),
        })
    };
    // SetWindowRgn sends window position messages synchronously.
    let previous = window.fast_frame.shape.replace(shape);
    if previous == shape {
        return;
    }
    let region = shape.map(RoundedFrame::region);
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    if region.is_some_and(|region| region.is_invalid())
        || unsafe { SetWindowRgn(hwnd, region, visible) } == 0
    {
        if let Some(region) = region.filter(|region| !region.is_invalid()) {
            let _ = unsafe { DeleteObject(region.into()) };
        }
        window.fast_frame.shape.set(previous);
    }
}

pub(crate) fn use_outline(kind: &WindowKind, hide_title_bar: bool) -> bool {
    uses_client_frame(hide_title_bar) && matches!(kind, WindowKind::Normal | WindowKind::Dialog)
}

pub(crate) fn class_name(outline: bool, default: PCWSTR) -> PCWSTR {
    if outline { WINDOW_WITH_SHADOW } else { default }
}

pub(crate) fn register_class(icon: HICON, outline: bool) {
    static STANDARD: Once = Once::new();
    static WITH_SHADOW: Once = Once::new();
    let (registered, style) = if outline {
        (&WITH_SHADOW, CS_DROPSHADOW)
    } else {
        (&STANDARD, WNDCLASS_STYLES(0))
    };
    registered.call_once(|| {
        let background = if outline {
            HBRUSH::default()
        } else {
            unsafe { CreateSolidBrush(COLORREF(0)) }
        };
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hIcon: icon,
            lpszClassName: class_name(outline, WINDOW_CLASS_NAME),
            style: CS_HREDRAW | CS_VREDRAW | style,
            hInstance: get_module_handle().into(),
            hbrBackground: background,
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
    });
}

pub(crate) fn place(window: &WindowsWindowInner, mut placement: WINDOWPLACEMENT) -> Result<()> {
    let show = SHOW_WINDOW_CMD(placement.showCmd as i32);
    let defer_show = uses_client_frame(window.hide_title_bar);
    if defer_show {
        placement.showCmd = SW_HIDE.0 as u32;
    }
    unsafe { SetWindowPlacement(window.hwnd, &placement)? };
    if defer_show {
        sync_shape(window);
        window.fast_frame.first_show.set(Some(show));
        // A hidden HWND cannot wait for its first WM_PAINT.
        unsafe {
            PostMessageW(
                Some(window.hwnd),
                WM_GPUI_FORCE_UPDATE_WINDOW,
                WPARAM(window.validation_number),
                LPARAM(0),
            )?
        };
    }
    Ok(())
}

pub(crate) fn draw(window: &WindowsWindow, scene: &Scene) {
    let appearance = window.state.background_appearance.get();
    if window.fast_frame.outline {
        let width =
            window.state.logical_size.get().width.as_f32() * window.state.scale_factor.get();
        let surface = frame_surface(scene, width);
        if window.fast_frame.surface.replace(surface) != surface
            && unsafe { IsWindowVisible(window.hwnd) }.as_bool()
        {
            paint_outline(window, unsafe { GetActiveWindow() } == window.hwnd);
        }
    }
    if let Some(show) = window.fast_frame.first_show.take() {
        // The Win7 blit swap chain can discard a present while hidden. Render
        // first, show at the final position, and submit the buffer immediately.
        let rendered = window.state.renderer.borrow_mut().render(scene, appearance);
        let _ = unsafe { ShowWindow(window.hwnd, show) };
        rendered
            .and_then(|()| window.state.renderer.borrow_mut().present())
            .log_err();
    } else {
        window
            .state
            .renderer
            .borrow_mut()
            .draw(scene, appearance)
            .log_err();
    }
}

fn frame_surface(scene: &Scene, width: f32) -> Option<Hsla> {
    // Use the first broad opaque fill at the top of the window. Later quads
    // may belong to buttons, menus, or a dialog covering the editor.
    let left = point(ScaledPixels(width * 0.25), ScaledPixels(1.0));
    let right = point(ScaledPixels(width * 0.75), ScaledPixels(1.0));
    scene.quads.iter().find_map(|quad| {
        (quad.bounds.contains(&left)
            && quad.bounds.contains(&right)
            && quad.content_mask.bounds.contains(&left)
            && quad.content_mask.bounds.contains(&right))
        .then(|| quad.background.as_solid())
        .flatten()
        .filter(|color| color.a == 1.0)
    })
}

fn outline_color(surface: Hsla, active: bool) -> COLORREF {
    let surface = Rgba::from(surface);
    let luminance = 0.2126 * surface.r + 0.7152 * surface.g + 0.0722 * surface.b;
    let tint = if luminance > 0.5 {
        rgb(0x000000)
    } else {
        rgb(0xffffff)
    };
    let color = surface.blend(tint.alpha(if active { 0.10 } else { 0.06 }));
    let channel = |value: f32| (value * 255.0).round() as u32;
    COLORREF(channel(color.r) | channel(color.g) << 8 | channel(color.b) << 16)
}

pub(crate) fn uses_client_frame(hide_title_bar: bool) -> bool {
    cfg!(target_vendor = "win7") && hide_title_bar
}

pub(crate) fn styles(
    extended: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    hide_title_bar: bool,
) -> (WINDOW_EX_STYLE, WINDOW_STYLE) {
    if uses_client_frame(hide_title_bar) {
        // Windows 7 supplies a caption for overlapped windows. A popup style
        // with WS_THICKFRAME retains system sizing without requesting a caption.
        (
            extended & !WS_EX_DLGMODALFRAME,
            (style & !WS_CAPTION) | WS_POPUP,
        )
    } else {
        (extended, style)
    }
}

pub(crate) fn configure(hwnd: HWND, hide_title_bar: bool) {
    if uses_client_frame(hide_title_bar) {
        let policy = DWMNCRP_DISABLED;
        // Classic mode has no DWM frame. The window still uses its client frame
        // through the non-client messages in that mode.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY,
                (&raw const policy).cast(),
                size_of_val(&policy) as u32,
            )
        };
    }
}

pub(crate) fn client_size(
    window: &WindowsWindowInner,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<isize> {
    if !uses_client_frame(window.hide_title_bar) || window.state.is_fullscreen() {
        return None;
    }
    if window.state.is_maximized() || window.fast_frame.outline {
        let maximized = window.state.is_maximized();
        // A Win7 popup can otherwise maximize beneath the taskbar.
        let rect = unsafe {
            if wparam.0 == 0 {
                &mut *(lparam.0 as *mut RECT)
            } else {
                &mut (*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0]
            }
        };
        if !maximized {
            rect.left += OUTLINE_WIDTH;
            rect.top += OUTLINE_WIDTH;
            rect.right -= OUTLINE_WIDTH;
            rect.bottom -= OUTLINE_WIDTH;
            return Some(0);
        }
        let monitor = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return None;
        }
        rect.left = rect.left.max(info.rcWork.left);
        rect.top = rect.top.max(info.rcWork.top);
        rect.right = rect.right.min(info.rcWork.right);
        rect.bottom = rect.bottom.min(info.rcWork.bottom);
    }
    Some(0)
}

pub(crate) fn paint_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    window: &WindowsWindowInner,
) -> Option<isize> {
    if !uses_client_frame(window.hide_title_bar) || unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    match message {
        WM_ERASEBKGND => Some(1),
        WM_NCPAINT => {
            paint_outline(window, unsafe { GetActiveWindow() } == hwnd);
            Some(0)
        }
        // Keep the native activation transition while skipping its frame repaint.
        WM_NCACTIVATE => {
            let result = unsafe { DefWindowProcW(hwnd, message, wparam, LPARAM(-1)) };
            paint_outline(window, wparam.0 != 0);
            Some(result.0)
        }
        _ => None,
    }
}

fn paint_outline(window: &WindowsWindowInner, active: bool) {
    if !window.fast_frame.outline || window.state.is_maximized() || window.state.is_fullscreen() {
        return;
    }
    let hwnd = window.hwnd;
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    rect.right -= rect.left;
    rect.bottom -= rect.top;
    rect.left = 0;
    rect.top = 0;
    let dc = unsafe { GetWindowDC(Some(hwnd)) };
    if dc.is_invalid() {
        return;
    }
    let surface =
        window
            .fast_frame
            .surface
            .get()
            .unwrap_or_else(|| match window.state.appearance.get() {
                WindowAppearance::Light | WindowAppearance::VibrantLight => rgb(0xf6f6f6).into(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark => rgb(0x242424).into(),
            });
    let brush = unsafe { CreateSolidBrush(outline_color(surface, active)) };
    if !brush.is_invalid() {
        unsafe {
            let region = window.fast_frame.shape.get().map(RoundedFrame::region);
            if let Some(region) = region.filter(|region| !region.is_invalid()) {
                let _ = FrameRgn(dc, region, brush, OUTLINE_WIDTH, OUTLINE_WIDTH);
                let _ = DeleteObject(region.into());
            } else {
                let _ = FrameRect(dc, &rect, brush);
            }
            let _ = DeleteObject(brush.into());
        }
    }
    unsafe { ReleaseDC(Some(hwnd), dc) };
}

pub(crate) fn resize_hit_test(
    hwnd: HWND,
    cursor: POINT,
    (horizontal, vertical): (i32, i32),
    window: &WindowsWindowInner,
) -> Option<isize> {
    if !window.is_resizable || window.state.is_maximized() {
        return None;
    }
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect) }.ok()?;
    let edge = if window.fast_frame.outline {
        OUTLINE_WIDTH
    } else {
        0
    };
    if cursor.x < rect.left - edge
        || cursor.x >= rect.right + edge
        || cursor.y < rect.top - edge
        || cursor.y >= rect.bottom + edge
    {
        return None;
    }
    let x = if cursor.x < rect.left + horizontal {
        -1
    } else if cursor.x >= rect.right - horizontal {
        1
    } else {
        0
    };
    let y = if cursor.y < rect.top + vertical {
        -1
    } else if cursor.y >= rect.bottom - vertical {
        1
    } else {
        0
    };
    Some(match (x, y) {
        (-1, -1) => HTTOPLEFT,
        (0, -1) => HTTOP,
        (1, -1) => HTTOPRIGHT,
        (-1, 0) => HTLEFT,
        (1, 0) => HTRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (0, 1) => HTBOTTOM,
        (1, 1) => HTBOTTOMRIGHT,
        _ => return None,
    } as isize)
}
