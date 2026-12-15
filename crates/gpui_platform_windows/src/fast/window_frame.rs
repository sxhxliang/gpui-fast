use gpui_util::ResultExt;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute},
        Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, ScreenToClient,
        },
    },
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        WindowsAndMessaging::{
            DefWindowProcW, GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT,
            HTTOP, HTTOPLEFT, HTTOPRIGHT, IsIconic, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER,
            SM_CXSIZEFRAME, SM_CYSIZEFRAME, WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCACTIVATE,
            WM_NCPAINT, WS_CAPTION, WS_EX_DLGMODALFRAME, WS_EX_WINDOWEDGE, WS_POPUP,
        },
    },
};

use crate::{util::HiLoWord, window::WindowsWindowInner};

pub(crate) fn uses_client_frame(hide_title_bar: bool) -> bool {
    cfg!(all(feature = "win7", target_vendor = "win7")) && hide_title_bar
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
            extended & !(WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE),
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
    if window.state.is_maximized() {
        // A Win7 popup can otherwise maximize beneath the taskbar.
        let rect = unsafe {
            if wparam.0 == 0 {
                &mut *(lparam.0 as *mut RECT)
            } else {
                &mut (*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0]
            }
        };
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
    hide_title_bar: bool,
) -> Option<isize> {
    if !uses_client_frame(hide_title_bar) || unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    match message {
        WM_NCPAINT => Some(0),
        // Keep the native activation transition while skipping its frame repaint.
        WM_NCACTIVATE => Some(unsafe { DefWindowProcW(hwnd, message, wparam, LPARAM(-1)) }.0),
        _ => None,
    }
}

pub(crate) fn resize_hit_test(
    hwnd: HWND,
    lparam: LPARAM,
    window: &WindowsWindowInner,
) -> Option<isize> {
    if !window.is_resizable || window.state.is_maximized() {
        return None;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let padding = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
    let horizontal = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) } + padding;
    let vertical = unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) } + padding;
    let mut cursor = POINT {
        x: lparam.signed_loword().into(),
        y: lparam.signed_hiword().into(),
    };
    unsafe { ScreenToClient(hwnd, &mut cursor).ok().log_err() };
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect) }.ok()?;
    if cursor.x < rect.left
        || cursor.x >= rect.right
        || cursor.y < rect.top
        || cursor.y >= rect.bottom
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
