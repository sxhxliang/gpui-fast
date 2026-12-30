//! cargo run -p gpui_perf --example browser_tabs
//! Drag along the strip to reorder, out to detach, or onto another strip to merge.
//! Escape cancels. The source keeps the page until a destination accepts it.
extern crate gpui_fast as gpui;
extern crate gpui_platform_fast as gpui_platform;

use gpui::Instant;
use gpui::{
    App, Bounds, Context, DragMoveEvent, Empty, Global, MouseButton, MouseUpEvent, Pixels, Point,
    SharedString, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, deferred,
    div, point, prelude::*, px, rgb, rgba, size,
};

const LEFT: f32 = 84.;
const HEIGHT: f32 = 46.;
const COLORS: [u32; 4] = [0x3764bd, 0xb34f35, 0x137860, 0x8647aa];

#[derive(Clone, Copy, PartialEq, Debug)]
struct Tab(usize);
impl Tab {
    fn title(self) -> SharedString {
        format!("Page {}", self.0 + 1).into()
    }
    fn color(self) -> u32 {
        COLORS[self.0 % COLORS.len()]
    }
}

#[derive(Clone, Copy)]
struct Drag {
    tab: Tab,
    source: WindowHandle<Browser>,
    offset: Point<Pixels>,
    slot: Option<(WindowHandle<Browser>, usize)>,
}
#[derive(Default)]
struct Session {
    next: usize,
    drag: Option<Drag>,
}
impl Global for Session {}

struct Browser {
    tabs: Vec<Tab>,
    selected: Tab,
    positions: Vec<(Tab, f32)>,
    last: Instant,
}

impl Browser {
    fn width(&self, window: &Window, extra: bool) -> f32 {
        ((window.viewport_size().width.as_f32() - LEFT - 110.)
            / (self.tabs.len() + usize::from(extra)) as f32)
            .clamp(1., 198.)
    }
    fn index(&self, tab: Tab, window: &Window) -> usize {
        let extra = !self.tabs.contains(&tab);
        let width = self.width(window, extra);
        let x = window.mouse_position().x.as_f32() - LEFT;
        ((x / width) as usize).min(self.tabs.len() - usize::from(!extra))
    }
    fn remove(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| *t == tab) else {
            return;
        };
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            window.remove_window();
            return;
        }
        if self.selected == tab {
            self.selected = self.tabs[i.min(self.tabs.len() - 1)];
        }
        cx.notify();
    }
    fn moved(&mut self, e: &DragMoveEvent<Tab>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = cx.global::<Session>().drag else {
            return;
        };
        let here = window.window_handle().downcast::<Self>().unwrap();
        let slot = e
            .bounds
            .contains(&e.event.position)
            .then(|| (here, self.index(drag.tab, window)));
        if slot != drag.slot {
            cx.global_mut::<Session>().drag.as_mut().unwrap().slot = slot;
        }
    }
    fn dropped(&mut self, tab: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = cx.global_mut::<Session>().drag.take() else {
            return;
        };
        let index = self.index(*tab, window);
        self.tabs.retain(|t| t != tab);
        self.tabs.insert(index, *tab);
        self.selected = *tab;
        if window.window_handle().window_id() != drag.source.window_id() {
            cx.defer(move |cx| remove_source(drag, cx));
            window.activate_window();
        }
        cx.notify();
    }
    fn released(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = cx.global::<Session>().drag else {
            return;
        };
        let bounds = Bounds::new(
            window.bounds().origin + event.position - drag.offset - point(px(LEFT), px(6.)),
            window.viewport_size(),
        );
        // The other strip's on_drop runs after capture, before this callback.
        cx.defer(move |cx| {
            if cx.global_mut::<Session>().drag.take().is_some() {
                open(vec![drag.tab], bounds, Some(drag), cx);
            }
        });
    }
}

fn remove_source(drag: Drag, cx: &mut App) {
    let _ = drag.source.update(cx, |browser, window, cx| {
        browser.remove(drag.tab, window, cx)
    });
}

fn label(tab: Tab, width: f32, selected: bool) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .w(px((width - 3.).max(1.)))
        .h(px(40.))
        .rounded_t_lg()
        .overflow_hidden()
        .whitespace_nowrap()
        .bg(rgba(match (cfg!(target_os = "macos"), selected) {
            (true, true) => 0xffffffdc,
            (true, false) => 0xffffff50,
            (false, true) => 0xffffffff,
            (false, false) => 0xe3e8f1ff,
        }))
        .child(div().size(px(12.)).rounded_full().bg(rgb(tab.color())))
        .child(tab.title())
}

