use crate::{
    AppContext, Context, DragMoveEvent, Empty, InteractiveElement, IntoElement, MouseButton,
    Render, StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext, Window, div,
    point, px, size,
};

#[derive(Default)]
struct Strip {
    moves: Vec<f32>,
    drops: Vec<u32>,
    releases: usize,
}
impl Render for Strip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("tabs")
            .w_full()
            .h(px(40.))
            .on_drag(42u32, |_, _, _, cx| cx.new(|_| Empty))
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<u32>, _, _| {
                this.moves.push(e.event.position.x.as_f32())
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.releases += 1),
            )
            .on_drop(cx.listener(|this, value: &u32, _, _| this.drops.push(*value)))
    }
}

#[crate::test]
fn cross_window_drag(cx: &mut TestAppContext) {
    let [source, target] = [0., 300.].map(|x| {
        let handle = cx.open_window(size(px(200.), px(120.)), |_, _| Strip::default());
        cx.test_window(handle.into()).0.lock().bounds.origin.x = px(x);
        cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        handle
    });
    let mut input = VisualTestContext::from_window(source.into(), cx);
    let pos = |x| point(px(x), px(15.));
    let left = MouseButton::Left;
    let start = |input: &mut VisualTestContext| {
        input.simulate_mouse_down(pos(10.), left, Default::default());
        input.simulate_mouse_move(pos(25.), left, Default::default());
        input.simulate_mouse_move(pos(330.), left, Default::default());
    };
    start(&mut input);
    input.simulate_mouse_up(pos(340.), left, Default::default());
    cx.update(|cx| {
        let view = target.read(cx).unwrap();
        assert_eq!(view.moves, [30.]);
        assert_eq!(view.drops, [42]);
        assert_eq!(view.releases, 0);
        assert!(source.read(cx).unwrap().drops.is_empty());
        assert!(!cx.has_active_drag() && cx.fast_drag.is_none());
    });
    start(&mut input);
    input.simulate_mouse_move(pos(50.), left, Default::default());
    input.simulate_mouse_up(pos(50.), left, Default::default());
    cx.update(|cx| {
        assert_eq!(source.read(cx).unwrap().drops, [42]);
        assert_eq!(target.read(cx).unwrap().drops, [42]);
        assert!(
            cx.windows[target.window_id()]
                .as_ref()
                .unwrap()
                .fast_pointer_outside
        );
    });

    // A native drag can leave the last entered surface and end on the
    // desktop without another motion over an application window.
    start(&mut input);
    input.simulate_mouse_move(point(px(-1.), px(-1.)), left, Default::default());
    input.simulate_mouse_up(point(px(-1.), px(-1.)), left, Default::default());
    cx.update(|cx| {
        assert_eq!(source.read(cx).unwrap().drops, [42]);
        assert_eq!(target.read(cx).unwrap().drops, [42]);
        assert!(!cx.has_active_drag() && cx.fast_drag.is_none());
    });

    start(&mut input);
    source
        .update(cx, |_, window, cx| assert!(cx.stop_active_drag(window)))
        .unwrap();
    input.simulate_mouse_up(pos(330.), left, Default::default());
    cx.update(|cx| {
        assert!(cx.fast_drag.is_none());
        assert_eq!(target.read(cx).unwrap().drops, [42]);
    });
    start(&mut input);
    source
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.update(|cx| assert!(!cx.has_active_drag() && cx.fast_drag.is_none()));
}
