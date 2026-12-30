//! cargo run -p gpui_perf --example safari
//! Safari-style window with local page mockups. No networking or web engine.
extern crate gpui_fast as gpui;
extern crate gpui_platform_fast as gpui_platform;

use gpui::Instant;
use gpui::{
    App, Bounds, Context, DragMoveEvent, Empty, Global, MouseButton, MouseUpEvent, Pixels, Point,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, deferred, div, point,
    prelude::*, px, rgb, rgba, size,
};

const INSET: f32 = 2.;
const GROUP_HEIGHT: f32 = 36.;
const CONTROL: f32 = GROUP_HEIGHT - INSET * 2.;
const GROUP_TOP: f32 = 8.;
const LEFT: f32 = 207. + INSET;
const RIGHT: f32 = 124. + INSET;
const HEIGHT: f32 = 52.;
const SWITCH_SECONDS: f32 = 0.14;
const THUMB_HEIGHT: f32 = 187.;
const TITLES: [&str; 5] = [
    "百度一下，你就知道",
    "Google",
    "Apple",
    "GitHub · Change is constant",
    "Start Page",
];
const DOMAINS: [&str; 5] = [
    "baidu.com",
    "google.com.hk",
    "apple.com",
    "github.com",
    "Favorites",
];

#[derive(Clone, Copy, PartialEq, Debug)]
struct Tab(usize);
impl Tab {
    fn site(self) -> usize {
        self.0 % 5
    }
    fn title(self) -> &'static str {
        TITLES[self.site()]
    }
    fn domain(self) -> &'static str {
        DOMAINS[self.site()]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Sidebar,
    Share,
    Overview,
    Reader,
    Sites,
    Address,
    Search,
    Browse,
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
    opening: Option<(Tab, Instant)>,
    switching: Option<(Instant, f32)>,
    overview: f32,
    hovered: Option<Tab>,
    panel: Option<Panel>,
    history: Vec<Tab>,
    section: Option<&'static str>,
}

impl Browser {
    fn switch_tab(&mut self, tab: Tab, cx: &App) {
        let from = self.tabs.iter().position(|t| *t == self.selected);
        let to = self.tabs.iter().position(|t| *t == tab);
        self.select(tab);
        if from != to && !cx.reduce_motion() && self.overview == 0. {
            let offset = if to > from { 24. } else { -24. };
            self.switching = Some((cx.background_executor().now(), offset));
        }
    }

    fn select(&mut self, tab: Tab) {
        self.switching = None;
        if self.selected != tab {
            self.history.push(self.selected);
            self.selected = tab;
        }
        self.panel = None;
        self.hovered = None;
        self.section = None;
    }
    fn add(&mut self, site: usize, cx: &mut Context<Self>) {
        let session = cx.global_mut::<Session>();
        let tab = Tab(session.next * 5 + site);
        session.next += 1;
        self.tabs.push(tab);
        self.opening = Some((tab, cx.background_executor().now()));
        self.select(tab);
    }
    fn back(&mut self) {
        if self.panel.take().is_some() || self.section.take().is_some() {
            return;
        }
        if let Some(tab) = self.history.pop() {
            self.selected = tab;
            self.switching = None;
        }
        self.hovered = None;
    }
    fn index(&self, tab: Tab, window: &Window) -> usize {
        let count = self.tabs.len() + usize::from(!self.tabs.contains(&tab));
        let rail = Rail::new(window, count);
        let x = window.mouse_position().x.as_f32() - LEFT;
        ((x / rail.step) as usize).min(count - 1)
    }
    fn remove(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| *t == tab) else {
            return;
        };
        self.tabs.remove(i);
        self.history.retain(|t| *t != tab);
        self.hovered = None;
        self.panel = None;
        if self.tabs.is_empty() {
            window.remove_window();
            return;
        }
        if self.selected == tab {
            self.switching = None;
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
        self.select(*tab);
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
            window.bounds().origin + event.position
                - drag.offset
                - point(px(LEFT), px(GROUP_TOP + INSET)),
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

struct Rail {
    width: f32,
    step: f32,
    bonus: f32,
}
impl Rail {
    fn new(window: &Window, count: usize) -> Self {
        let width = (window.viewport_size().width.as_f32() - LEFT - RIGHT).max(1.);
        let step = width / count.max(1) as f32;
        Self {
            width,
            step,
            bonus: (step * 0.46).min(78.),
        }
    }
}

const SIDEBAR: &str =
    "M5 4H19Q22 4 22 7V17Q22 20 19 20H5Q2 20 2 17V7Q2 4 5 4ZM9 4V20M5 8H6M5 11H6M5 14H6";
const BACK: &str = "M15 4L7 12L15 20";
const SHARE: &str =
    "M8 8H6Q4 8 4 10V20Q4 22 6 22H18Q20 22 20 20V10Q20 8 18 8H16M12 15V1M7 6L12 1L17 6";
const PLUS: &str = "M4 12H20M12 4V20";
const OVERVIEW: &str = "M8 17H5Q3 17 3 15V5Q3 3 5 3H15Q17 3 17 5V8M10 8H19Q21 8 21 10V19Q21 21 19 21H10Q8 21 8 19V10Q8 8 10 8Z";
const SEARCH: &str = "M17 10A7 7 0 1 1 3 10A7 7 0 1 1 17 10M15 15L21 21";
const BAG: &str =
    "M5 8H19Q20 8 20 10V20Q20 22 18 22H6Q4 22 4 20V10Q4 8 5 8ZM8 8V6A4 4 0 0 1 16 6V8";
const READER: &str = "M2 6H22M2 12H22M2 18H14";
const APPLE: &str = "M16 1C16 4 14 6 11 6C11 3 14 1 16 1ZM20 8C15 11 18 16 21 17C19 22 17 24 14 22Q12 21 10 22C6 25 2 17 2 12C2 7 6 5 10 7C13 9 15 4 20 8Z";
const CAT: &str = "M12 1A11 11 0 0 0 8 22V19C5 20 5 17 3 16Q5 15 6 17Q7 18 9 17L10 16Q4 15 5 10L6 8L6 5L10 7H14L18 5L18 8L19 10Q20 15 14 16Q16 17 16 19V22A11 11 0 0 0 12 1Z";

fn icon(path: &'static str, side: f32) -> gpui::Svg {
    let style = if matches!(path, APPLE | CAT) {
        "fill='black'"
    } else {
        "stroke='black' fill='none' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'"
    };
    vector(path, side, style)
}

fn vector(path: &str, side: f32, style: &str) -> gpui::Svg {
    gpui::svg().data(format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path {style} d='{path}'/></svg>").as_bytes()).size(px(side)).text_color(rgb(0x222222)).flex_none()
}

fn row() -> gpui::Div {
    div().flex().items_center()
}
fn pill() -> gpui::Div {
    row()
        .justify_center()
        .rounded_full()
        .bg(rgb(0xffffff))
        .border_1()
        .border_color(rgb(0xe7e7e7))
}
fn google(scale: f32) -> gpui::Div {
    row()
        .text_size(px(scale))
        .font_weight(gpui::FontWeight::MEDIUM)
        .children(
            ["G", "o", "o", "g", "l", "e"]
                .into_iter()
                .zip([0x4285f4, 0xea4335, 0xfbbc05, 0x4285f4, 0x34a853, 0xea4335])
                .map(|(c, color)| div().text_color(rgb(color)).child(c)),
        )
}
fn favicon(tab: Tab) -> gpui::Div {
    let base = row().flex_none().size(px(16.)).justify_center();
    match tab.site() {
        0 => base
            .rounded_sm()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x303ad8))
            .flex_col()
            .justify_center()
            .child(
                row().gap(px(0.6)).children(
                    [3., 4., 4., 3.]
                        .into_iter()
                        .map(|h| div().w(px(2.5)).h(px(h)).rounded_full().bg(rgb(0x303ad8))),
                ),
            )
            .child(
                row()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(0x303ad8))
                    .text_color(rgb(0xffffff))
                    .w(px(12.))
                    .h(px(9.))
                    .text_size(px(7.))
                    .child("du"),
            ),
        1 => base.rounded_full().bg(rgb(0xffffff)).relative().children(
            [
                ("M4 7A9 9 0 0 1 18 5", 0xea4335),
                ("M4 7Q1 12 4 17", 0xfbbc05),
                ("M4 17A9 9 0 0 0 18 19", 0x34a853),
                ("M18 19Q21 17 21 12H13", 0x4285f4),
            ]
            .into_iter()
            .map(|(path, color)| {
                vector(path, 13., "stroke='black' fill='none' stroke-width='4'")
                    .absolute()
                    .text_color(rgb(color))
            }),
        ),
        2 => base
            .rounded_full()
            .bg(rgb(0xffffff))
            .child(icon(APPLE, 11.)),
        3 => base.child(icon(CAT, 16.)),
        _ => base.child(icon(OVERVIEW, 14.)),
    }
}

