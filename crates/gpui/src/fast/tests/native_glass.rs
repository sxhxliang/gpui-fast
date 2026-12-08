//! Native material boundaries survive retained scene replay.

#[test]
fn rounded_clips_survive_a_native_glass_boundary_and_cached_replay() {
    use crate::fast::rounded_clip::{ClipOperation, Shape, record};
    use crate::{
        Bounds, ContentMask, Corners, NativeGlass, Quad, ScaledPixels, Scene, point, px, size,
    };

    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(40.)));
    let scaled = bounds.scale(2.);
    let shape = Shape {
        bounds: scaled,
        radii: Corners::all(ScaledPixels(12.)).map(|radius| size(*radius, *radius)),
    };
    let quad = Quad {
        bounds: scaled,
        content_mask: ContentMask { bounds: scaled },
        ..Default::default()
    };
    let glass = NativeGlass {
        bounds,
        radius: px(6.),
        opacity: 1.,
        dark: false,
    };
    let mut scene = Scene::default();
    scene.push_layer(scaled);
    record(&mut scene, ClipOperation::Begin(shape));
    scene.insert_primitive(quad);
    scene.begin_native_glass(glass);
    scene.insert_primitive(quad);
    record(&mut scene, ClipOperation::End);
    scene.pop_layer();
    scene.finish();

    let assert_surfaces = |scene: &Scene| {
        assert_eq!(scene.native_glass, Some(glass));
        assert!(scene.quads.is_empty());
        assert_eq!(scene.polychrome_sprites.len(), 1);
        let foreground = scene.native_foreground.as_ref().unwrap();
        assert!(foreground.quads.is_empty());
        assert_eq!(foreground.polychrome_sprites.len(), 1);
        assert!(foreground.native_glass.is_none());
    };
    assert_surfaces(&scene);
    let mut cached = Scene::default();
    cached.replay(0..scene.len(), &scene);
    cached.finish();
    assert_surfaces(&cached);
}

#[test]
fn native_glass_splits_document_and_controls_and_survives_cached_replay() {
    use crate::{Bounds, ContentMask, NativeGlass, Quad, Scene, point, px, size};
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(40.)));
    let scaled = bounds.scale(2.);
    let quad = Quad {
        bounds: scaled,
        content_mask: ContentMask { bounds: scaled },
        ..Default::default()
    };
    let glass = NativeGlass {
        bounds,
        radius: px(20.),
        opacity: 0.75,
        dark: false,
    };
    let mut scene = Scene::default();
    scene.push_layer(scaled);
    scene.insert_primitive(quad);
    let cached_start = scene.len();
    scene.begin_native_glass(glass);
    scene.push_layer(scaled);
    scene.insert_primitive(quad);
    scene.pop_layer();
    // Deferred menu painting must also stay above the native material.
    scene.insert_primitive(quad);
    scene.pop_layer();
    scene.finish();
    assert_eq!(scene.quads.len(), 1);
    assert_eq!(scene.native_foreground.as_ref().unwrap().quads.len(), 2);
    assert_eq!(scene.native_glass, Some(glass));

    let mut cached = Scene::default();
    cached.push_layer(scaled);
    cached.insert_primitive(quad);
    cached.replay(cached_start..scene.len(), &scene);
    cached.finish();
    assert_eq!(cached.quads.len(), 1);
    assert_eq!(cached.native_glass, Some(glass));
    assert_eq!(cached.native_foreground.as_ref().unwrap().quads.len(), 2);
    cached.clear();
    cached.insert_primitive(quad);
    assert!(cached.native_foreground.is_none());
    assert!(cached.native_glass.is_none());
    assert_eq!(cached.quads.len(), 1);
}

#[test]
fn multiple_native_glass_panes_keep_their_controls_in_paint_order() {
    use crate::{Bounds, ContentMask, NativeGlass, Quad, Scene, point, px, size};
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(40.)));
    let scaled = bounds.scale(2.);
    let quad = Quad {
        bounds: scaled,
        content_mask: ContentMask { bounds: scaled },
        ..Default::default()
    };
    let toolbar = NativeGlass {
        bounds,
        radius: px(20.),
        opacity: 1.,
        dark: false,
    };
    let search = NativeGlass {
        bounds: Bounds::new(point(px(30.), px(30.)), size(px(400.), px(300.))),
        radius: px(24.),
        opacity: 0.8,
        dark: true,
    };
    let mut scene = Scene::default();
    scene.insert_primitive(quad);
    let start = scene.len();
    scene.begin_native_glass(toolbar);
    scene.insert_primitive(quad);
    let search_start = scene.len();
    scene.begin_native_glass(search);
    scene.insert_primitive(quad);
    // Deferred popups belong above the topmost glass pane.
    scene.insert_primitive(quad);
    scene.finish();

    let assert_layers = |scene: &Scene| {
        assert_eq!(scene.quads.len(), 1);
        assert_eq!(scene.native_glass, Some(toolbar));
        let controls = scene.native_foreground.as_ref().unwrap();
        assert_eq!(controls.quads.len(), 1);
        assert_eq!(controls.native_glass, Some(search));
        let results = controls.native_foreground.as_ref().unwrap();
        assert_eq!(results.quads.len(), 2);
        assert!(results.native_foreground.is_none());
    };
    assert_layers(&scene);
    let mut cached = Scene::default();
    cached.insert_primitive(quad);
    cached.replay(start..scene.len(), &scene);
    cached.finish();
    assert_layers(&cached);

    // Replaying only cached search into a freshly painted toolbar must also
    // preserve the second material boundary.
    cached.clear();
    cached.insert_primitive(quad);
    cached.begin_native_glass(toolbar);
    cached.insert_primitive(quad);
    cached.replay(search_start..scene.len(), &scene);
    cached.finish();
    assert_layers(&cached);

    // Closing search leaves only the toolbar; closing both restores one scene.
    cached.clear();
    cached.begin_native_glass(toolbar);
    cached.insert_primitive(quad);
    assert!(
        cached
            .native_foreground
            .as_ref()
            .unwrap()
            .native_glass
            .is_none()
    );
    cached.clear();
    assert!(cached.native_foreground.is_none());
    assert!(cached.native_glass.is_none());
}
