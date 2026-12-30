//! The platform keeps sending a pressed pointer to its original window. Keep
//! that capture intact, but also offer internal drags to the window below it.
use crate::{
    AnyDrag, App, Bounds, DispatchPhase, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Window, WindowId,
};
use std::{any::Any, mem};

pub(crate) struct Route {
    source: WindowId,
    target: Option<WindowId>,
}

pub(crate) fn start(window: &Window, cx: &mut App) {
    // Native file drags have their own platform handoff and restoration.
    if cx
        .active_drag
        .as_ref()
        .is_some_and(|drag| drag.external_payload_source.is_none())
    {
        cx.fast_drag = Some(Route {
            source: window.window_handle().window_id(),
            target: None,
        });
    }
}

pub(crate) fn preview(window: &Window, cx: &mut App) -> Option<AnyDrag> {
    if let Some(route) = &cx.fast_drag
        && route.target.unwrap_or(route.source) != window.window_handle().window_id()
    {
        return None;
    }
    cx.active_drag.take()
}

// A private event envelope reaches only Div drag listeners. In particular,
// releasing over another window must never click a button in that window.
struct Forwarded<T>(T);

pub(crate) fn listen_move(
    window: &mut Window,
    hitbox: crate::Hitbox,
    listener: crate::MouseMoveListener,
) {
    listen(window, move |event: &MouseMoveEvent, phase, window, cx| {
        listener(event, phase, &hitbox, window, cx);
    });
}

pub(crate) fn listen<T: 'static>(
    window: &mut Window,
    mut listener: impl FnMut(&T, DispatchPhase, &mut Window, &mut App) + 'static,
) {
    window
        .next_frame
        .mouse_listeners
        .push(Some(Box::new(move |event, phase, window, cx| {
            if let Some(event) = event
                .downcast_ref::<T>()
                .or_else(|| event.downcast_ref::<Forwarded<T>>().map(|e| &e.0))
            {
                listener(event, phase, window, cx);
            }
        })));
}

fn target(source: &Window, cx: &App, moving: bool) -> Option<(WindowId, Point<Pixels>)> {
    let position = source.mouse_position();
    if Bounds::new(Point::default(), source.viewport_size()).contains(&position)
        || cx.windows.len() < 2
    {
        return None;
    }
    #[cfg(target_os = "windows")]
    if !cx.is_test() {
        use windows::Win32::{
            Foundation::POINT,
            UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, WindowFromPoint},
        };
        let mut cursor = POINT::default();
        // SAFETY: cursor is writable and the returned HWND is only compared.
        let hwnd = unsafe {
            GetCursorPos(&mut cursor).ok()?;
            GetAncestor(WindowFromPoint(cursor), GA_ROOT)
        };
        return cx.windows.iter().find_map(|(id, window)| {
            let window = window.as_ref()?;
            if window.platform_window.get_raw_handle() != hwnd {
                return None;
            }
            // Convert the same sample used for hit testing, even if the cursor moved.
            unsafe {
                windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut cursor)
                    .ok()
                    .ok()?
            };
            let local = Point::new(
                crate::px(cursor.x as f32 / window.scale_factor()),
                crate::px(cursor.y as f32 / window.scale_factor()),
            );
            Bounds::new(Point::default(), window.viewport_size())
                .contains(&local)
                .then_some((id, local))
        });
    }
    let stack = match cx.window_stack() {
        Some(stack) => stack,
        None if cx.is_test() => cx.windows(),
        // Wayland exposes the entered surface only during a native drag.
        // An empty file list requests a local session without exporting data.
        None if moving && cx.compositor_name() == "Wayland" => {
            source
                .platform_window
                .start_external_drag(&crate::ExternalDragPayload::Files(Default::default()));
            return None;
        }
        None => return None,
    };
    stack.into_iter().find_map(|handle| {
        let window = cx.windows.get(handle.window_id())?.as_ref()?;
        if !window.visibility().is_visible() {
            return None;
        }
        // Platform mouse coordinates account for display origins, scaling and
        // title bars. The test backend has no system pointer.
        let local = if cx.is_test() {
            source.bounds().origin + position - window.bounds().origin
        } else {
            window.platform_window.mouse_position()
        };
        Bounds::new(Point::default(), window.viewport_size())
            .contains(&local)
            .then_some((handle.window_id(), local))
    })
}

fn leave(cx: &mut App, id: WindowId) {
    if let Some(Some(window)) = cx.windows.get_mut(id) {
        window.fast_pointer_outside = true;
        window.mouse_hit_test = Default::default();
        window.refresh();
    }
}

pub(crate) fn finish(cx: &mut App) {
    if let Some(route) = cx.fast_drag.take()
        && let Some(id) = route.target
    {
        leave(cx, id);
    }
}

pub(crate) fn closed(cx: &mut App, id: WindowId) {
    if let Some(route) = &mut cx.fast_drag {
        if route.source == id {
            finish(cx);
            cx.active_drag = None;
        } else if route.target == Some(id) {
            route.target = None;
        }
    }
}

pub(crate) fn route(source: &mut Window, event: &dyn Any, cx: &mut App) {
    let Some(route) = &cx.fast_drag else {
        return;
    };
    if route.source != source.window_handle().window_id() {
        return;
    }
    let movement = event
        .downcast_ref::<MouseMoveEvent>()
        .filter(|e| e.dragging());
    let release = event.downcast_ref::<MouseUpEvent>();
    if movement.is_none() && release.is_none() {
        return;
    }
    let previous = route.target;
    if !cx.has_active_drag() {
        finish(cx);
        return;
    }
    let destination = target(source, cx, movement.is_some());
    let next = destination.map(|(id, _)| id);
    if previous != next
        && let Some(id) = previous
    {
        leave(cx, id);
    }
    if let Some(route) = &mut cx.fast_drag {
        route.target = next;
    }
    if let Some((id, position)) = destination {
        let propagate = mem::replace(&mut cx.propagate_event, true);
        let _ = cx.update_window_id(id, |_, window, cx| {
            window.mouse_position = position;
            window.fast_pointer_outside = false;
            window.mouse_hit_test = window.rendered_frame.hit_test(position);
            let mut listeners = mem::take(&mut window.rendered_frame.mouse_listeners);
            if let Some(e) = movement {
                let event = Forwarded(MouseMoveEvent {
                    position,
                    ..e.clone()
                });
                for listener in listeners.iter_mut().flatten() {
                    listener(&event, DispatchPhase::Capture, window, cx);
                    if !cx.propagate_event {
                        break;
                    }
                }
            } else if let Some(e) = release
                && e.button == MouseButton::Left
            {
                let event = Forwarded(MouseUpEvent {
                    position,
                    ..e.clone()
                });
                for listener in listeners.iter_mut().rev().flatten() {
                    listener(&event, DispatchPhase::Bubble, window, cx);
                    if !cx.propagate_event {
                        break;
                    }
                }
            }
            window.rendered_frame.mouse_listeners = listeners;
            window.refresh();
        });
        cx.propagate_event = propagate;
    }
    if release.is_some() {
        cx.fast_drag = None;
        source.refresh();
    }
}