fn preview(tab: Tab) -> gpui::Div {
    scaled_preview(tab, 1.)
}

fn scaled_preview(tab: Tab, scale: f32) -> gpui::Div {
    let unit = |v: f32| px(v * scale);
    let mut thumb = div()
        .h(unit(THUMB_HEIGHT))
        .w_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .bg(rgb(0xf6f6f8));
    thumb =
        match tab.site() {
            1 => thumb
                .bg(rgb(0xffffff))
                .child(
                    row()
                        .w_full()
                        .px(unit(4.))
                        .h(unit(12.))
                        .justify_between()
                        .text_size(unit(3.5))
                        .child("About     Store")
                        .child(
                            row().gap(unit(4.)).child("Gmail    Images    ⠿").child(
                                div()
                                    .rounded_full()
                                    .px(unit(4.))
                                    .py(unit(1.))
                                    .bg(rgb(0x1268d9))
                                    .text_color(rgb(0xffffff))
                                    .child("Sign in"),
                            ),
                        ),
                )
                .child(div().mt(unit(40.)).mb(unit(5.)).child(google(19. * scale)))
                .child(
                    pill()
                        .w(unit(154.))
                        .h(unit(10.))
                        .justify_between()
                        .px(unit(4.))
                        .shadow_sm()
                        .child(icon(PLUS, 4. * scale))
                        .child(div().text_size(unit(3.)).child("✦  AI Mode")),
                )
                .child(
                    row()
                        .mt(unit(5.))
                        .gap(unit(4.))
                        .text_size(unit(3.4))
                        .children(["Google Search", "I’m Feeling Lucky"].into_iter().map(
                            |title| {
                                div()
                                    .py(unit(2.))
                                    .px(unit(4.))
                                    .bg(rgb(0xf7f8f9))
                                    .rounded_sm()
                                    .child(title)
                            },
                        )),
                )
                .child(
                    div()
                        .mt(unit(4.))
                        .text_size(unit(3.))
                        .text_color(rgb(0x526394))
                        .child("Google offered in:   中文   English"),
                ),
            3 => thumb
                .bg(rgb(0x11182a))
                .text_color(rgb(0xffffff))
                .justify_center()
                .child(icon(CAT, 30. * scale).text_color(rgb(0xffffff)))
                .child("Build together."),
            2 => thumb
                .justify_center()
                .child(icon(APPLE, 24. * scale))
                .child("iPhone"),
            _ => thumb
                .justify_center()
                .child(favicon(tab))
                .child(tab.title()),
        };
    div()
        .w(unit(280.))
        .bg(rgb(0xffffff))
        .rounded(unit(18.))
        .border_1()
        .border_color(rgba(0x00000024))
        .shadow_lg()
        .overflow_hidden()
        .child(thumb)
        .child(
            div()
                .px(unit(12.))
                .py(unit(8.))
                .text_size(unit(13.))
                .line_height(unit(17.))
                .child(tab.title())
                .child(
                    div()
                        .text_color(rgb(0x818181))
                        .text_size(unit(12.))
                        .child(tab.domain()),
                ),
        )
}

fn group(id: &'static str, width: f32) -> gpui::Div {
    pill()
        .debug_selector(|| id.into())
        .absolute()
        .top(px(GROUP_TOP))
        .w(px(width))
        .h(px(GROUP_HEIGHT))
        .justify_between()
        .px(px(INSET - 1.)) // The pill already has a 1pt border.
}