#[cfg(target_os = "macos")]
fn glass_header(tab: Tab, strip: gpui::Div, toolbar: gpui::Div) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .bg(rgb(tab.color()))
        .child(
            gpui::canvas(
                |_, _, _| (),
                |bounds, (), window, _| {
                    #[cfg(test)]
                    {
                        assert_eq!(bounds.origin, Point::default());
                        assert_eq!(bounds.size.width, window.viewport_size().width);
                        assert!(bounds.size.height > px(HEIGHT));
                        assert!(bounds.size.height < window.viewport_size().height);
                    }
                    window.paint_native_glass(gpui::NativeGlass {
                        bounds,
                        radius: px(0.),
                        opacity: 1.,
                        dark: false,
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(strip)
        .child(toolbar)
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let here = window.window_handle().downcast::<Self>().unwrap();
        let drag = cx.global::<Session>().drag;
        let slot = drag.and_then(|d| d.slot.filter(|(w, _)| *w == here).map(|(_, i)| (i, d.tab)));
        let width = self.width(
            window,
            slot.is_some_and(|(_, tab)| !self.tabs.contains(&tab)),
        );
        let mut tabs = self.tabs.clone();
        if let Some(d) = drag {
            tabs.retain(|t| *t != d.tab);
        }
        if let Some((i, tab)) = slot {
            tabs.insert(i.min(tabs.len()), tab);
        }
        let now = cx.background_executor().now();
        let decay = (-25. * (now - self.last).as_secs_f32()).exp();
        self.last = now;
        let mut strip = div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(HEIGHT))
            .when(!cfg!(target_os = "macos"), |bar| bar.bg(rgb(0xd3dce9)))
            .on_drag_move(cx.listener(Self::moved))
            .on_drop(cx.listener(Self::dropped));
        let mut positions = Vec::new();
        let mut floating = None;
        for (i, &tab) in tabs.iter().enumerate() {
            let goal = LEFT + i as f32 * width;
            if let Some(d) = drag.filter(|d| d.tab == tab) {
                let x = (window.mouse_position().x - d.offset.x)
                    .as_f32()
                    .clamp(LEFT, LEFT + (tabs.len() - 1) as f32 * width);
                positions.push((tab, x));
                floating = Some(
                    label(tab, width, true)
                        .bg(rgb(0xffffff))
                        .absolute()
                        .top(px(6.))
                        .left(px(x))
                        .shadow_md(),
                );
                continue;
            }
            let old = self
                .positions
                .iter()
                .find(|(t, _)| *t == tab)
                .map_or(goal, |(_, x)| *x);
            let mut x = goal + (old - goal) * decay;
            if (x - goal).abs() > 0.3 {
                window.request_animation_frame();
            } else {
                x = goal;
            }
            positions.push((tab, x));
            strip = strip.child(
                label(tab, width, slot.is_none() && self.selected == tab)
                    .id(("tab", tab.0))
                    .absolute()
                    .top(px(6.))
                    .left(px(x))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xf4f7fa)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = tab;
                        cx.notify();
                    }))
                    .on_drag(tab, move |_, offset, _, cx| {
                        cx.global_mut::<Session>().drag = Some(Drag {
                            tab,
                            source: here,
                            offset,
                            slot: Some((here, i)),
                        });
                        cx.new(|_| Empty)
                    }),
            );
        }
        self.positions = positions;
        strip = strip.children(floating);
        let end = LEFT + tabs.len() as f32 * width;
        strip = strip
            .child(
                div()
                    .absolute()
                    .left(px(end))
                    .top(px(7.))
                    .size(px(34.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .id("add")
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xf4f7fa)))
                    .child("+")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let s = cx.global_mut::<Session>();
                        let tab = Tab(s.next);
                        s.next += 1;
                        this.tabs.push(tab);
                        this.selected = tab;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left(px(end + 36.))
                    .right_0()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            );
        let preview = drag
            .filter(|d| d.source == here && d.slot.is_none())
            .map(|d| {
                let origin = window.mouse_position() - d.offset;
                deferred(
                    div()
                        .absolute()
                        .left(origin.x)
                        .top(origin.y)
                        .w(px(300.))
                        .rounded_lg()
                        .shadow_lg()
                        .overflow_hidden()
                        .bg(rgb(0xffffff))
                        .child(label(d.tab, 303., true))
                        .child(
                            div()
                                .h(px(142.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgb(d.tab.color()))
                                .text_color(rgb(0xffffff))
                                .text_2xl()
                                .child(d.tab.title()),
                        ),
                )
                .beyond_window()
            });
        let active = slot
            .map(|(_, tab)| tab)
            .or_else(|| tabs.contains(&self.selected).then_some(self.selected))
            .or_else(|| tabs.first().copied());
        let toolbar = div()
            .m_2()
            .px_4()
            .py_2()
            .rounded_full()
            .bg(rgba(if cfg!(target_os = "macos") {
                0xffffff90
            } else {
                0xf0f3f8ff
            }))
            .child("Drag a tab out to detach  ·  Drop onto a tab bar to merge  ·  Esc to cancel");
        let page = div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(0xffffff))
            .text_3xl()
            .when_some(active, |body, tab| {
                body.bg(rgb(tab.color())).child(tab.title())
            });
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x213047))
            .text_sm()
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::released))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::released));
        #[cfg(target_os = "macos")]
        let root = root.child(glass_header(
            active.unwrap_or(self.selected),
            strip,
            toolbar,
        ));
        #[cfg(not(target_os = "macos"))]
        let root = root.child(strip).child(toolbar);
        root.child(page).children(preview)
    }
}

