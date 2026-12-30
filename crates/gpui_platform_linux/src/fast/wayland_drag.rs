//! Keep the Rust payload in GPUI. Only the compositor's surface and local
//! coordinates cross the protocol boundary.
use super::{
    AnyWindowHandle, DataSourceKind, DndAction, ExternalDragPayload, MouseButton, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Point, SerialKind, WaylandClientState, WaylandWindowStatePtr,
    wl_data_device, wl_data_offer, wl_data_source, wl_surface,
};
use gpui::{Pixels, px};
use std::{cell::RefCell, rc::Rc};
use wayland_client::Proxy;

const MIME: &str = "application/x-gpui-local-drag";
type Client = Rc<RefCell<WaylandClientState>>;
pub(crate) struct Session {
    source: wl_data_source::WlDataSource,
    origin: WaylandWindowStatePtr,
    target: Option<AnyWindowHandle>,
    offer: Option<wl_data_offer::WlDataOffer>,
    position: Point<Pixels>,
}

pub(crate) fn start(
    client: &super::WaylandClientStatePtr,
    surface: &wl_surface::WlSurface,
    payload: &ExternalDragPayload,
) -> bool {
    let ExternalDragPayload::Files(files) = payload;
    if !files.entries().is_empty() {
        return client.start_external_drag(surface, payload);
    }
    let client = client.get_client();
    let mut state = client.borrow_mut();
    if state.fast_drag.is_some() || state.button_pressed != Some(MouseButton::Left) {
        return false;
    }
    let (Some(origin), Some(device), Some(manager)) = (
        super::get_window(&mut state, &surface.id()),
        state.data_device.as_ref(),
        state.globals.data_device_manager.as_ref(),
    ) else {
        return false;
    };
    let source = manager.create_data_source(&state.globals.qh, DataSourceKind::Drag);
    source.offer(MIME.into());
    source.set_actions(DndAction::Move);
    device.start_drag(
        Some(&source),
        surface,
        None,
        state.serial_tracker.get(SerialKind::MousePress).as_raw(),
    );
    state.fast_drag = Some(Session {
        source,
        origin,
        target: None,
        offer: None,
        position: Point::default(),
    });
    true
}

pub(crate) fn stack(state: &WaylandClientState) -> Option<Vec<AnyWindowHandle>> {
    Some(state.fast_drag.as_ref()?.target.into_iter().collect())
}

pub(crate) fn device(client: &Client, event: &wl_data_device::Event) -> bool {
    use wl_data_device::Event;
    let mut state = client.borrow_mut();
    let Some(drag) = state.fast_drag.as_mut() else {
        return false;
    };
    match event {
        Event::Enter {
            serial,
            surface,
            x,
            y,
            id: Some(offer),
        } => {
            let Some(target) =
                crate::fast::composition::wayland::get_input_window(&mut state, &surface.id())
            else {
                return true;
            };
            state
                .data_offers
                .retain(|entry| entry.inner.id() != offer.id());
            offer.accept(*serial, Some(MIME.into()));
            offer.set_actions(DndAction::Move, DndAction::Move);
            let drag = state.fast_drag.as_mut().unwrap();
            drag.offer = Some(offer.clone());
            drag.target = Some(target.handle());
            drag.position = Point::new((*x).into(), (*y).into());
        }
        Event::Motion { x, y, .. } => drag.position = Point::new((*x).into(), (*y).into()),
        Event::Leave => {
            drag.target = None;
            if let Some(offer) = drag.offer.take() {
                offer.destroy();
            }
        }
        Event::Drop => {
            if let Some(offer) = drag.offer.take() {
                offer.finish();
                offer.destroy();
            }
        }
        _ => return false,
    }
    drop(state);
    dispatch(client, matches!(event, Event::Drop));
    true
}

pub(crate) fn source(
    client: &Client,
    source: &wl_data_source::WlDataSource,
    event: &wl_data_source::Event,
) -> bool {
    let mut state = client.borrow_mut();
    let Some(drag) = state
        .fast_drag
        .as_mut()
        .filter(|drag| drag.source == *source)
    else {
        return false;
    };
    if matches!(
        event,
        wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished
    ) {
        // A release outside all client surfaces has no destination Drop.
        drag.target = None;
        drop(state);
        dispatch(client, true);
    }
    true
}

fn dispatch(client: &Client, release: bool) {
    let mut state = client.borrow_mut();
    let drag = state.fast_drag.as_ref().unwrap();
    let origin = drag.origin.clone();
    let position = if drag.target == Some(origin.handle()) {
        drag.position
    } else {
        Point::new(px(-1.), px(-1.))
    };
    let local = drag.position;
    let modifiers = state.modifiers;
    let input = if release {
        state.button_pressed = None;
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        })
    } else {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            modifiers,
            pressed_button: Some(MouseButton::Left),
        })
    };
    let previous = state.mouse_location.replace(local);
    drop(state);
    origin.handle_input(input);
    let mut state = client.borrow_mut();
    state.mouse_location = previous;
    if release && let Some(drag) = state.fast_drag.take() {
        drag.source.destroy()
    }
}