// Defer above the dismissal layer and let GPUI fit the popup to the viewport.
fn below(align: gpui::Anchor, height: f32, border: f32, content: impl IntoElement) -> gpui::Div {
    use gpui::{Anchor, AnchoredPositionMode, anchored};
    let origin = div().absolute().top(px(-border)).w_0();
    let origin = match align {
        Anchor::TopRight => origin.right(px(-border)),
        Anchor::TopCenter => origin.left(gpui::relative(0.5)),
        _ => origin.left(px(-border)),
    };
    origin.child(deferred(
        anchored()
            .position_mode(AnchoredPositionMode::Local)
            .attach(
                Bounds::new(Point::default(), size(px(0.), px(height))),
                Anchor::BottomCenter,
            )
            .anchor(align)
            .offset(point(px(0.), px(7.)))
            .snap_to_window_with_margin(px(8.))
            .child(content),
    ))
}

fn pulsing_icon(path: &'static str, progress: f32) -> gpui::Svg {
    let scale = 1. - 0.20 * (progress * std::f32::consts::PI).sin();
    icon(path, 19.).with_transformation(gpui::Transformation::scale(size(scale, scale)))
}

fn button(
    id: &'static str,
    graphic: gpui::Svg,
    cx: &Context<Browser>,
    action: fn(&mut Browser, &mut Context<Browser>),
) -> gpui::Stateful<gpui::Div> {
    row()
        .id(id)
        .debug_selector(|| id.into())
        .relative()
        .justify_center()
        .size(px(CONTROL))
        .rounded_full()
        .cursor_pointer()
        .hover(|s| s.bg(rgba(0x0000000d)))
        .active(|s| s.bg(rgba(0x00000022)))
        .child(graphic)
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
            cx.notify();
        }))
}

impl Browser {
    fn toggle(&mut self, panel: Panel) {
        self.panel = (self.panel != Some(panel)).then_some(panel);
        self.hovered = None;
    }

