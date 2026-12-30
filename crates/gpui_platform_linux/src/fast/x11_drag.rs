use crate::linux::X11ClientState;
use gpui::AnyWindowHandle;
use x11rb::protocol::xproto::{ConnectionExt, Window};

// Without an EWMH window manager (including bare Xvfb), the stacking
// property is empty. Follow the actual pointer through any WM frame.
pub(crate) fn stack(
    state: &X11ClientState,
    root: Window,
    handles: Vec<AnyWindowHandle>,
) -> Option<Vec<AnyWindowHandle>> {
    if !handles.is_empty() {
        return Some(handles);
    }
    let mut parent = root;
    // Bound the walk in case windows are reparented between replies.
    for _ in 0..32 {
        let reply = state
            .xcb_connection
            .query_pointer(parent)
            .ok()?
            .reply()
            .ok()?;
        if reply.child == 0 {
            break;
        }
        if let Some(window) = state.windows.get(&reply.child) {
            return Some(vec![window.handle()]);
        }
        parent = reply.child;
    }
    Some(handles)
}