fn open(tabs: Vec<Tab>, bounds: Bounds<Pixels>, from: Option<Drag>, cx: &mut App) {
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                traffic_light_position: Some(point(px(13.), px(16.))),
                ..Default::default()
            }),
            app_owns_titlebar_drag: true,
            window_min_size: Some(size(px(480.), px(300.))),
            ..Default::default()
        },
        move |_, cx| {
            cx.new(|cx| {
                cx.observe_global::<Session>(|_, cx| cx.notify()).detach();
                Browser {
                    selected: tabs[0],
                    tabs,
                    positions: vec![],
                    last: cx.background_executor().now(),
                }
            })
        },
    );
    cx.spawn(async move |cx| {
        opening.await?;
        if let Some(drag) = from {
            cx.update(|cx| remove_source(drag, cx));
        }
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}
fn main() {
    gpui_platform::application().run(|cx| {
        cx.set_global(Session {
            next: 4,
            drag: None,
        });
        cx.observe_keystrokes(|event, window, cx| {
            if event.keystroke.key == "escape" && cx.stop_active_drag(window) {
                cx.global_mut::<Session>().drag = None;
            }
        })
        .detach();
        cx.on_window_closed(|cx, id| {
            if cx
                .global::<Session>()
                .drag
                .is_some_and(|d| d.source.window_id() == id)
            {
                cx.global_mut::<Session>().drag = None;
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(900.), px(540.)), cx);
        open((0..4).map(Tab).collect(), bounds, None, cx);
        cx.activate(true);
    });
}

#[gpui::test]
fn detach_and_merge(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Session {
            next: 2,
            drag: None,
        });
        open(
            vec![Tab(0), Tab(1)],
            Bounds::new(Point::default(), size(px(600.), px(400.))),
            None,
            cx,
        );
    });
    cx.run_until_parked();
    let first = cx.windows()[0];
    let drag = |handle, end| {
        let mut input = gpui::VisualTestContext::from_window(handle, cx);
        let left = MouseButton::Left;
        input.simulate_mouse_down(point(px(100.), px(20.)), left, Default::default());
        input.simulate_mouse_move(point(px(115.), px(20.)), left, Default::default());
        input.simulate_mouse_move(end, left, Default::default());
        input.simulate_mouse_up(end, left, Default::default());
        input.run_until_parked();
    };
    drag(first, point(px(850.), px(150.)));
    assert_eq!(cx.windows().len(), 2);
    let second = cx.windows().into_iter().find(|w| *w != first).unwrap();
    let origin = |handle: gpui::AnyWindowHandle| {
        handle
            .update(&mut cx.clone(), |_, window, _| window.bounds().origin)
            .unwrap()
    };
    let end = origin(first) + point(px(340.), px(20.)) - origin(second);
    drag(second, end);
    assert_eq!(cx.windows(), [first]);
    cx.update(|cx| {
        let view = first.downcast::<Browser>().unwrap().read(cx).unwrap();
        assert_eq!(view.tabs, [Tab(1), Tab(0)]);
        assert_eq!(view.selected, Tab(0));
    });
    // Let the surviving tab finish sliding into its new slot.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    first
        .update(&mut cx.clone(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    drag(first, point(px(355.), px(20.)));
    cx.update(|cx| {
        let view = first.downcast::<Browser>().unwrap().read(cx).unwrap();
        assert_eq!(view.tabs, [Tab(0), Tab(1)]);
        assert_eq!(view.selected, Tab(1));
    });
}