    fn pages(&self, window: &Window, opening: f32, cx: &Context<Self>) -> gpui::Div {
        if self.overview == 0. {
            let page = self
                .content(self.selected, 1., cx)
                .debug_selector(|| "active-page".into());
            if let Some((start, offset)) = self.switching {
                let remaining = 1. - (self.last - start).as_secs_f32() / SWITCH_SECONDS;
                return page
                    .relative()
                    .left(px(offset * remaining.powi(3)))
                    .opacity(1. - 0.35 * remaining.powi(2));
            }
            return page.when(
                self.opening.is_some_and(|(tab, _)| tab.site() == 4),
                |page| page.opacity(opening).mt(px(18. * (1. - opening).powi(2))),
            );
        }
        let viewport = window.viewport_size();
        let w = viewport.width.as_f32().max(1.);
        let h = (viewport.height.as_f32() - HEIGHT).max(1.);
        let count = self.tabs.len() + 1;
        let cols = ((count as f32 * w / h).sqrt().ceil() as usize).clamp(1, count);
        let rows = count.div_ceil(cols);
        let gap = 18_f32.min(h / (rows as f32 * 6.));
        let card_width = ((w * 0.89 + gap) / cols as f32 - gap)
            .min(((h - 72. - (rows - 1) as f32 * gap * 1.8) / rows as f32) / 0.66)
            .max(1.);
        let stride = card_width + gap;

        let left = (w - (stride * cols as f32 - gap)) / 2.;
        let current = self
            .tabs
            .iter()
            .position(|t| *t == self.selected)
            .unwrap_or(0);
        let cell = |i: usize| ((i % cols) as f32 * stride, (i / cols) as f32);
        let (focus_x, focus_y) = cell(current);
        // Project one grid through a zoom centered on the selected page. At full
        // zoom the page fills the viewport and its neighbours are offscreen.
        let t = 1. - (1. - self.overview).powi(3);
        let scale = 1. / (1. + (w / card_width - 1.) * t);
        let zoom = w * scale / card_width;
        let width = w * scale;
        let body = h * scale;
        let header = 24. * zoom;
        let radius = 12. * zoom;
        let height = (header + body) * (1. - t) + width * 0.66 * t;
        let row_stride = height + gap * 1.8 * zoom;
        let mut pages = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(0xe2e0e1));
        for index in 0..count {
            let (gx, gy) = cell(index);
            let x = (gx - focus_x + (left + focus_x) * t) * zoom;
            let top = (gy - focus_y) * row_stride + (60. * zoom + focus_y * row_stride) * t
                - header * (1. - t);
            if x >= w || x + width <= 0. || top >= h || top + height <= 0. {
                continue;
            }
            let frame = div()
                .absolute()
                .left(px(x))
                .top(px(top))
                .w(px(width))
                .rounded(px(radius * t))
                .overflow_hidden()
                .flex()
                .flex_col();
            let Some(&tab) = self.tabs.get(index) else {
                pages = pages.child(
                    frame
                        .id("overview-add")
                        .debug_selector(|| "overview-add".into())
                        .h(px(height))
                        .bg(rgb(0xcccacb))
                        .hover(|s| s.bg(rgb(0xc0bec0)))
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(icon(PLUS, 28. * zoom))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.add(4, cx);
                            cx.notify()
                        })),
                );
                continue;
            };
            let page = self.content(tab, scale, cx);
            let card = frame
                .id(("page", tab.0))
                .debug_selector(|| format!("page-{}", tab.0))
                .h(px(height))
                .bg(rgb(0xffffff))
                .child(
                    row()
                        .h(px(header))
                        .flex_none()
                        .justify_center()
                        .gap(px(5. * zoom))
                        .px(px(22. * zoom))
                        .text_size(px(11. * zoom))
                        .child(favicon(tab))
                        .child(div().truncate().child(tab.title())),
                )
                .child(page)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .id(("card", tab.0))
                        .debug_selector(|| format!("card-{}", tab.0))
                        .occlude()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select(tab);
                            cx.notify()
                        })),
                )
                .child(
                    row()
                        .absolute()
                        .left(px(3. * zoom))
                        .top_0()
                        .size(px(header))
                        .justify_center()
                        .id(("close-card", tab.0))
                        .debug_selector(|| format!("close-card-{}", tab.0))
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0x00000012)))
                        .child(icon("M6 6L18 18M6 18L18 6", 13. * zoom))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.remove(tab, w, cx);
                            this.panel = Some(Panel::Overview);
                        })),
                );
            pages = pages.child(card);
        }
        pages
    }

    fn content(&self, tab: Tab, scale: f32, cx: &Context<Self>) -> gpui::Div {
        let unit = |v: f32| px(v * scale);
        let page = div()
            .text_size(unit(13.))
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .bg(rgb(0xffffff));
        if tab.site() == 4 {
            return page
                .bg(rgb(0xf5f5f7))
                .pt(unit(32.))
                .child(div().text_size(unit(24.)).child("Favorites"))
                .child(
                    row()
                        .id("favorites-grid")
                        .overflow_y_scroll()
                        .min_h_0()
                        .w_full()
                        .p(unit(24.))
                        .gap(unit(16.))
                        .justify_center()
                        .flex_wrap()
                        .children((0..4).map(|site| {
                            div()
                                .id(("favorite", site))
                                .cursor_pointer()
                                .child(scaled_preview(Tab(site), scale))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add(site, cx);
                                    cx.notify()
                                }))
                        })),
                );
        }
        if tab.site() == 2 {
            let nav = row()
                .w_full()
                .flex_none()
                .h(unit(44.))
                .px(unit(20.))
                .justify_between()
                .text_size(unit(12.))
                .text_color(rgb(0x333333))
                .child(icon(APPLE, 17. * scale))
                .children(
                    [
                        "Store",
                        "Mac",
                        "iPad",
                        "iPhone",
                        "Watch",
                        "Vision",
                        "AirPods",
                        "TV & Home",
                        "Entertainment",
                        "Accessories",
                        "Support",
                    ]
                    .into_iter()
                    .map(|name| {
                        div()
                            .id(name)
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .hover(|s| s.text_color(rgb(0x0071e3)))
                            .child(name)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.section = Some(name);
                                cx.notify()
                            }))
                    }),
                )
                .child(
                    button("search", icon(SEARCH, 19. * scale), cx, |b, _| {
                        b.toggle(Panel::Search)
                    })
                    .size(unit(CONTROL))
                    .children(self.menu(Panel::Search, cx)),
                )
                .child(
                    button("bag", icon(BAG, 19. * scale), cx, |b, _| {
                        b.section = Some("Your bag is empty.")
                    })
                    .size(unit(CONTROL)),
                );
            let product = self.section.unwrap_or("iPhone");
            let phones = row().mt(unit(44.)).gap(unit(8.)).children(
                [0x394858, 0xd8d5cc, 0xa2b6d1].into_iter().map(|color| {
                    div()
                        .w(unit(156.))
                        .h(unit(318.))
                        .rounded(unit(30.))
                        .bg(rgb(color))
                        .border_2()
                        .border_color(rgba(0x00000024))
                        .shadow_lg()
                        .p(unit(8.))
                        .child(
                            row()
                                .w(unit(76.))
                                .h(unit(76.))
                                .rounded(unit(22.))
                                .shadow_md()
                                .bg(rgba(0xffffff30))
                                .justify_center()
                                .gap(unit(4.))
                                .children((0..2).map(|_| {
                                    div()
                                        .size(unit(30.))
                                        .rounded_full()
                                        .bg(rgb(0x10141c))
                                        .border_2()
                                        .border_color(rgb(0x67696b))
                                        .shadow_sm()
                                })),
                        )
                        .child(
                            div()
                                .mt(unit(50.))
                                .mx_auto()
                                .w(unit(28.))
                                .text_color(rgba(0x00000050))
                                .child(icon(APPLE, 28. * scale).text_color(rgba(0x00000050))),
                        )
                }),
            );
            return page.child(nav).child(div().id("store-page").size_full().overflow_y_scroll().bg(rgb(0xf5f5f7))
                .child(div().flex().flex_col().items_center().pt(unit(14.)).text_size(unit(14.))
                .child("Lease a new iPhone with low monthly payments and options at the end of your term.")
                .child(div().mt(unit(82.)).text_size(unit(52.)).font_weight(gpui::FontWeight::SEMIBOLD).child(product))
                .when(product=="iPhone",|s|s.child(phones))));
        }
        let dark = tab.site() == 3;
        page.pt(unit(108.))
            .gap(unit(20.))
            .when(dark, |s| {
                s.bg(rgb(0x101729))
                    .text_color(rgb(0xffffff))
                    .child(icon(CAT, 58. * scale).text_color(rgb(0xffffff)))
                    .child(div().text_size(unit(30.)).child("Build together."))
            })
            .when(tab.site() == 1, |s| s.child(google(78. * scale)))
            .when(tab.site() == 0, |s| {
                s.child(
                    div()
                        .text_size(unit(30.))
                        .text_color(rgb(0x293ae5))
                        .child("百度一下，你就知道"),
                )
            })
            .child(
                pill()
                    .id("browse")
                    .debug_selector(|| "browse".into())
                    .relative()
                    .children(self.menu(Panel::Browse, cx))
                    .w(unit(460.))
                    .h(unit(48.))
                    .px(unit(16.))
                    .justify_between()
                    .text_color(rgb(0x555555))
                    .shadow_sm()
                    .cursor_pointer()
                    .child(icon(SEARCH, 18. * scale))
                    .child("Browse favorites")
                    .child(icon(PLUS, 18. * scale))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle(Panel::Browse);
                        cx.notify()
                    })),
            )
    }

    fn menu(&self, panel: Panel, cx: &Context<Self>) -> Option<gpui::Div> {
        if self.panel != Some(panel) {
            return None;
        }
        use gpui::Anchor;
        let align = match panel {
            Panel::Reader => Anchor::TopRight,
            Panel::Sidebar => Anchor::TopLeft,
            _ => Anchor::TopCenter,
        };
        let menu = div()
            .debug_selector(|| "menu".into())
            .w(px(260.))
            .p_2()
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgb(0xe3e3e3))
            .rounded(px(16.))
            .shadow_lg()
            .occlude();
        let item = || {
            row()
                .gap_2()
                .p_2()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xeef3fa)))
        };
        let menu = match panel {
            Panel::Sidebar => menu
                .child(div().p_2().text_color(rgb(0x777777)).child("Open Tabs"))
                .children(self.tabs.iter().copied().map(|t| {
                    item()
                        .id(("side", t.0))
                        .child(favicon(t))
                        .child(t.title())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_tab(t, cx);
                            cx.notify()
                        }))
                })),
            Panel::Sites | Panel::Address | Panel::Search | Panel::Browse => menu
                .child(div().p_2().child("Favorites"))
                .children((0..4).map(|site| {
                    item()
                        .id(("favorite", site))
                        .child(favicon(Tab(site)))
                        .child(DOMAINS[site])
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.add(site, cx);
                            cx.notify()
                        }))
                })),
            Panel::Share => menu.child(
                item()
                    .id("copy")
                    .child(icon(SHARE, 16.))
                    .child("Copy Link")
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(format!(
                            "https://{}",
                            this.selected.domain()
                        )));
                        this.panel = None;
                        cx.notify()
                    })),
            ),
            Panel::Reader => menu.child(div().p_2().child(self.selected.domain())).child(
                item()
                    .id("detach")
                    .child("Move Tab to New Window")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.panel = None;
                        let mut bounds = window.bounds();
                        bounds.origin += point(px(32.), px(32.));
                        let d = Drag {
                            source: window.window_handle().downcast::<Browser>().unwrap(),
                            tab: this.selected,
                            offset: Point::default(),
                            slot: None,
                        };
                        open(vec![this.selected], bounds, Some(d), cx);
                        cx.notify()
                    })),
            ),
            Panel::Overview => return None,
        };
        let border = if matches!(panel, Panel::Reader | Panel::Address | Panel::Browse) {
            1.
        } else {
            0.
        };
        let height = if panel == Panel::Browse { 48. } else { CONTROL };
        Some(below(
            align,
            height,
            border,
            menu.id("panel").max_h(px(268.)).overflow_y_scroll(),
        ))
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let here = window.window_handle().downcast::<Self>().unwrap();
        let drag = cx.global::<Session>().drag;
        let mut tabs = self.tabs.clone();
        if let Some(d) = drag {
            tabs.retain(|t| *t != d.tab);
            if let Some((w, i)) = d.slot
                && w == here
            {
                tabs.insert(i.min(tabs.len()), d.tab);
            }
        }
        let rail = Rail::new(window, tabs.len());
        let bonus = if tabs.contains(&self.selected) {
            rail.bonus
        } else {
            0.
        };
        let normal = (rail.width - bonus) / tabs.len().max(1) as f32;
        let now = cx.background_executor().now();
        let elapsed = (now - self.last).as_secs_f32();
        self.last = now;
        let reduce = cx.reduce_motion();
        let decay = if reduce { 0. } else { (-25. * elapsed).exp() };
        let opening = self.opening.map_or(1., |(_, start)| {
            ((now - start).as_secs_f32() / 0.20).min(1.)
        });
        if reduce
            || opening >= 1.
            || drag.is_some()
            || self.opening.is_some_and(|(tab, _)| tab != self.selected)
        {
            self.opening = None;
        }
        let opening = if self.opening.is_some() { opening } else { 1. };
        // Reverse from the current position when the user toggles mid-flight.
        let target = if self.panel == Some(Panel::Overview) {
            1.
        } else {
            0.
        };
        if self.overview != target {
            let step = if reduce {
                1.
            } else if self.overview == 0. || self.overview == 1. {
                // Idle time before the click is not part of the transition.
                0.01
            } else {
                elapsed / if target == 1. { 0.18 } else { 0.125 }
            };
            self.overview += (target - self.overview).clamp(-step, step);
        }
        if reduce
            || drag.is_some()
            || self.panel == Some(Panel::Overview)
            || self
                .switching
                .is_some_and(|(start, _)| (now - start).as_secs_f32() >= SWITCH_SECONDS)
        {
            self.switching = None;
        }
        if self.overview != target || self.opening.is_some() || self.switching.is_some() {
            window.request_animation_frame();
        }
        let overview = self.overview;
        let mut strip = div()
            .absolute()
            .left(px(LEFT - INSET))
            .top(px(GROUP_TOP))
            .w(px(rail.width + 2. * INSET))
            .h(px(GROUP_HEIGHT))
            .rounded_full()
            .bg(rgb(0xe9e9e9))
            .on_drag_move(cx.listener(Self::moved))
            .on_drop(cx.listener(Self::dropped));
        let mut goal = 0.;
        let mut positions = Vec::new();
        let mut selected_label = None;
        let mut floating = None;

        for (i, tab) in tabs.into_iter().enumerate() {
            let active = tab == self.selected;
            let width = normal + if active { bonus } else { 0. };
            let over = self.hovered == Some(tab) && drag.is_none() && self.panel.is_none();
            let moving = drag.filter(|d| d.tab == tab);
            let old = self
                .positions
                .iter()
                .find(|(t, _)| *t == tab)
                .map_or(goal, |(_, x)| *x);
            let x = if let Some(d) = moving {
                ((window.mouse_position().x - d.offset.x).as_f32() - LEFT)
                    .clamp(0., (rail.width - width).max(0.))
            } else if (old - goal).abs() * decay > 0.3 {
                window.request_animation_frame();
                goal + (old - goal) * decay
            } else {
                goal
            };
            positions.push((tab, x));
            goal += width;
            // Unfold from the trailing edge without changing the layout of siblings.
            let enter = if self.opening.is_some_and(|(t, _)| t == tab) {
                opening
            } else {
                1.
            };
            let inset = (width - CONTROL).max(0.) * (1. - enter).powi(3);
            let width = width - inset;
            let label = row()
                .opacity((enter * 2.).min(1.))
                .absolute()
                .left(px(x + inset + INSET))
                .top(px(INSET))
                .w(px(width))
                .h(px(CONTROL))
                .rounded_full()
                .overflow_hidden()
                .justify_center()
                .gap(px(5.))
                .px(px(if width > 90. { 18. } else { 3. }))
                .when(active || moving.is_some(), |s| {
                    s.bg(rgb(0xffffff)).border_1().border_color(rgb(0xdcdcdc))
                })
                .when(over && !active, |s| s.bg(rgb(0xdcdcdc)))
                .child(favicon(tab))
                .when(width > 62., |s| {
                    s.child(
                        div()
                            .truncate()
                            .child(if active { tab.domain() } else { tab.title() }),
                    )
                });
            if moving.is_some() {
                floating = Some(label.shadow_md());
                continue;
            }
            let label = label
                .id(("tab", tab.0))
                .debug_selector(|| format!("tab-{}", tab.0))
                .when(over && !active, |label| {
                    label.child(below(
                        gpui::Anchor::TopLeft,
                        CONTROL,
                        0.,
                        preview(tab).debug_selector(|| "preview".into()),
                    ))
                })
                .when(active, |label| {
                    label
                        .children(self.menu(Panel::Reader, cx))
                        .children(self.menu(Panel::Address, cx))
                })
                .cursor_pointer()
                .when(over && width > 60., |s| {
                    s.child(
                        row()
                            .absolute()
                            .left(px(9.))
                            .size(px(13.))
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(0x242424))
                            .text_color(rgb(0xffffff))
                            .id(("close", tab.0))
                            .child(icon("M6 6L18 18M6 18L18 6", 10.).text_color(rgb(0xffffff)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.remove(tab, window, cx)
                            })),
                    )
                })
                .when(active && width > 96., |s| {
                    s.child(
                        row()
                            .absolute()
                            .right(px(9.))
                            .id("reader")
                            .debug_selector(|| "reader".into())
                            .text_color(rgb(0x777777))
                            .child(icon(READER, 13.).text_color(rgb(0x888888)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle(Panel::Reader);
                                cx.notify()
                            })),
                    )
                })
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.hovered = Some(tab)
                    } else if this.hovered == Some(tab) {
                        this.hovered = None
                    }
                    cx.notify()
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.selected == tab {
                        this.toggle(Panel::Address)
                    } else {
                        this.switch_tab(tab, cx)
                    }
                    cx.notify()
                }))
                .on_drag(tab, move |_, offset, _, cx| {
                    cx.global_mut::<Session>().drag = Some(Drag {
                        tab,
                        source: here,
                        offset,
                        slot: Some((here, i)),
                    });
                    cx.new(|_| Empty)
                });
            if active {
                selected_label = Some(label.occlude());
            } else {
                strip = strip.child(label);
            }
        }
        self.positions = positions;
        let chrome = div()
            .relative()
            .w_full()
            .h(px(HEIGHT))
            .flex_none()
            .bg(rgb(0xffffff))
            .border_b_1()
            .border_color(rgb(0xe5e5e5))
            .on_mouse_down(MouseButton::Left, |e, w, _| {
                // Leave the controls and tab drag gestures to GPUI.
                if e.position.x >= px(96.)
                    && (px(GROUP_TOP)..px(GROUP_TOP + GROUP_HEIGHT)).contains(&e.position.y)
                {
                    return;
                }
                if e.click_count == 2 {
                    w.zoom_window()
                } else {
                    w.start_window_move()
                }
            });
        #[cfg(target_os = "macos")]
        let chrome = chrome.child(
            gpui::canvas(
                |_, _, _| (),
                |bounds, (), w, _| {
                    w.paint_native_glass(gpui::NativeGlass {
                        bounds,
                        radius: px(0.),
                        opacity: 1.,
                        dark: false,
                    })
                },
            )
            .absolute()
            .inset_0(),
        );
        let chrome = chrome
            .child(
                group("left-group", 2. * CONTROL + 2. * INSET)
                    .left(px(96.))
                    .child(
                        button("sidebar", icon(SIDEBAR, 19.), cx, |b, _| {
                            b.toggle(Panel::Sidebar)
                        })
                        .children(self.menu(Panel::Sidebar, cx)),
                    )
                    .child(
                        button("sites", icon("M5 9L12 16L19 9", 13.), cx, |b, _| {
                            b.toggle(Panel::Sites)
                        })
                        .children(self.menu(Panel::Sites, cx)),
                    ),
            )
            .child(
                group("back-group", GROUP_HEIGHT)
                    .left(px(167.))
                    .child(button("back", icon(BACK, 19.), cx, |b, _| b.back())),
            )
            .child(strip.children(selected_label).children(floating))
            .child(
                group("right-group", 112.)
                    .right(px(8.))
                    .child(
                        button("share", icon(SHARE, 19.), cx, |b, _| b.toggle(Panel::Share))
                            .children(self.menu(Panel::Share, cx)),
                    )
                    .child(button("new", pulsing_icon(PLUS, opening), cx, |b, cx| {
                        b.add(4, cx)
                    }))
                    .child(button(
                        "overview",
                        pulsing_icon(OVERVIEW, overview),
                        cx,
                        |b, _| b.toggle(Panel::Overview),
                    )),
            );
        let detached = drag
            .filter(|d| d.source == here && d.slot.is_none())
            .map(|d| {
                let origin = window.mouse_position() - d.offset;
                deferred(preview(d.tab).absolute().left(origin.x).top(origin.y)).beyond_window()
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x242424))
            .text_size(px(13.))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::released))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::released))
            .child(chrome)
            .child(self.pages(window, opening, cx))
            .when(self.panel.is_some_and(|p| p != Panel::Overview), |s| {
                s.child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.panel = None;
                        cx.notify()
                    }),
                ))
            })
            .children(detached)
    }
}
fn open(tabs: Vec<Tab>, bounds: Bounds<Pixels>, from: Option<Drag>, cx: &mut App) {
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                traffic_light_position: Some(point(px(19.), px(19.))),
                ..Default::default()
            }),
            app_owns_titlebar_drag: true,
            window_min_size: Some(size(px(680.), px(340.))),
            ..Default::default()
        },
        move |_, cx| {
            cx.new(|cx| {
                cx.observe_global::<Session>(|_, cx| cx.notify()).detach();
                Browser {
                    selected: tabs.get(2).copied().unwrap_or(tabs[0]),
                    hovered: None,
                    panel: None,
                    history: vec![],
                    section: None,
                    tabs,
                    positions: vec![],
                    last: cx.background_executor().now(),
                    opening: None,
                    switching: None,
                    overview: 0.,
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
            next: 1,
            drag: None,
        });
        cx.observe_keystrokes(|event, window, cx| {
            if event.keystroke.key != "escape" {
                return;
            }
            if cx.stop_active_drag(window) {
                cx.global_mut::<Session>().drag = None;
            }
            if let Some(handle) = window.window_handle().downcast::<Browser>() {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |browser, _, cx| {
                        browser.panel = None;
                        browser.hovered = None;
                        cx.notify();
                    });
                });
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
        let bounds = Bounds::centered(None, size(px(1012.), px(640.)), cx);
        open((0..4).map(Tab).collect(), bounds, None, cx);
        cx.activate(true);
    });
}

#[gpui::test]
fn safari_interactions(cx: &mut gpui::TestAppContext) {
    let handle = test_window(cx);
    let browser = handle.downcast::<Browser>().unwrap();
    let mut input = gpui::VisualTestContext::from_window(handle, cx);
    let pos = |x| point(px(x), px(26.));
    let click = |input: &mut gpui::VisualTestContext, x| {
        input.simulate_click(pos(x), Default::default());
        input.run_until_parked();
    };
    input.simulate_mouse_move(pos(430.), None, Default::default());
    input.run_until_parked();
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().hovered, Some(Tab(1))));
    click(&mut input, 430.);
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().selected, Tab(1)));
    click(&mut input, 184.);
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().selected, Tab(2)));
    click(&mut input, 114.);
    cx.update(|cx| assert!(browser.read(cx).unwrap().panel == Some(Panel::Sidebar)));
    input.simulate_click(point(px(550.), px(310.)), Default::default());
    input.run_until_parked();
    click(&mut input, 948.);
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().tabs.len(), 5));
    click(&mut input, 983.);
    cx.update(|cx| assert!(browser.read(cx).unwrap().panel == Some(Panel::Overview)));
}

#[cfg(test)]
fn test_window(cx: &mut gpui::TestAppContext) -> gpui::AnyWindowHandle {
    cx.update(|cx| {
        cx.set_global(Session {
            next: 1,
            drag: None,
        });
        open(
            (0..4).map(Tab).collect(),
            Bounds::new(Point::default(), size(px(1012.), px(640.))),
            None,
            cx,
        );
    });
    cx.run_until_parked();
    cx.windows()[0]
}
#[gpui::test]
fn safari_detach_and_merge(cx: &mut gpui::TestAppContext) {
    let first = test_window(cx);
    let drag = |handle, start: Point<Pixels>, end| {
        let mut input = gpui::VisualTestContext::from_window(handle, cx);
        let left = MouseButton::Left;
        input.simulate_mouse_down(start, left, Default::default());
        input.simulate_mouse_move(start + point(px(12.), px(0.)), left, Default::default());
        input.simulate_mouse_move(end, left, Default::default());
        input.simulate_mouse_up(end, left, Default::default());
        input.run_until_parked();
    };
    drag(first, point(px(430.), px(26.)), point(px(1150.), px(180.)));
    assert_eq!(cx.windows().len(), 2);
    let second = cx.windows().into_iter().find(|h| *h != first).unwrap();
    let origin = |h: gpui::AnyWindowHandle| {
        h.update(&mut cx.clone(), |_, w, _| w.bounds().origin)
            .unwrap()
    };
    drag(
        second,
        point(px(420.), px(26.)),
        origin(first) + point(px(255.), px(26.)) - origin(second),
    );
    assert_eq!(cx.windows(), [first]);
    cx.update(|cx| {
        let browser = first.downcast::<Browser>().unwrap().read(cx).unwrap();
        assert_eq!(browser.tabs, [Tab(1), Tab(0), Tab(2), Tab(3)]);
        assert_eq!(browser.selected, Tab(1));
    });
}

#[gpui::test]
fn reader_menu_tracks_selected_tab_after_resize(cx: &mut gpui::TestAppContext) {
    let handle = test_window(cx);
    let browser = handle.downcast::<Browser>().unwrap();
    let mut input = gpui::VisualTestContext::from_window(handle, cx);
    let click = |input: &mut gpui::VisualTestContext, x, y| {
        input.simulate_click(point(px(x), px(y)), Default::default());
        input.run_until_parked();
    };
    click(&mut input, 280., 26.);
    click(&mut input, 419., 26.);
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().selected, Tab(0)));
    cx.update(|cx| assert!(browser.read(cx).unwrap().panel == Some(Panel::Reader)));
    input.simulate_resize(size(px(700.), px(480.)));
    input.run_until_parked();
    // Only the resized menu under the first tab covers this point.
    click(&mut input, 132., 110.);
    assert_eq!(cx.windows().len(), 2);
    cx.update(|cx| assert!(!browser.read(cx).unwrap().tabs.contains(&Tab(0))));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn toolbar_geometry(cx: &mut gpui::TestAppContext) {
    let handle = test_window(cx);
    let mut input = gpui::VisualTestContext::from_window(handle, cx);
    for (group, buttons) in [
        ("left-group", &["sidebar", "sites"][..]),
        ("back-group", &["back"][..]),
        ("right-group", &["share", "new", "overview"][..]),
    ] {
        let frame = input.debug_bounds(group).unwrap();
        let mut gap = None;
        let mut right = frame.left();
        for (index, id) in buttons.iter().enumerate() {
            let button = input.debug_bounds(id).unwrap();
            assert_eq!(button.size, size(px(CONTROL), px(CONTROL)));
            assert_eq!(button.top() - frame.top(), px(INSET));
            assert_eq!(frame.bottom() - button.bottom(), px(INSET));
            let space = button.left() - right;
            if index == 0 {
                assert_eq!(space, px(INSET));
            } else {
                assert_eq!(space, *gap.get_or_insert(space));
            }
            right = button.right();
        }
        assert_eq!(frame.right() - right, px(INSET));
    }
    for id in ["sidebar", "sites", "share", "tab-2", "reader", "search"] {
        let b = input.debug_bounds(id).unwrap();
        input.simulate_click(b.center(), Default::default());
        input.run_until_parked();
        let bounds = input.debug_bounds("menu").unwrap();
        let target = if id == "reader" {
            input.debug_bounds("tab-2").unwrap()
        } else {
            b
        };
        assert_eq!(bounds.top(), target.bottom() + px(7.), "{id}");
        let left = match id {
            "reader" => target.right() - bounds.size.width,
            "sidebar" => target.left(),
            _ => target.center().x - bounds.size.width / 2.,
        };
        let expected = left.clamp(px(8.), px(1004.) - bounds.size.width);
        assert!(
            (bounds.left() - expected).abs() <= px(0.5),
            "{id}: {bounds:?} vs {expected:?}"
        );
        input.simulate_click(point(px(50.), px(320.)), Default::default());
        input.run_until_parked();
        assert!(input.debug_bounds("menu").is_none());
    }
    for id in ["tab-0", "tab-1", "tab-3"] {
        let b = input.debug_bounds(id).unwrap();
        input.simulate_mouse_move(b.center(), None, Default::default());
        input.run_until_parked();
        let preview = input.debug_bounds("preview").unwrap();
        assert_eq!(preview.top(), b.bottom() + px(7.));
        assert!((preview.left() - b.left().min(px(724.))).abs() <= px(0.5));
    }
    let google = input.debug_bounds("tab-1").unwrap();
    input.simulate_click(google.center(), Default::default());
    input.run_until_parked();
    let bar = input.debug_bounds("browse").unwrap();
    input.simulate_click(bar.center(), Default::default());
    input.run_until_parked();
    let menu = input.debug_bounds("menu").unwrap();
    assert_eq!(bar.center().x, menu.center().x);
    assert_eq!(menu.top(), bar.bottom() + px(7.));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn favorites_fit_a_short_window_and_accept_clicks(cx: &mut gpui::TestAppContext) {
    let handle = test_window(cx);
    let mut input = gpui::VisualTestContext::from_window(handle, cx);
    input.simulate_resize(size(px(680.), px(340.)));
    input.run_until_parked();
    for id in ["tab-1", "browse"] {
        let bounds = input.debug_bounds(id).expect(id);
        input.simulate_click(bounds.center(), Default::default());
        input.run_until_parked();
    }
    let menu = input.debug_bounds("menu").unwrap();
    let bar = input.debug_bounds("browse").unwrap();
    assert!(
        menu.top() >= px(8.) && menu.bottom() <= px(332.),
        "{menu:?}"
    );
    assert!(
        menu.bottom() <= bar.top() || menu.top() >= bar.bottom(),
        "{menu:?} vs {bar:?}"
    );
    input.simulate_click(menu.origin + point(px(50.), px(62.)), Default::default());
    input.run_until_parked();
    assert!(input.debug_bounds("menu").is_none());
    cx.update(|cx| {
        assert_eq!(
            handle
                .downcast::<Browser>()
                .unwrap()
                .read(cx)
                .unwrap()
                .tabs
                .len(),
            5
        )
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn toolbar_animations(cx: &mut gpui::TestAppContext) {
    let handle = test_window(cx);
    let browser = handle.downcast::<Browser>().unwrap();
    let mut input = gpui::VisualTestContext::from_window(handle, cx);
    let click = |input: &mut gpui::VisualTestContext, id| {
        let bounds = input.debug_bounds(id).expect(id);
        input.simulate_click(bounds.center(), Default::default());
        input.run_until_parked();
    };
    let frame = |ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        handle
            .update(&mut cx.clone(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
        cx.update(|cx| browser.read(cx).unwrap().overview)
    };
    click(&mut input, "new");
    let start = input.debug_bounds("tab-9").unwrap();
    frame(80);
    let middle = input.debug_bounds("tab-9").unwrap();
    frame(140);
    let end = input.debug_bounds("tab-9").unwrap();
    assert!(start.size.width < middle.size.width && middle.size.width < end.size.width);
    assert_eq!(start.right(), end.right());
    click(&mut input, "overview");
    let entering = frame(70);
    let shrinking = input.debug_bounds("page-9").unwrap();
    // Every visible page shares one scale, with space between neighbours.
    let left = input.debug_bounds("page-0").unwrap();
    let above = input.debug_bounds("page-1").unwrap();
    assert!((left.size.width - shrinking.size.width).abs() <= px(1.));
    assert!(left.right() < above.left());
    assert!(above.bottom() < shrinking.top());
    assert!(0. < entering && entering < 1.);
    click(&mut input, "overview");
    let exiting = frame(28);
    assert!(0. < exiting && exiting < entering);
    assert!(input.debug_bounds("page-9").unwrap().size.width > shrinking.size.width);
    assert_eq!(frame(250), 0.);
    click(&mut input, "overview");
    assert_eq!(frame(180), 1.);
    let card = input.debug_bounds("card-1").unwrap();
    click(&mut input, "card-1");
    frame(95);
    let expanding = input.debug_bounds("page-1").unwrap();
    assert!(expanding.size.width > card.size.width && expanding.size.width < px(1012.));
    assert_eq!(frame(125), 0.);
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().selected, Tab(1)));
    cx.update(|cx| cx.set_reduce_motion(true));
    click(&mut input, "overview");
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().overview, 1.));
    input.simulate_resize(size(px(680.), px(340.)));
    input.run_until_parked();
    let add = input.debug_bounds("overview-add").unwrap();
    assert!(add.bottom() <= px(340.) && add.right() <= px(680.));
    click(&mut input, "close-card-0");
    cx.update(|cx| assert_eq!(browser.read(cx).unwrap().tabs.len(), 4));
    click(&mut input, "overview-add");
    cx.update(|cx| {
        let browser = browser.read(cx).unwrap();
        assert_eq!(browser.tabs.len(), 5);
        assert!(browser.opening.is_none());
        assert_eq!(browser.overview, 0.);
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn tab_switch_reverses_and_settles(cx: &mut gpui::TestAppContext) {
    let handle = test_window(cx);
    let mut input = gpui::VisualTestContext::from_window(handle, cx);
    let click = |input: &mut gpui::VisualTestContext, id| {
        let tab = input.debug_bounds(id).expect(id);
        input.simulate_click(tab.center(), Default::default());
        input.run_until_parked();
        input.debug_bounds("active-page").unwrap().left()
    };
    let advance = |ms| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        handle
            .update(&mut cx.clone(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    };
    let left = click(&mut input, "tab-0");
    assert!(left < px(0.));
    advance(60);
    let mid = input.debug_bounds("active-page").unwrap().left();
    assert!(mid > left && mid < px(0.));
    assert!(click(&mut input, "tab-3") > px(0.));
    advance(150);
    assert_eq!(input.debug_bounds("active-page").unwrap().left(), px(0.));
    cx.update(|cx| cx.set_reduce_motion(true));
    assert_eq!(click(&mut input, "tab-0"), px(0.));
}
