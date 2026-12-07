#[allow(dead_code)]
#[path = "../src/content_evidence.rs"]
mod content_evidence;
// The production preparation and presentation code runs with one real upload
// context. Virtual presentation times make transition assertions deterministic.
#[allow(dead_code)]
#[path = "../src/lyric_motion.rs"]
mod lyric_motion;
#[allow(dead_code)]
#[path = "../src/native_view.rs"]
mod native_view;
#[allow(dead_code)]
#[path = "../src/prepared_presentation.rs"]
mod prepared_presentation;
#[allow(dead_code)]
#[path = "../src/qt_window.rs"]
mod qt_window;
#[path = "support/representative_viewports.rs"]
mod representative_viewports;
#[allow(dead_code)]
#[path = "../src/scene.rs"]
mod scene;
#[allow(dead_code)]
#[path = "../src/status_glyph.rs"]
mod status_glyph;
#[allow(dead_code)]
#[path = "../src/text_preparation.rs"]
mod text_preparation;

use gtk::prelude::*;
use native_view::NativeView;
use prepared_presentation::{PreparedContent, PreparedPresentation, PresentationPreparation};
use qt_window::{
    PaintNotification, PaintedFrame, PigmentCurrentsFrame, Rect, RenderFrame, Scene, SpriteKind,
    Window, WindowEvents,
};
use roonscape_renderer::{
    LayoutFlip, LayoutOffset, NowPlayingTitleFace, Presentation, PresentationBehavior,
    PresentationPalette, Rgb, StatusIndicatorSymbol, TypographySelection, Viewport,
    load_oled_protection_configuration, parse_snapshot, presentation_from_snapshot,
    register_packaged_fallback_fonts, select_capture_typography,
};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const BLACK: Rgb = Rgb {
    red: 0,
    green: 0,
    blue: 0,
};
const WHITE: Rgb = Rgb {
    red: 255,
    green: 255,
    blue: 255,
};

fn fixture(name: &str) -> Presentation {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../shared/fixtures/{name}.json")),
    )
    .unwrap();
    presentation_from_snapshot(&parse_snapshot(&source).unwrap()).unwrap()
}
fn dynamic_view(prepared: PreparedPresentation<'_>, revision: u64) -> NativeView<'_> {
    NativeView::new(prepared, revision, PresentationBehavior::Dynamic)
}
fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}
fn close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 0.001,
        "expected {expected}, got {actual}"
    );
}
fn progress_alpha(scene: &Scene<'_>) -> f32 {
    scene
        .sprites
        .iter()
        .find(|sprite| sprite.geometry.kind == SpriteKind::Progress)
        .unwrap()
        .geometry
        .color
        .alpha
}
fn graphics_complete(scene: &Scene<'_>) {
    close(scene.graphics.iter().map(|g| g.geometry.weight).sum(), 1.0);
}

fn pigment_frame(scene: &Scene<'_>) -> PigmentCurrentsFrame {
    assert_eq!(scene.graphics.len(), 1);
    scene.graphics[0].pigment_currents.unwrap()
}

fn pigment_currents_settle_on_pause(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let playing = fixture("playing");
    let mut paused = playing.clone();
    if let Presentation::NowPlaying(value) = &mut paused {
        let Presentation::NowPlaying(fixture) = fixture("paused") else {
            unreachable!();
        };
        value.status = fixture.status;
    }
    let prepared = preparation
        .prepare(&playing, Viewport::new(1280, 720), repository, true)
        .unwrap();
    let mut view = dynamic_view(prepared, 1);
    let initial = pigment_frame(&view.render(ms(0), true));
    let running = pigment_frame(&view.render(ms(2_000), true));
    assert!(running.seconds > initial.seconds + 1.0);
    assert!(running.live > 0.99);
    assert!(view.active(ms(2_000)));

    view.update(&paused, 2);
    let pause = pigment_frame(&view.render(ms(2_000), true));
    let slowing = pigment_frame(&view.render(ms(2_400), true));
    let nearly_stopped = pigment_frame(&view.render(ms(3_800), true));
    assert_eq!(pause, running);
    assert!(slowing.seconds > pause.seconds && slowing.seconds < pause.seconds + 0.4);
    assert!(slowing.live > 0.0 && slowing.live < pause.live);
    assert!(nearly_stopped.live > 0.0 && nearly_stopped.live < slowing.live);
    assert!(view.active(ms(3_800)));

    let stopped = pigment_frame(&view.render(ms(4_200), true));
    assert!(stopped.seconds > nearly_stopped.seconds);
    assert_eq!(stopped.live, 0.0);
    assert!(!view.active(ms(4_200)));
    let mut later = view.render(ms(8_000), true);
    later.apply_oled_protection(LayoutOffset::default(), 1.0, 0.35);
    assert_eq!(later.graphics[0].pigment_currents, Some(stopped));
    close(later.graphics[0].geometry.weight, 0.35);
    assert!(!view.active(ms(8_000)));

    view.update(&playing, 3);
    let resumed = pigment_frame(&view.render(ms(12_000), true));
    assert_eq!(resumed, stopped);
    assert!(view.active(ms(12_000)));
    let moving = pigment_frame(&view.render(ms(12_400), true));
    assert!(moving.seconds > stopped.seconds && moving.live > 0.0);
}

fn pigment_currents_keep_phase_during_content_changes(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let playing = fixture("playing");
    let viewport = Viewport::new(1280, 720);
    let prepared = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let mut uninterrupted = dynamic_view(prepared.clone(), 1);
    let mut view = dynamic_view(prepared.clone(), 1);
    uninterrupted.render(ms(0), true);
    view.render(ms(0), true);
    uninterrupted.render(ms(1_000), true);
    view.render(ms(1_000), true);

    let mut next_track = playing.clone();
    let Presentation::NowPlaying(next) = &mut next_track else {
        unreachable!()
    };
    next.title = Some("Next track, same artwork".into());
    let next = preparation
        .prepare(&next_track, viewport, repository, true)
        .unwrap();
    assert!(Arc::ptr_eq(
        prepared.pigment_currents.as_ref().unwrap(),
        next.pigment_currents.as_ref().unwrap()
    ));
    view.replace(next, &next_track, 2, ms(1_100), true);
    for time in [1_100, 1_220, 1_325] {
        assert_eq!(
            pigment_frame(&view.render(ms(time), true)),
            pigment_frame(&uninterrupted.render(ms(time), true))
        );
    }

    let mut with_lyrics = next_track.clone();
    let Presentation::NowPlaying(next) = &mut with_lyrics else {
        unreachable!()
    };
    let Presentation::NowPlaying(lyrics_fixture) = fixture("lyrics-reel-capacity") else {
        unreachable!()
    };
    next.lyrics = lyrics_fixture.lyrics;
    next.lyric_information = lyrics_fixture.lyric_information;
    next.playback_position_seconds = lyrics_fixture.playback_position_seconds;
    next.progress = lyrics_fixture.progress;
    next.album = None;
    for (presentation, start, composed) in
        [(&with_lyrics, 1_400, true), (&next_track, 2_000, false)]
    {
        let updated = preparation
            .prepare(presentation, viewport, repository, true)
            .unwrap();
        view.install(updated, ms(start), true);
        view.update(presentation, start);
        for time in [start, start + 110, start + 500] {
            let actual = view.render(ms(time), true);
            let reference = uninterrupted.render(ms(time), true);
            assert_eq!(pigment_frame(&actual), pigment_frame(&reference));
            if time == start + 500 {
                let actual_width = actual.graphics[0].geometry.artwork_bounds.width;
                let ordinary_width = reference.graphics[0].geometry.artwork_bounds.width;
                if composed {
                    assert!(actual_width < ordinary_width);
                } else {
                    close(actual_width, ordinary_width);
                }
            }
        }
    }

    // Even when Live Mode stages identical artwork under a new revision,
    // deterministic descriptors and the shared clock keep every graphic slot
    // phase-continuous with zero visual jump across departure and reveal.
    let mut restaged_track = next_track.clone();
    let Presentation::NowPlaying(restaged) = &mut restaged_track else {
        unreachable!()
    };
    restaged.title = Some("Third track, restaged identical artwork".into());
    restaged.artwork_revision = Some(restaged.artwork_revision.unwrap_or(0) + 1);
    let restaged_prepared = preparation
        .prepare(&restaged_track, viewport, repository, true)
        .unwrap();
    assert_eq!(
        prepared.pigment_currents.as_deref(),
        restaged_prepared.pigment_currents.as_deref()
    );
    view.replace(restaged_prepared, &restaged_track, 3, ms(2_600), true);
    for time in [2_600, 2_710, 2_825, 2_940] {
        let actual = view.render(ms(time), true);
        let reference = uninterrupted.render(ms(time), true);
        let expected = pigment_frame(&reference);
        if time == 2_710 {
            assert_eq!(actual.graphics.len(), 2);
            let weights: Vec<f32> = actual.graphics.iter().map(|g| g.geometry.weight).collect();
            assert!(weights.iter().all(|&weight| weight > 0.0));
            close(weights.into_iter().sum(), 1.0);
        }
        assert!(
            actual
                .graphics
                .iter()
                .all(|graphic| graphic.pigment_currents.as_ref() == Some(&expected)),
            "Every active graphics slot must keep identical Pigment Currents across restaged identical artwork"
        );
    }
}

fn pigment_currents_fallbacks(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    let viewport = Viewport::new(1280, 720);
    let mut prepare = |name| {
        preparation
            .prepare(&fixture(name), viewport, repository, true)
            .unwrap()
    };
    let playing = prepare("playing");
    assert!(
        playing.gradient.is_none(),
        "Pigment Currents presentations should skip eager static gradient LUT uploads"
    );
    let mut static_fixture =
        NativeView::new(playing.clone(), 1, PresentationBehavior::StaticFixture);
    let mut reduced = dynamic_view(playing, 1);
    let animated_scene = reduced.render(ms(0), true);
    assert!(animated_scene.graphics[0].pigment_currents.is_some());
    assert!(animated_scene.graphics[0].gradient.is_none());
    for scene in [
        static_fixture.render(ms(0), true),
        reduced.render(ms(225), false),
    ] {
        assert!(scene.graphics[0].pigment_currents.is_none());
        assert!(scene.graphics[0].gradient.is_some());
    }
    let missing = prepare("missing-artwork");
    assert!(
        missing.gradient.is_some(),
        "Static fallback without usable artwork must eagerly prepare the static gradient LUT"
    );

    for name in [
        "missing-artwork",
        "stopped",
        "disconnected",
        "authorization-required",
        "output-unavailable",
        "playing-empty",
        "paused-empty",
        "loading-empty",
    ] {
        let mut view = dynamic_view(prepare(name), 1);
        assert!(
            view.render(ms(0), true).graphics[0]
                .pigment_currents
                .is_none(),
            "{name}"
        );
    }

    let mut starting = dynamic_view(prepare("loading"), 1);
    let first = pigment_frame(&starting.render(ms(0), true));
    let later = pigment_frame(&starting.render(ms(1_000), true));
    assert!(later.seconds > first.seconds && later.live > 0.9);

    let eager_static = preparation
        .prepare_with_static_gradient(&fixture("playing"), viewport, repository, true, true)
        .unwrap();
    assert!(eager_static.gradient.is_some());
}

fn layout_flip_fades_the_whole_foreground(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let outgoing = fixture("playing");
    let mut incoming = outgoing.clone();
    let Presentation::NowPlaying(value) = &mut incoming else {
        panic!("expected Now Playing");
    };
    value.title = Some("Same album, next track".into());
    value.layout_flip = LayoutFlip::ArtworkRight;
    let mut prepare = |presentation: &Presentation| {
        preparation
            .prepare(presentation, viewport, repository, true)
            .unwrap()
    };
    let mut view = dynamic_view(prepare(&outgoing), 1);
    let before = view.render(ms(0), true);
    view.begin_departure(&incoming, ms(10), true);
    let art_weight = |scene: &Scene<'_>| {
        scene
            .graphics
            .iter()
            .filter(|graphic| graphic.geometry.artwork_bounds.width > 0.0)
            .map(|graphic| graphic.geometry.weight * graphic.geometry.artwork_opacity)
            .sum()
    };
    let assert_whole_fade = |scene: &Scene<'_>, full: &Scene<'_>| {
        graphics_complete(scene);
        assert!((0.49..0.51).contains(&art_weight(scene)));
        for (faded, original) in scene.sprites.iter().zip(&full.sprites) {
            if original.geometry.color.alpha > 0.0 {
                assert_eq!(faded.field, original.field);
                close(faded.geometry.bounds.x, original.geometry.bounds.x);
                assert!(
                    (0.49..0.51)
                        .contains(&(faded.geometry.color.alpha / original.geometry.color.alpha))
                );
            }
        }
        assert_eq!(scene.sprites.len(), full.sprites.len());
    };
    let art_id = before.graphics[0].artwork.as_ref().unwrap().identity();
    let departing = view.render(ms(122), true);
    assert_eq!(departing.graphics.len(), 1);
    assert_whole_fade(&departing, &before);
    let departing_evidence = content_evidence::Drawing::from_scene(&departing, true, Some(art_id));
    assert_eq!(departing_evidence.artwork.len(), 1);
    assert_eq!(departing_evidence.artwork[0].0, art_id);
    close(departing_evidence.artwork[0].1, art_weight(&departing));
    assert!(departing_evidence.ready);
    assert!(!view.departure_complete(ms(234), true));
    assert!(view.departure_complete(ms(235), true));
    let invisible = view.render(ms(235), true);
    assert_eq!(invisible.graphics.len(), 1);
    graphics_complete(&invisible);
    close(art_weight(&invisible), 0.0);
    let invisible_evidence = content_evidence::Drawing::from_scene(&invisible, true, Some(art_id));
    assert!(invisible_evidence.artwork.is_empty());
    assert!(!invisible_evidence.ready);
    assert!(
        invisible
            .sprites
            .iter()
            .all(|sprite| sprite.geometry.color.alpha == 0.0)
    );

    view.replace(prepare(&incoming), &incoming, 2, ms(235), true);
    let boundary = view.render(ms(235), true);
    close(art_weight(&boundary), 0.0);
    assert!(
        boundary
            .sprites
            .iter()
            .all(|sprite| sprite.geometry.color.alpha == 0.0)
    );
    let revealing = view.render(ms(347), true);
    let old = pigment_frame(&boundary);
    assert!(!old.mirrored);
    assert_eq!(old, pigment_frame(&invisible));
    let mut mirrored_weight = 0.0;
    for graphic in &revealing.graphics {
        let pigment = graphic.pigment_currents.unwrap();
        assert!(pigment.seconds > old.seconds);
        assert_eq!(
            pigment.seconds,
            revealing.graphics[0].pigment_currents.unwrap().seconds
        );
        if pigment.mirrored {
            mirrored_weight += graphic.geometry.weight;
        }
    }
    assert!((0.49..0.51).contains(&mirrored_weight));
    let settled = view.render(ms(460), true);
    assert!(pigment_frame(&settled).mirrored);
    assert_whole_fade(&revealing, &settled);
    let art = settled.graphics[0].geometry;
    assert!(art.artwork_bounds.x > before.graphics[0].geometry.artwork_bounds.x);
    assert!(art.plate_bounds.x > art.artwork_bounds.x);
    assert!(art.plate_bounds.y > art.artwork_bounds.y);
    assert_ne!(art.step_x, before.graphics[0].geometry.step_x);

    let mut reduced = dynamic_view(prepare(&outgoing), 1);
    reduced.render(ms(0), false);
    reduced.begin_departure(&incoming, ms(10), false);
    assert!(reduced.departure_complete(ms(10), false));
    let waiting = reduced.render(ms(300), false);
    close(art_weight(&waiting), 1.0);
    close(progress_alpha(&waiting), 1.0);
    close(
        waiting.graphics[0].geometry.artwork_bounds.x,
        before.graphics[0].geometry.artwork_bounds.x,
    );
    reduced.replace(prepare(&incoming), &incoming, 2, ms(300), false);
    let immediate = reduced.render(ms(300), false);
    close(art_weight(&immediate), 1.0);
    close(progress_alpha(&immediate), 1.0);
    close(
        immediate.graphics[0].geometry.artwork_bounds.x,
        art.artwork_bounds.x,
    );
    assert!(!reduced.active(ms(300)));

    let mut interrupted_reveal = dynamic_view(prepare(&outgoing), 1);
    interrupted_reveal.render(ms(0), true);
    interrupted_reveal.begin_departure(&incoming, ms(10), true);
    interrupted_reveal.replace(prepare(&incoming), &incoming, 2, ms(235), true);
    let revealing = interrupted_reveal.render(ms(347), true);
    let mut next = incoming.clone();
    if let Presentation::NowPlaying(value) = &mut next {
        value.title = Some("Another track".into());
    }
    interrupted_reveal.begin_departure(&next, ms(347), true);
    let retargeted = interrupted_reveal.render(ms(347), true);
    assert!(retargeted.graphics.len() <= 2);
    assert_whole_fade(&retargeted, &settled);
    close(progress_alpha(&retargeted), progress_alpha(&revealing));
    close(art_weight(&retargeted), art_weight(&revealing));
    let retiring = interrupted_reveal.render(ms(430), true);
    assert!(retiring.graphics.len() <= 2);
    assert!(progress_alpha(&retiring) < progress_alpha(&retargeted));
    assert!(art_weight(&retiring) < art_weight(&retargeted));

    let mut ordinary_then_flip = dynamic_view(prepare(&outgoing), 1);
    ordinary_then_flip.render(ms(0), true);
    let mut same_side = outgoing.clone();
    if let Presentation::NowPlaying(value) = &mut same_side {
        value.title = Some("Intermediate track".into());
    }
    ordinary_then_flip.begin_departure(&same_side, ms(10), true);
    ordinary_then_flip.replace(prepare(&same_side), &same_side, 2, ms(235), true);
    let ordinary_revealing = ordinary_then_flip.render(ms(347), true);
    close(progress_alpha(&ordinary_revealing), 1.0);
    close(art_weight(&ordinary_revealing), 1.0);
    ordinary_then_flip.begin_departure(&incoming, ms(347), true);
    let flip_started = ordinary_then_flip.render(ms(347), true);
    close(progress_alpha(&flip_started), 1.0);
    close(art_weight(&flip_started), 1.0);
    let flip_retiring = ordinary_then_flip.render(ms(430), true);
    assert!(progress_alpha(&flip_retiring) < 1.0);
    assert!(art_weight(&flip_retiring) < 1.0);

    let mut promoted_departure = dynamic_view(prepare(&outgoing), 1);
    promoted_departure.render(ms(0), true);
    promoted_departure.begin_departure(&same_side, ms(10), true);
    let before_promotion = promoted_departure.render(ms(210), true);
    close(progress_alpha(&before_promotion), 1.0);
    close(art_weight(&before_promotion), 1.0);
    promoted_departure.begin_departure(&incoming, ms(210), true);
    let at_promotion = promoted_departure.render(ms(210), true);
    close(progress_alpha(&at_promotion), 1.0);
    close(art_weight(&at_promotion), 1.0);
    assert!(!promoted_departure.departure_complete(ms(235), true));
    assert_eq!(promoted_departure.reveal_at(ms(210), true), ms(435));
    let mid_promoted = promoted_departure.render(ms(322), true);
    assert!((0.45..0.55).contains(&art_weight(&mid_promoted)));
    assert!((0.45..0.55).contains(&progress_alpha(&mid_promoted)));

    let idle = fixture("stopped");
    let mut idle_reveal_flip = dynamic_view(prepare(&outgoing), 1);
    idle_reveal_flip.render(ms(0), true);
    idle_reveal_flip.begin_departure(&idle, ms(10), true);
    idle_reveal_flip.replace(prepare(&idle), &idle, 2, ms(235), true);
    let mid_idle_crossfade = idle_reveal_flip.render(ms(347), true);
    assert!((0.49..0.51).contains(&art_weight(&mid_idle_crossfade)));
    assert!(
        mid_idle_crossfade
            .sprites
            .iter()
            .all(|sprite| sprite.geometry.color.alpha == 0.0)
    );
    idle_reveal_flip.begin_departure(&incoming, ms(347), true);
    let idle_departing = idle_reveal_flip.render(ms(347), true);
    close(art_weight(&idle_departing), art_weight(&mid_idle_crossfade));
    assert!(
        idle_departing
            .sprites
            .iter()
            .all(|sprite| sprite.geometry.color.alpha == 0.0)
    );
    close(art_weight(&idle_reveal_flip.render(ms(460), true)), 0.0);

    let mut incoming_without_timing = incoming.clone();
    if let Presentation::NowPlaying(value) = &mut incoming_without_timing {
        value.progress = None;
        value.timing_grace_active = true;
    }
    let mut grace = dynamic_view(prepare(&outgoing), 1);
    close(progress_alpha(&grace.render(ms(0), true)), 1.0);
    grace.begin_departure(&incoming_without_timing, ms(10), true);
    grace.replace(
        prepare(&incoming_without_timing),
        &incoming_without_timing,
        2,
        ms(235),
        true,
    );
    assert!((0.49..0.51).contains(&progress_alpha(&grace.render(ms(347), true))));
    close(progress_alpha(&grace.render(ms(460), true)), 1.0);

    let mut prepared = prepare(&outgoing);
    prepared.diagnostics = Some(preparation.diagnostics("Diagnostics").unwrap());
    let mut interrupted = dynamic_view(prepared, 1);
    let before = interrupted.render(ms(0), true);
    let overlay_texture = before
        .sprites
        .last()
        .unwrap()
        .texture
        .as_ref()
        .unwrap()
        .identity();
    interrupted.begin_departure(&incoming, ms(10), true);
    let midpoint = interrupted.render(ms(122), true);
    let overlay = midpoint
        .sprites
        .iter()
        .find(|sprite| {
            sprite
                .texture
                .as_ref()
                .is_some_and(|texture| texture.identity() == overlay_texture)
        })
        .unwrap();
    close(overlay.geometry.color.alpha, 1.0);
    let unavailable = fixture("disconnected");
    interrupted.begin_departure(&unavailable, ms(122), true);
    close(
        art_weight(&interrupted.render(ms(122), true)),
        art_weight(&midpoint),
    );
    interrupted.replace(
        preparation
            .prepare(&unavailable, viewport, repository, true)
            .unwrap(),
        &unavailable,
        3,
        ms(235),
        true,
    );
    close(art_weight(&interrupted.render(ms(235), true)), 0.0);
}

fn shifted_foreground_stays_visible(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use LayoutFlip::{ArtworkLeft, ArtworkRight};

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        for (name, layout_flip) in [
            ("paused", ArtworkLeft),
            ("loading", ArtworkLeft),
            ("lyrics-reel-capacity", ArtworkLeft),
            ("stopped", ArtworkLeft),
            ("paused", ArtworkRight),
            ("loading", ArtworkRight),
            ("lyrics-reel-capacity", ArtworkRight),
        ] {
            let mut presentation = fixture(name);
            if let Presentation::NowPlaying(value) = &mut presentation {
                value.layout_flip = layout_flip;
            }
            let prepared = preparation
                .prepare(&presentation, viewport, repository, true)
                .unwrap();
            let scene = dynamic_view(prepared, 1).render(ms(0), false);
            assert!(!scene.sprites.is_empty(), "{name} at {viewport:?}");
            for offset in [
                LayoutOffset { x: -18.0, y: -12.0 },
                LayoutOffset { x: 18.0, y: 12.0 },
            ] {
                let mut shifted = scene.clone();
                shifted.apply_oled_protection(offset, 1.0, 0.35);
                let inside = |left: f32, top: f32, right: f32, bottom: f32| {
                    assert!(
                        left >= 0.0
                            && top >= 0.0
                            && right <= viewport.width_px as f32
                            && bottom <= viewport.height_px as f32,
                        "{name} at {viewport:?} with {offset:?}: ({left}, {top}) to ({right}, {bottom})"
                    );
                };
                let translated = |before: Rect, after: Rect| {
                    close(after.x, before.x + offset.x as f32);
                    close(after.y, before.y + offset.y as f32);
                    close(after.width, before.width);
                    close(after.height, before.height);
                };

                for (before, after) in scene.graphics.iter().zip(&shifted.graphics) {
                    let (before, after) = (before.geometry, after.geometry);
                    close(after.weight, 0.35 * before.weight);
                    if before.artwork_bounds.width > 0.0 {
                        translated(before.artwork_bounds, after.artwork_bounds);
                        translated(before.plate_bounds, after.plate_bounds);
                        let plate = after.plate_bounds;
                        inside(
                            plate.x,
                            plate.y,
                            plate.x + plate.width,
                            plate.y + plate.height,
                        );
                        let art = after.artwork_bounds;
                        let shadow = 3.0 * after.shadow_radius;
                        inside(
                            art.x - shadow,
                            art.y + after.shadow_y - shadow,
                            art.x + art.width + shadow,
                            art.y + art.height + after.shadow_y + shadow,
                        );
                    }
                }
                for (before, after) in scene.sprites.iter().zip(&shifted.sprites) {
                    let (before, after) = (before.geometry, after.geometry);
                    translated(before.bounds, after.bounds);
                    translated(before.clip, after.clip);
                    close(after.dimming, 0.65);
                    let (bounds, clip) = (after.bounds, after.clip);
                    let left = bounds.x.max(clip.x);
                    let top = bounds.y.max(clip.y);
                    let right = (bounds.x + bounds.width).min(clip.x + clip.width);
                    let bottom = (bounds.y + bounds.height).min(clip.y + clip.height);
                    if left < right && top < bottom && after.color.alpha > 0.0 {
                        inside(left, top, right, bottom);
                    }
                }
            }
        }
    }
}

fn transitions(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("playing");
    let prepared = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let mut view = dynamic_view(prepared, 1);
    close(progress_alpha(&view.render(ms(0), true)), 1.0);
    view.begin_departure(&fixture("disconnected"), ms(10), true);
    // Invisible destinations inherit the original departure deadline.
    view.begin_departure(&fixture("disconnected"), ms(100), true);
    assert!(!view.departure_complete(ms(234), true));
    assert!(view.departure_complete(ms(235), true));
    let mut live = playing.clone();
    if let Presentation::NowPlaying(value) = &mut live {
        value.progress.as_mut().unwrap().fraction = 0.8;
    }
    view.update(&live, 1);
    let departing = view.render(ms(120), true);
    assert!(progress_alpha(&departing) > 0.4 && progress_alpha(&departing) < 0.6);
    close(
        departing
            .sprites
            .iter()
            .find(|sprite| sprite.geometry.kind == SpriteKind::Progress)
            .unwrap()
            .geometry
            .uv
            .x,
        0.8,
    );
    graphics_complete(&departing);

    let mut replacement = playing.clone();
    if let Presentation::NowPlaying(value) = &mut replacement {
        value.title = Some("A new song".into());
        let Presentation::NowPlaying(incoming) = fixture("light-artwork") else {
            unreachable!();
        };
        value.artwork_path = incoming.artwork_path;
        value.artwork_revision = incoming.artwork_revision;
    }
    let prepared = preparation
        .prepare(&replacement, viewport, repository, true)
        .unwrap();
    view.replace(prepared, &replacement, 3, ms(235), true);
    let zero = view.render(ms(235), true);
    close(progress_alpha(&zero), 1.0);
    graphics_complete(&zero);
    let middle = view.render(ms(347), true);
    close(progress_alpha(&middle), 1.0);
    graphics_complete(&middle);
    assert_eq!(middle.graphics.len(), 2);
    let outgoing = middle.graphics[0].pigment_currents.unwrap();
    let incoming = middle.graphics[1].pigment_currents.unwrap();
    assert_ne!(outgoing, incoming);
    assert_eq!(outgoing.seconds, incoming.seconds);
    assert!((0.49..0.51).contains(&middle.graphics[1].geometry.weight));
    assert_eq!(view.render(ms(459), true).graphics.len(), 2);
    let completed = view.render(ms(460), true);
    close(progress_alpha(&completed), 1.0);
    assert!(pigment_frame(&completed).seconds > incoming.seconds);

    let prepared = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    view.install(prepared, ms(500), true);
    let middle = view.render(ms(612), true);
    assert_eq!(middle.graphics.len(), 2);
    close(
        middle.graphics[0].geometry.weight,
        1.0 - scene::motion_phase(112.0 / 225.0, 0.0, 1.0) as f32,
    );
    close(
        middle.graphics[1].geometry.weight,
        scene::motion_phase(112.0 / 225.0, 0.0, 1.0) as f32,
    );
    // Starting another artwork fade retains the current weighted appearance.
    let prepared = preparation
        .prepare(&replacement, viewport, repository, true)
        .unwrap();
    view.install(prepared, ms(612), true);
    let interrupted = view.render(ms(612), true);
    graphics_complete(&interrupted);
    close(
        interrupted.graphics[0].geometry.weight,
        1.0 - scene::motion_phase(112.0 / 225.0, 0.0, 1.0) as f32,
    );
    close(
        interrupted.graphics[1].geometry.weight,
        scene::motion_phase(112.0 / 225.0, 0.0, 1.0) as f32,
    );
    assert_eq!(
        interrupted.graphics.len(),
        2,
        "unrevealed textures do not occupy the displayed scene"
    );
    for (before, after) in middle.graphics.iter().zip(&interrupted.graphics) {
        assert!(before.pigment_currents.is_some());
        assert_eq!(after.pigment_currents, before.pigment_currents);
    }
    let settled = view.render(ms(837), true);
    assert_eq!(settled.graphics.len(), 1);
    close(progress_alpha(&settled), 1.0);

    let status_screen = fixture("disconnected");
    let prepared = preparation
        .prepare(&status_screen, viewport, repository, true)
        .unwrap();
    view.replace(prepared, &status_screen, 4, ms(1200), true);
    for time in [1200, 1300, 1425] {
        let scene = view.render(ms(time), true);
        graphics_complete(&scene);
        assert!(
            scene
                .sprites
                .iter()
                .all(|sprite| sprite.geometry.color.alpha == 0.0)
        );
    }
    let reveal = view.render(ms(1540), true);
    assert!(
        reveal
            .sprites
            .iter()
            .any(|sprite| sprite.geometry.color.alpha > 0.4)
    );
    let settled = view.render(ms(1650), true);
    assert_eq!(settled.graphics.len(), 1);
    assert!(!view.active(ms(1650)));
    println!(
        "native transitions preserve departure, coordinated reveals, live timing, and interrupted artwork"
    );
}

fn lyrics(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    let viewport = Viewport::new(1280, 720);
    let mut presentation = fixture("lyrics-reel-capacity");
    if let Presentation::NowPlaying(value) = &mut presentation {
        let lyrics = value.lyrics.as_mut().unwrap();
        let mut timeline = vec!["Before the pause".into()];
        timeline.extend((0..100).map(|_| String::new()));
        timeline.push("The next visible cue".into());
        lyrics.timeline = timeline.into();
        lyrics.current_index = 1;
    }
    let prepared = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &prepared.content else {
        panic!("Now Playing");
    };
    let reel = content.reel.as_ref().unwrap();
    assert!(reel.cues.contains_key(&0));
    assert!(
        reel.cues.contains_key(&101),
        "blank runs must not consume the prepared context budget"
    );
    let mut view = dynamic_view(prepared, 1);
    assert!(view.lyrics_ready(&presentation));
    let mut destination = presentation.clone();
    if let Presentation::NowPlaying(value) = &mut destination {
        value.lyrics.as_mut().unwrap().timeline_signature += 1;
    }
    assert!(
        !view.lyrics_ready(&destination),
        "old timeline indices cannot authorize a new timeline"
    );
    let before = view.render(ms(0), true);
    let mut without_lyrics = presentation.clone();
    if let Presentation::NowPlaying(value) = &mut without_lyrics {
        value.lyrics = None;
    }
    let prepared = preparation
        .prepare(&without_lyrics, viewport, repository, true)
        .unwrap();
    view.install(prepared, ms(10), true);
    view.update(&without_lyrics, 2);
    let departure = view.render(ms(10), true);
    assert_eq!(
        departure.sprites.len(),
        before.sprites.len(),
        "the departing reel retains its prepared drawings"
    );
    println!("native lyric preparation crosses blank runs and preserves departing context");
}

fn word_motion_meets_native_endpoints(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::{Color, Rect};
    for title in [
        "Last Light on Phobos",
        "ليلة القمر — Office affinities 東京の夜",
    ] {
        let viewport = Viewport::new(3840, 2160);
        let mut presentation = fixture("lyrics-reel-capacity");
        let Presentation::NowPlaying(value) = &mut presentation else {
            panic!("Now Playing")
        };
        value.title = Some(title.into());
        let prepared = preparation
            .prepare(&presentation, viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("Now Playing")
        };
        let movement = &content.metadata.movement[0];
        let layout = roonscape_renderer::NowPlayingLayout::for_composition_progress(
            match &presentation {
                Presentation::NowPlaying(value) => value,
                _ => unreachable!(),
            },
            viewport,
            0.0,
        );
        assert!(
            movement.ordinary.size * movement.normalized_extents[0]
                <= layout.information.musical_metadata_width_px as f32 + 3.0,
            "ordinary word bounds exceed native rail: size={} extent={} width={}",
            movement.ordinary.size,
            movement.normalized_extents[0],
            layout.information.musical_metadata_width_px
        );
        for word in movement.ordinary.words.iter() {
            let path = movement
                .paths
                .iter()
                .find(|path| {
                    path.source
                        == [
                            word.x / movement.ordinary.size,
                            movement.ordinary.y + word.baseline,
                        ]
                })
                .unwrap();
            if !path.visible[1] {
                continue;
            }
            let native = word
                .text
                .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
                .geometry
                .bounds;
            let height = path.bounds.height * movement.ordinary.size;
            assert!(
                (height - native.height).abs() < 4.0,
                "{title}: endpoint height jumps {} -> {}",
                height,
                native.height
            );
        }
    }
}

fn composition_keeps_shared_metadata_visible(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let presentation = fixture("lyrics-reel-capacity");
    let prepared = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let Presentation::NowPlaying(value) = &presentation else {
        panic!("Now Playing")
    };
    let mut motion = lyric_motion::LyricMotion::new(1, None);
    motion.update(1, value.lyrics.as_deref(), ms(0), true);
    let mut frame = motion.frame_at(ms(290));
    frame.cues.clear();
    let mut scene = Scene::default();
    scene::foreground(
        &mut scene,
        &prepared,
        &scene::Foreground {
            presentation: &presentation,
            palette: prepared.palette,
            now: ms(290),
            animated: true,
            opacity: 1.0,
            lyric_opacity: 1.0,
            status: value.status,
            status_opacity: 1.0,
            timing_opacity: 1.0,
            timing_lowering: 0.0,
            persistent_progress: false,
            lyrics: Some(&frame),
            timing_override: None,
        },
    );
    // Title remains legible throughout travel, even before the reel arrives.
    let title = scene
        .sprites
        .iter()
        .filter(|sprite| {
            sprite.geometry.color.red == f32::from(prepared.palette.primary_text.red) / 255.0
                && sprite.texture.is_some()
        })
        .collect::<Vec<_>>();
    assert!(
        title
            .iter()
            .any(|sprite| sprite.geometry.color.alpha == 1.0),
        "shared Title words must not fade during composition movement"
    );
}

fn composition_preserves_clipped_title_at_motion_boundary(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    for viewport in [
        Viewport::new(1280, 720),
        Viewport::new(1600, 900),
        Viewport::new(1600, 1200),
        Viewport::new(1920, 1200),
        Viewport::new(2560, 1080),
        Viewport::new(3840, 2160),
        Viewport::new(3840, 2400),
    ] {
        let mut presentation = fixture("lyrics-reel-capacity");
        let Presentation::NowPlaying(value) = &mut presentation else {
            panic!("Now Playing")
        };
        value.title = Some(format!(
            "{} alpha beta gamma delta epsilon",
            "W".repeat(200)
        ));
        value.artist = None;
        value.album = None;
        let prepared = preparation
            .prepare(&presentation, viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("Now Playing")
        };
        let Presentation::NowPlaying(value) = &presentation else {
            unreachable!()
        };
        let layout =
            roonscape_renderer::NowPlayingLayout::for_composition_progress(value, viewport, 0.0);
        let first_word = &content.metadata.movement[0].ordinary.words[0];
        let first_texture = first_word
            .text
            .sprite(
                0.0,
                0.0,
                qt_window::Color::default(),
                qt_window::Rect::viewport(viewport),
            )
            .texture
            .unwrap()
            .identity();
        assert!(
            first_word.text.bounds.width > layout.information.musical_metadata_width_px as f32,
            "the native ordinary endpoint clips the overlong first token"
        );
        let mut motion = lyric_motion::LyricMotion::new(1, None);
        motion.update(1, value.lyrics.as_deref(), ms(0), true);
        let mut frame = motion.frame_at(ms(0));
        frame.composition_progress = 0.12001;
        frame.cues.clear();
        let mut scene = Scene::default();
        scene::foreground(
            &mut scene,
            &prepared,
            &scene::Foreground {
                presentation: &presentation,
                palette: prepared.palette,
                now: ms(0),
                animated: true,
                opacity: 1.0,
                lyric_opacity: 1.0,
                status: value.status,
                status_opacity: 1.0,
                timing_opacity: 1.0,
                timing_lowering: 0.0,
                persistent_progress: false,
                lyrics: Some(&frame),
                timing_override: None,
            },
        );
        let moving = &scene
            .sprites
            .iter()
            .find(|sprite| {
                sprite.texture.as_ref().map(|texture| texture.identity()) == Some(first_texture)
            })
            .expect("the first Title word remains visible")
            .geometry;
        assert!(
            (moving.bounds.height - first_word.text.bounds.height).abs() < 1.0,
            "movement must retain native clipped font size: {} -> {}",
            first_word.text.bounds.height,
            moving.bounds.height
        );
        assert!(
            (moving.clip.x + moving.clip.width
                - (layout.information.left_viewport_x_px
                    + layout.information.musical_metadata_width_px) as f32)
                .abs()
                < 1.0,
            "movement must retain native horizontal clipping"
        );
    }
}

fn composition_reel_translation_and_clipping(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::{Color, Rect};
    for viewport in [
        Viewport::new(1280, 720),
        Viewport::new(1600, 1200),
        Viewport::new(3840, 2160),
    ] {
        let presentation = fixture("lyrics-reel-capacity");
        let prepared = preparation
            .prepare(&presentation, viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("Now Playing")
        };
        let reel = content.reel.as_ref().unwrap();
        let textures: Vec<_> = reel
            .cues
            .values()
            .map(|text| {
                text.sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
                    .texture
                    .unwrap()
                    .identity()
            })
            .collect();
        let Presentation::NowPlaying(value) = &presentation else {
            panic!("Now Playing")
        };
        let mut motion = lyric_motion::LyricMotion::new(1, None);
        motion.update(1, value.lyrics.as_deref(), ms(0), true);
        let render = |frame: &lyric_motion::LyricFrame| {
            let mut result = Scene::default();
            scene::foreground(
                &mut result,
                &prepared,
                &scene::Foreground {
                    presentation: &presentation,
                    palette: prepared.palette,
                    now: ms(400),
                    animated: true,
                    opacity: 1.0,
                    lyric_opacity: 1.0,
                    status: value.status,
                    status_opacity: 1.0,
                    timing_opacity: 1.0,
                    timing_lowering: 0.0,
                    persistent_progress: false,
                    lyrics: Some(frame),
                    timing_override: None,
                },
            );
            result
        };
        let frame = motion.frame_at(ms(400));
        let moving = render(&frame);
        let mut settled_frame = frame.clone();
        settled_frame.composition_progress = 1.0;
        let settled = render(&settled_frame);
        let mut translations = Vec::new();
        for identity in &textures {
            let sprite = |scene: &Scene<'_>| {
                scene
                    .sprites
                    .iter()
                    .find(|sprite| {
                        sprite
                            .texture
                            .as_ref()
                            .is_some_and(|texture| texture.identity() == *identity)
                    })
                    .map(|sprite| sprite.geometry)
            };
            if let (Some(moving), Some(settled)) = (sprite(&moving), sprite(&settled)) {
                close(moving.color.alpha, settled.color.alpha);
                close(moving.bounds.width, settled.bounds.width);
                translations.push(moving.bounds.y - settled.bounds.y);
                assert!(moving.clip.y >= reel.top);
                assert!(moving.clip.y + moving.clip.height <= reel.bottom + 0.01);
                close(moving.fade_bottom, settled.fade_bottom);
            }
        }
        assert!(translations.len() >= 2);
        assert!(translations[0] > 0.0);
        let first_translation = translations[0];
        for translation in translations {
            close(translation, first_translation);
        }
        let before = render(&motion.frame_at(ms(290)));
        motion.update(1, None, ms(290), true);
        let reversed = render(&motion.frame_at(ms(290)));
        assert_eq!(
            serde_json::to_value(
                before
                    .sprites
                    .iter()
                    .map(|s| s.geometry)
                    .collect::<Vec<_>>()
            )
            .unwrap(),
            serde_json::to_value(
                reversed
                    .sprites
                    .iter()
                    .map(|s| s.geometry)
                    .collect::<Vec<_>>()
            )
            .unwrap(),
            "reversal must begin at the displayed scene"
        );
        let ordinary = render(&motion.frame_at(ms(870)));
        assert!(
            ordinary.sprites.iter().all(|sprite| sprite
                .texture
                .as_ref()
                .is_none_or(|texture| !textures.contains(&texture.identity()))),
            "empty lyric clip must emit no cue sprites"
        );
    }
}

fn cue_preparation_reuses_metadata_words(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::{Color, Rect};
    let viewport = Viewport::new(1280, 720);
    let mut presentation = fixture("lyrics-reel-capacity");
    let Presentation::NowPlaying(value) = &mut presentation else {
        panic!("Now Playing")
    };
    value.title = Some("go ".repeat(70).trim().to_owned());
    value.artist = Some("la ".repeat(120).trim().to_owned());
    let first = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &first.content else {
        panic!("Now Playing")
    };
    let identity = content.metadata.movement[0].ordinary.words[0]
        .text
        .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
        .texture
        .unwrap()
        .identity();
    let Presentation::NowPlaying(value) = &mut presentation else {
        panic!("Now Playing")
    };
    value.lyrics.as_mut().unwrap().current_index += 1;
    let next = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &next.content else {
        panic!("Now Playing")
    };
    let next_identity = content.metadata.movement[0].ordinary.words[0]
        .text
        .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
        .texture
        .unwrap()
        .identity();
    assert_eq!(
        identity, next_identity,
        "cue preparation must reuse metadata word textures even for dense credits"
    );
    let texture_identity = |prepared: &prepared_presentation::PreparedPresentation<'_>| {
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("Now Playing")
        };
        content.metadata.movement[0].ordinary.words[0]
            .text
            .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
            .texture
            .unwrap()
            .identity()
    };
    for index in 0..10 {
        let mut changed = presentation.clone();
        let Presentation::NowPlaying(value) = &mut changed else {
            panic!("Now Playing")
        };
        value.title = Some(format!("Changed title {index}"));
        let changed = preparation
            .prepare(&changed, viewport, repository, true)
            .unwrap();
        assert_ne!(
            identity,
            texture_identity(&changed),
            "changed text invalidates its words"
        );
    }
    let refreshed = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    assert_ne!(
        identity,
        texture_identity(&refreshed),
        "old endpoints are evicted from the bounded cache"
    );
    let resized = preparation
        .prepare(&presentation, Viewport::new(1600, 1200), repository, true)
        .unwrap();
    assert_ne!(
        texture_identity(&refreshed),
        texture_identity(&resized),
        "viewport fitting invalidates native word geometry"
    );
}

fn wrapping_words_do_not_collide_during_composition(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::{Color, Rect};
    let viewport = Viewport::new(1280, 720);
    let presentation = fixture("lyrics-reel-capacity");
    let prepared = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &prepared.content else {
        panic!("Now Playing")
    };
    let words = &content.metadata.movement[0].ordinary.words;
    assert_eq!(
        words.iter().map(|word| word.occurrence).collect::<Vec<_>>(),
        vec![Some(0), Some(1), Some(2), Some(3)]
    );
    let textures: Vec<_> = words
        .iter()
        .map(|word| {
            word.text
                .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
                .texture
                .unwrap()
                .identity()
        })
        .collect();
    let Presentation::NowPlaying(value) = &presentation else {
        panic!("Now Playing")
    };
    let mut motion = lyric_motion::LyricMotion::new(1, None);
    motion.update(1, value.lyrics.as_deref(), ms(0), true);
    for time in [290, 319, 348, 377] {
        let mut frame = motion.frame_at(ms(time));
        frame.cues.clear();
        let mut scene = Scene::default();
        scene::foreground(
            &mut scene,
            &prepared,
            &scene::Foreground {
                presentation: &presentation,
                palette: prepared.palette,
                now: ms(time),
                animated: true,
                opacity: 1.0,
                lyric_opacity: 1.0,
                status: value.status,
                status_opacity: 1.0,
                timing_opacity: 1.0,
                timing_lowering: 0.0,
                persistent_progress: false,
                lyrics: Some(&frame),
                timing_override: None,
            },
        );
        let bounds: Vec<_> = textures
            .iter()
            .map(|identity| {
                scene
                    .sprites
                    .iter()
                    .find(|sprite| {
                        sprite
                            .texture
                            .as_ref()
                            .is_some_and(|texture| texture.identity() == *identity)
                    })
                    .unwrap()
                    .geometry
                    .bounds
            })
            .collect();
        for (index, a) in bounds.iter().enumerate() {
            for (other, b) in bounds.iter().enumerate().skip(index + 1) {
                if words[index].baseline == words[other].baseline {
                    continue;
                }
                let overlap_x = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                let overlap_y = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                assert!(
                    overlap_x <= 2.0 || overlap_y <= 2.0,
                    "line-changing Title words collide at {time} ms: {index}/{other}"
                );
            }
        }
    }
}

fn partially_retained_words_follow_native_ellipsis(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::{Color, Rect};
    let viewport = Viewport::new(1280, 720);
    let mut presentation = fixture("lyrics-reel-capacity");
    let Presentation::NowPlaying(value) = &mut presentation else {
        panic!("Now Playing")
    };
    value.title = Some("affinity ".repeat(18).trim().to_owned());
    let prepared = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &prepared.content else {
        panic!("Now Playing")
    };
    let movement = &content.metadata.movement[0];
    let (source, destination) = movement
        .ordinary
        .words
        .iter()
        .find_map(|source| {
            let destination = movement
                .compact
                .words
                .iter()
                .find(|word| word.occurrence == source.occurrence)?;
            (source.visible_bytes > destination.visible_bytes && destination.occurrence.is_some())
                .then_some((source, destination))
        })
        .expect("fixture must exercise a native partially retained word");
    let source_texture = source
        .text
        .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
        .texture
        .unwrap()
        .identity();
    let Presentation::NowPlaying(value) = &presentation else {
        panic!("Now Playing")
    };
    let mut motion = lyric_motion::LyricMotion::new(1, None);
    motion.update(1, value.lyrics.as_deref(), ms(0), true);
    let mut frame = motion.frame_at(ms(487));
    frame.cues.clear();
    let mut scene = Scene::default();
    scene::foreground(
        &mut scene,
        &prepared,
        &scene::Foreground {
            presentation: &presentation,
            palette: prepared.palette,
            now: ms(487),
            animated: true,
            opacity: 1.0,
            lyric_opacity: 1.0,
            status: value.status,
            status_opacity: 1.0,
            timing_opacity: 1.0,
            timing_lowering: 0.0,
            persistent_progress: false,
            lyrics: Some(&frame),
            timing_override: None,
        },
    );
    let sprite = scene
        .sprites
        .iter()
        .find(|sprite| {
            sprite
                .texture
                .as_ref()
                .is_some_and(|texture| texture.identity() == source_texture)
        })
        .expect("retained word travels continuously");
    let layout =
        roonscape_renderer::NowPlayingLayout::for_composition_progress(value, viewport, 1.0);
    let endpoint_right = layout.information.left_viewport_x_px as f32
        + destination.text.bounds.x
        + destination.text.bounds.width;
    let visible_right = (sprite.geometry.bounds.x + sprite.geometry.bounds.width)
        .min(sprite.geometry.clip.x + sprite.geometry.clip.width);
    assert!(
        visible_right <= endpoint_right + 1.0,
        "partial word must approach native ellipsis, got {visible_right} beyond {endpoint_right}"
    );
}

fn compatible_content(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    let viewport = Viewport::new(1280, 720);
    let mut playing = fixture("playing");
    if let Presentation::NowPlaying(value) = &mut playing {
        value.album = None;
    }
    let prepared = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let mut view = dynamic_view(prepared, 1);
    view.render(ms(0), true);
    let incoming = fixture("playing");
    let prepared = preparation
        .prepare(&incoming, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &prepared.content else {
        panic!("Now Playing");
    };
    let album = content
        .metadata
        .ordinary
        .last()
        .unwrap()
        .text
        .sprite(
            0.0,
            0.0,
            qt_window::Color::default(),
            qt_window::Rect::viewport(viewport),
        )
        .texture
        .unwrap()
        .identity();
    view.install(prepared, ms(10), true);
    view.update(&incoming, 2);
    view.render(ms(10), true);
    let early = view.render(ms(120), true);
    close(progress_alpha(&early), 1.0);
    let outgoing = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &outgoing.content else {
        panic!("Now Playing")
    };
    for text in &content.metadata.ordinary {
        let id = text
            .text
            .sprite(
                0.0,
                0.0,
                qt_window::Color::default(),
                qt_window::Rect::viewport(viewport),
            )
            .texture
            .unwrap()
            .identity();
        let sprite = early
            .sprites
            .iter()
            .find(|sprite| {
                sprite
                    .texture
                    .as_ref()
                    .is_some_and(|texture| texture.identity() == id)
            })
            .unwrap();
        close(sprite.geometry.color.alpha, 1.0);
    }

    assert!(!early.sprites.iter().any(|sprite| {
        sprite
            .texture
            .as_ref()
            .is_some_and(|texture| texture.identity() == album)
    }));
    let swapped = view.render(ms(235), true);
    close(progress_alpha(&swapped), 1.0);
    assert!(swapped.sprites.iter().any(|sprite| {
        sprite
            .texture
            .as_ref()
            .is_some_and(|texture| texture.identity() == album)
            && sprite.geometry.color.alpha == 0.0
    }));
    let settled = view.render(ms(460), true);
    assert!(settled.sprites.iter().any(|sprite| {
        sprite
            .texture
            .as_ref()
            .is_some_and(|texture| texture.identity() == album)
            && sprite.geometry.color.alpha == 1.0
    }));

    let mut activity = incoming.clone();
    if let (Presentation::NowPlaying(value), Presentation::NowPlaying(reference)) =
        (&mut activity, fixture("indeterminate-progress"))
    {
        value.progress = None;
        value.activity = reference.activity;
    }
    let prepared = preparation
        .prepare(&activity, viewport, repository, true)
        .unwrap();
    view.install(prepared, ms(500), true);
    view.update(&activity, 3);
    view.render(ms(500), true);
    assert!(progress_alpha(&view.render(ms(610), true)) < 0.6);
    let swapped = view.render(ms(725), true);
    assert!(
        swapped
            .sprites
            .iter()
            .all(|sprite| sprite.geometry.kind != SpriteKind::Progress)
    );
    let settled = view.render(ms(950), true);
    assert!(
        settled
            .sprites
            .iter()
            .filter(|sprite| sprite.geometry.kind == SpriteKind::RoundedRect
                && sprite.geometry.color.alpha > 0.9)
            .count()
            >= 7
    );
    // Returning reported numeric timing is immediate, including a seek.
    view.update(&incoming, 4);
    close(progress_alpha(&view.render(ms(960), true)), 1.0);
    println!("native metadata and timing replacements preserve independent live groups");
}

fn fitted_text(text: &text_preparation::TextPreparation<'_>) {
    use text_preparation::Face;
    for (face, weight, condensed) in [
        (Face::Title, 700, false),
        (Face::Artist, 600, false),
        (Face::Album, 400, false),
        (Face::IdentityLabel, 600, true),
        (Face::Time, 560, true),
    ] {
        let layout = text.layout("Typography", face, 24, 0);
        let font = layout.font_description().unwrap();
        let actual: i32 = gtk::glib::translate::IntoGlib::into_glib(font.weight());
        assert_eq!(actual, weight);
        assert_eq!(font.variations().as_deref(), condensed.then_some("wdth=96"));
    }
    let first_layout = text.layout("Reusable lyric", Face::Artist, 42, 0);
    let first = text.rasterize(&first_layout, 1.0).unwrap();
    let second_layout = text.layout("Reusable lyric", Face::Artist, 42, 0);
    let second = text.rasterize(&second_layout, 1.0).unwrap();
    let texture_id = |drawing: &text_preparation::PreparedText<'_>| {
        drawing
            .sprite(
                0.0,
                0.0,
                qt_window::Color::default(),
                qt_window::Rect::default(),
            )
            .texture
            .unwrap()
            .identity()
    };
    assert_eq!(
        texture_id(&first),
        texture_id(&second),
        "equal layouts reuse their immutable drawing"
    );
    let changed = text
        .rasterize(&text.layout("Reusable lyric", Face::Artist, 43, 0), 1.0)
        .unwrap();
    assert_ne!(texture_id(&first), texture_id(&changed));
    let value = "We cross the state-of-the-art horizon";
    let prepared = text.cue(value, 390, 42, 240.0).unwrap();
    assert!(!prepared.ellipsized);
    assert!(
        prepared
            .lines
            .iter()
            .any(|line| line.contains("state-of-the-art"))
    );
    let long = (0..35)
        .map(|index| format!("Complete multilingual cue {index}: café 世界"))
        .collect::<Vec<_>>()
        .join("\n");
    let prepared = text.cue(&long, 480, 42, 240.0).unwrap();
    assert!(prepared.height <= 240.01);
    assert!(!prepared.ellipsized);
    assert_eq!(
        prepared
            .lines
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>(),
        long.split_whitespace().collect::<Vec<_>>()
    );
    println!("native Pango fitting preserves complete long cues and intact hyphenated words");
}

fn palette_surfaces(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    use prepared_presentation::TextRole;
    use qt_window::{Color, Rect};
    use roonscape_renderer::{NowPlayingLayout, PresentationPalette};
    let palette = PresentationPalette::fallback();
    for viewport in [Viewport::new(1280, 720), Viewport::new(3840, 2160)] {
        let playing = fixture("playing");
        let mut prepared = preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap();
        prepared.palette = palette;
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("Now Playing")
        };
        let metadata = content
            .metadata
            .ordinary
            .iter()
            .map(|text| {
                let texture = text
                    .text
                    .sprite(0.0, 0.0, Color::default(), Rect::viewport(viewport))
                    .texture
                    .unwrap()
                    .identity();
                (
                    texture,
                    match text.role {
                        TextRole::Primary => palette.primary_text,
                        TextRole::Secondary => palette.secondary_text,
                        TextRole::Muted => palette.muted_text,
                        TextRole::IdentityName => palette.identity_name_text(),
                    },
                )
            })
            .collect::<Vec<_>>();
        let mut view = dynamic_view(prepared.clone(), 1);
        let scene = view.render(ms(0), false);
        for (identity, expected) in metadata {
            let sprite = scene
                .sprites
                .iter()
                .find(|sprite| {
                    sprite
                        .texture
                        .as_ref()
                        .is_some_and(|texture| texture.identity() == identity)
                })
                .unwrap();
            assert_color(sprite.geometry.color, expected, 1.0);
        }
        let progress = scene
            .sprites
            .iter()
            .find(|sprite| sprite.geometry.kind == SpriteKind::Progress)
            .unwrap();
        assert_color(progress.geometry.color, palette.progress_fill, 1.0);
        assert_color(progress.geometry.secondary, palette.progress_track, 1.0);
        let layout = NowPlayingLayout::for_viewport(viewport);
        let graphic = &scene.graphics[0].geometry;
        assert_color(graphic.plate, palette.accent, 1.0);
        assert_color(graphic.border, palette.primary_text, 0.16);
        close(graphic.border_width, layout.artwork_border_width_px as f32);
        close(graphic.shadow_radius, layout.artwork_shadow_blur_px as f32);
        close(graphic.shadow_y, layout.artwork_shadow_offset_px as f32);
        close(graphic.shadow_alpha, 0.38);
        let mut overlay = Scene::default();
        scene::diagnostics(
            &mut overlay,
            &content.metadata.ordinary[0].text,
            palette,
            viewport,
        );
        assert_color(
            overlay.sprites[0].geometry.color,
            palette.diagnostics_border,
            1.0,
        );
        assert_color(
            overlay.sprites[1].geometry.color,
            palette.diagnostics_field,
            1.0,
        );
        assert_color(
            overlay.sprites[2].geometry.color,
            palette.diagnostics_text,
            1.0,
        );
    }
    println!("native scene preserves semantic palette roles and artwork decoration geometry");
}

fn assert_color(actual: qt_window::Color, expected: roonscape_renderer::Rgb, alpha: f32) {
    close(actual.red, f32::from(expected.red) / 255.0);
    close(actual.green, f32::from(expected.green) / 255.0);
    close(actual.blue, f32::from(expected.blue) / 255.0);
    close(actual.alpha, alpha);
}

fn metadata_wrapping(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    for (viewport, counts) in [
        (Viewport::new(1280, 720), [4, 2, 1]),
        (Viewport::new(1600, 900), [5, 3, 2]),
    ] {
        let prepared = preparation
            .prepare(&fixture("extreme-metadata"), viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = prepared.content else {
            panic!("Now Playing")
        };
        assert_eq!(
            content
                .metadata
                .ordinary
                .iter()
                .map(|line| line.text.lines.len())
                .collect::<Vec<_>>(),
            counts,
            "metadata fitting preserves title, artist and album allocations at {viewport:?}"
        );
    }
}

fn artwork_palettes(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    for name in ["playing", "light-artwork"] {
        let presentation = fixture(name);
        let Presentation::NowPlaying(value) = &presentation else {
            panic!("Now Playing")
        };
        let expected = roonscape_renderer::PresentationPalette::from_artwork(
            &repository.join(value.artwork_path.as_ref().unwrap()),
        )
        .unwrap();
        let actual = preparation
            .prepare(&presentation, Viewport::new(1280, 720), repository, true)
            .unwrap()
            .palette;
        if name == "light-artwork" {
            assert!(actual.background.contrast_ratio(BLACK) >= 7.0);
        }
        for (actual, expected) in [
            (actual.background, expected.background),
            (actual.artwork_field, expected.artwork_field),
            (actual.metadata_field, expected.metadata_field),
            (actual.primary_text, expected.primary_text),
            (actual.secondary_text, expected.secondary_text),
            (actual.accent, expected.accent),
        ] {
            // Native JPEG decoders can differ by a rounding step. The selected
            // color families and their presentation roles must remain intact.
            assert!(
                actual.red.abs_diff(expected.red) <= 2
                    && actual.green.abs_diff(expected.green) <= 2
                    && actual.blue.abs_diff(expected.blue) <= 2,
                "{name}: decoded artwork changed palette role from {expected:?} to {actual:?}"
            );
        }
    }
}

fn dark_only_artwork_palette(window: &Window, typography: TypographySelection, repository: &Path) {
    let configuration = load_oled_protection_configuration(
        &repository.join("src/shared/fixtures/configuration-oled-protection.json"),
    )
    .unwrap();
    let mut preparation = PresentationPreparation::new(
        window.uploader(),
        typography,
        1.0,
        configuration.dark_palette_only(),
    )
    .unwrap();
    let viewport = Viewport::new(1280, 720);
    let prepared = preparation
        .prepare(&fixture("light-artwork"), viewport, repository, true)
        .unwrap();
    assert!(prepared.artwork.is_some());
    let palette = prepared.palette;
    for field in [
        palette.background,
        palette.artwork_field,
        palette.metadata_field,
    ] {
        assert!(field.contrast_ratio(WHITE) >= 7.0);
        assert!(palette.primary_text.contrast_ratio(field) >= 7.0);
        assert!(palette.secondary_text.contrast_ratio(field) >= 3.5);
    }
    for name in ["missing-artwork", "stopped"] {
        let prepared = preparation
            .prepare(&fixture(name), viewport, repository, true)
            .unwrap();
        assert_eq!(prepared.palette, PresentationPalette::fallback(), "{name}");
    }
}

fn disabling_animation_settles_active_graphics(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("playing");
    let light = fixture("light-artwork");
    let first = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let next = preparation
        .prepare(&light, viewport, repository, true)
        .unwrap();
    let destination = next.artwork.as_ref().unwrap().identity();
    let mut view = dynamic_view(first, 1);
    view.install(next.clone(), ms(0), true);
    view.update(&light, 2);
    assert!(view.render(ms(100), true).graphics.len() > 1);
    let settled = view.render(ms(101), false);
    assert_eq!(settled.graphics.len(), 1);
    assert_eq!(
        settled.graphics[0].artwork.as_ref().unwrap().identity(),
        destination
    );
    close(settled.graphics[0].geometry.weight, 1.0);
    view.replace(next, &light, 3, ms(200), true);
    close(progress_alpha(&view.render(ms(200), true)), 1.0);
    close(progress_alpha(&view.render(ms(201), false)), 1.0);
    view.begin_departure(&fixture("disconnected"), ms(300), true);
    close(progress_alpha(&view.render(ms(301), false)), 0.0);
}

fn arriving_artwork_is_prepared_once_and_keyed_by_revision(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("arriving.jpg");
    std::fs::copy(
        repository.join("src/shared/fixtures/artwork/playing.jpg"),
        &path,
    )
    .unwrap();
    let artwork = roonscape_renderer::ArtworkReference {
        path: path.to_string_lossy().into_owned(),
        revision: 1,
    };
    preparation.prepare_arriving_artwork(artwork.clone(), repository);
    std::fs::remove_file(&path).unwrap();
    let mut incoming = fixture("playing");
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.artwork_path = Some(artwork.path);
        value.artwork_revision = Some(1);
    }
    let prepared = preparation
        .prepare(&incoming, Viewport::new(1280, 720), repository, true)
        .unwrap();
    assert!(
        prepared.artwork.is_some(),
        "main-loop delivery must reuse prepared pixels"
    );
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.artwork_revision = Some(2);
    }
    assert!(
        preparation
            .prepare(&incoming, Viewport::new(1280, 720), repository, true)
            .is_err(),
        "a new artwork revision must not reuse the previous image"
    );
}

fn repeated_replacements_evict_old_prepared_artwork(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let temporary = tempfile::tempdir().unwrap();
    let mut first = None;
    let mut retained = Vec::new();
    for revision in 1..=12 {
        let path = temporary.path().join(format!("replacement-{revision}.jpg"));
        std::fs::copy(
            repository.join("src/shared/fixtures/artwork/playing.jpg"),
            &path,
        )
        .unwrap();
        let mut incoming = fixture("playing");
        if let Presentation::NowPlaying(value) = &mut incoming {
            value.artwork_path = Some(path.to_string_lossy().into_owned());
            value.artwork_revision = Some(revision);
        }
        let prepared = preparation
            .prepare(&incoming, Viewport::new(1280, 720), repository, true)
            .unwrap();
        std::fs::remove_file(path).unwrap();
        let reused = preparation
            .prepare(&incoming, Viewport::new(1280, 720), repository, true)
            .unwrap();
        let id = prepared.artwork.as_ref().unwrap().identity();
        assert_eq!(id, reused.artwork.as_ref().unwrap().identity());
        if revision >= 10 {
            retained.push((incoming.clone(), id));
        }
        first.get_or_insert(incoming);
    }
    // Cycling through the 3 most recent tracks hits the LRU cache without re-decoding.
    for (presentation, expected_id) in &retained {
        let cached = preparation
            .prepare(presentation, Viewport::new(1280, 720), repository, true)
            .unwrap();
        assert_eq!(
            cached.artwork.as_ref().unwrap().identity(),
            *expected_id,
            "3-track cycling must reuse cached prepared artwork"
        );
    }
    assert!(
        preparation
            .prepare(&first.unwrap(), Viewport::new(1280, 720), repository, true)
            .is_err(),
        "repeated replacements must evict old artwork instead of retaining every image"
    );
}

fn decoded_artwork(repository: &Path) {
    let playing_path = repository.join("src/shared/fixtures/artwork/playing.jpg");
    let first = qt_window::DecodedImage::open(&playing_path).unwrap();
    let original = first.pixels().to_vec();
    let second =
        qt_window::DecodedImage::open(&repository.join("src/shared/fixtures/artwork/light.jpg"))
            .unwrap();
    assert!(!first.has_alpha);
    assert_eq!(first.size, Viewport::new(1600, 1600));
    assert_eq!(first.intrinsic_size, Viewport::new(1600, 1600));
    assert_eq!(
        first.pixels(),
        original,
        "a later decode cannot mutate retained pixels"
    );
    assert_ne!(first.pixels(), second.pixels());
    assert_eq!(first.stride, 1600 * 3);
    assert_eq!(first.channels, 3);

    // Fixtures within the 1814 px cap decode bit-identically.
    let capped_fixture = qt_window::DecodedImage::open(&playing_path)
        .unwrap()
        .fit(1814)
        .unwrap();
    assert_eq!(capped_fixture.size, Viewport::new(1600, 1600));
    assert_eq!(capped_fixture.intrinsic_size, Viewport::new(1600, 1600));
    assert_eq!(capped_fixture.pixels(), original);

    // Oversized Live Mode square and non-square covers downscale cleanly while
    // retaining intrinsic dimensions for aspect-ratio layout calculations.
    let temp_dir = std::env::temp_dir().join(format!("roonscape-art-cap-{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let write_test_image = |name: &str, format: &str, width: i32, height: i32, alpha: bool| {
        let path = temp_dir.join(name);
        let pixbuf =
            gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, alpha, 8, width, height).unwrap();
        pixbuf.fill(0x3a6e_9cff);
        pixbuf.savev(&path, format, &[]).unwrap();
        path
    };
    let square_jpg = write_test_image("square.jpg", "jpeg", 2400, 2400, false);
    let wide_jpg = write_test_image("wide.jpg", "jpeg", 3000, 1500, false);
    let wide_png = write_test_image("wide.png", "png", 2400, 1200, true);

    let decoded_square = qt_window::DecodedImage::open(&square_jpg)
        .unwrap()
        .fit(1814)
        .unwrap();
    assert_eq!(decoded_square.size, Viewport::new(1814, 1814));
    assert_eq!(decoded_square.intrinsic_size, Viewport::new(2400, 2400));
    assert_eq!(decoded_square.channels, 3);
    assert!(!decoded_square.has_alpha);
    let used = decoded_square.size.width_px as usize * 3;
    let stride = decoded_square.stride as usize;
    if stride > used {
        for row in decoded_square.pixels().chunks_exact(stride) {
            assert!(
                row[used..].iter().all(|&byte| byte == 0),
                "RGB8 row padding must remain zero-initialized after downscaling"
            );
        }
    }

    let decoded_wide_jpg = qt_window::DecodedImage::open(&wide_jpg)
        .unwrap()
        .fit(1814)
        .unwrap();
    assert_eq!(decoded_wide_jpg.size, Viewport::new(1814, 907));
    assert_eq!(decoded_wide_jpg.intrinsic_size, Viewport::new(3000, 1500));
    assert_eq!(decoded_wide_jpg.channels, 3);

    let decoded_wide_png = qt_window::DecodedImage::open(&wide_png)
        .unwrap()
        .fit(1814)
        .unwrap();
    assert_eq!(decoded_wide_png.size, Viewport::new(1814, 907));
    assert_eq!(decoded_wide_png.intrinsic_size, Viewport::new(2400, 1200));
    assert_eq!(decoded_wide_png.channels, 4);
    assert!(decoded_wide_png.has_alpha);

    // Uncapped decode (max_dim = 0, used by StaticFixture mode) retains full dimensions.
    let uncapped_wide = qt_window::DecodedImage::open(&wide_jpg)
        .unwrap()
        .fit(0)
        .unwrap();
    assert_eq!(uncapped_wide.size, Viewport::new(3000, 1500));
    assert_eq!(uncapped_wide.intrinsic_size, Viewport::new(3000, 1500));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

fn cover_choreography_survives_texture_caps(
    window: &Window,
    typography: TypographySelection,
    repository: &Path,
) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("large.jpg");
    gdk_pixbuf::Pixbuf::from_file(repository.join("src/shared/fixtures/artwork/playing.jpg"))
        .unwrap()
        .scale_simple(2431, 2207, gdk_pixbuf::InterpType::Bilinear)
        .unwrap()
        .savev(&path, "jpeg", &[])
        .unwrap();
    let vector = temp.path().join("large.svg");
    std::fs::write(&vector, r##"<svg xmlns="http://www.w3.org/2000/svg" width="2431" height="2207"><rect width="100%" height="100%" fill="#952714"/><circle cx="1217" cy="973" r="711" fill="#247e93"/></svg>"##).unwrap();
    for path in [path, vector] {
        let mut playing = fixture("playing");
        let Presentation::NowPlaying(value) = &mut playing else {
            unreachable!()
        };
        value.artwork_path = Some(path.to_string_lossy().into_owned());
        let mut reference = None;
        for (viewport, capped, expected_width) in [
            (Viewport::new(1280, 720), false, 2431),
            (Viewport::new(1280, 720), true, 1814),
            (Viewport::new(3840, 2400), true, 2016),
        ] {
            let mut prep =
                PresentationPreparation::new(window.uploader(), typography, 1.0, false).unwrap();
            prep.configure_artwork_cap(capped, viewport);
            let prepared = prep
                .prepare(&playing, viewport, repository, !capped)
                .unwrap();
            assert_eq!(
                prepared.artwork_dimensions.unwrap(),
                roonscape_renderer::ArtworkDimensions::new(2431, 2207)
            );
            let uploaded = prepared.artwork.as_ref().unwrap().size();
            assert_eq!(uploaded.width_px, expected_width);
            assert!(uploaded.height_px.abs_diff(expected_width * 2207 / 2431) <= 1);
            let descriptor = (prepared.palette, prepared.pigment_currents.unwrap());
            if let Some(reference) = &reference {
                assert!(
                    reference == &descriptor,
                    "cover choreography changed for {path:?} at {viewport:?}"
                );
            } else {
                reference = Some(descriptor);
            }
        }
    }
}

fn gradient_reuse_survives_content_changes(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("playing");
    let first = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    assert!(first.gradient.is_none());
    let original = first.static_gradient().unwrap().identity();
    let mut light = fixture("light-artwork");
    for index in 0..5 {
        if let Presentation::NowPlaying(value) = &mut light {
            value.title = Some(format!("Updated title {index}"));
        }
        let next = preparation
            .prepare_with_static_gradient(&light, viewport, repository, true, true)
            .unwrap();
        assert_ne!(next.gradient.as_ref().unwrap().identity(), original);
    }
    let returned = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    assert_eq!(
        returned.static_gradient().unwrap().identity(),
        original,
        "content changes must not evict an otherwise reusable palette gradient"
    );
    let resized = preparation
        .prepare(&playing, Viewport::new(1600, 900), repository, true)
        .unwrap();
    assert_ne!(
        resized.gradient_steps, first.gradient_steps,
        "gradient sampling must follow the current physical dimensions"
    );
}

fn retained_track_fields(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    use qt_window::Field;
    let playing = fixture("playing");
    let viewport = Viewport::new(1280, 720);
    let prepared = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let identity_color = prepared.palette.identity_name_text();
    let mut view = dynamic_view(prepared, 1);
    let initial = view.render(ms(0), true);
    let mut incoming = playing.clone();
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.title = Some(
            "A replacement title that wraps onto several lines across the information rail".into(),
        );
    }
    view.begin_departure(&incoming, ms(10), true);
    let departure = view.render(ms(120), true);
    let artist = |scene: &Scene<'_>| {
        scene
            .sprites
            .iter()
            .find(|sprite| sprite.field == Some(Field::Artist))
            .unwrap()
            .geometry
    };
    close(artist(&departure).color.alpha, 1.0);
    view.replace(
        preparation
            .prepare(&incoming, viewport, repository, true)
            .unwrap(),
        &incoming,
        2,
        ms(235),
        true,
    );
    let zero = view.render(ms(235), true);
    close(artist(&zero).color.alpha, 1.0);
    close(artist(&zero).bounds.y, artist(&initial).bounds.y);
    assert_eq!(
        zero.graphics.len(),
        1,
        "identical artwork remains one continuously visible layer"
    );
    for time in [245, 260, 285, 310] {
        let frame = view.render(ms(time), true);
        let title = frame
            .sprites
            .iter()
            .find(|sprite| sprite.field == Some(Field::Title))
            .unwrap();
        assert!(
            title.geometry.bounds.y + title.geometry.bounds.height <= artist(&frame).bounds.y,
            "incoming Title must clear retained Artist during reflow at {time} ms"
        );
    }
    let middle = view.render(ms(347), true);
    let settled = view.render(ms(460), true);
    let title_bounds = |scene: &Scene<'_>| {
        scene
            .sprites
            .iter()
            .find(|sprite| sprite.field == Some(Field::Title))
            .unwrap()
            .geometry
            .bounds
    };
    let a = title_bounds(&middle);
    let b = title_bounds(&settled);
    close(a.width / a.height, b.width / b.height);

    assert!((artist(&middle).bounds.y - artist(&initial).bounds.y).abs() > 0.1);
    assert!((artist(&middle).bounds.y - artist(&settled).bounds.y).abs() > 0.1);
    for field in [
        Field::Artist,
        Field::Album,
        Field::Status,
        Field::OutputLabel,
        Field::Output,
        Field::ZoneLabel,
        Field::Zone,
        Field::Separator,
    ] {
        for scene in [&departure, &zero, &middle, &settled] {
            let sprites: Vec<_> = scene
                .sprites
                .iter()
                .filter(|sprite| sprite.field == Some(field))
                .collect();
            assert!(!sprites.is_empty(), "missing {field:?}");
            if matches!(field, Field::Output | Field::Zone) {
                for sprite in &sprites {
                    assert_color(sprite.geometry.color, identity_color, 1.0);
                }
            }
            assert!(
                sprites
                    .iter()
                    .all(|sprite| sprite.geometry.color.alpha == 1.0),
                "{field:?} must remain visible"
            );
        }
    }
}

fn interrupted_fields(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    use qt_window::Field;
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("playing");
    let mut view = dynamic_view(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    let mut incoming = playing.clone();
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.title = Some("Superseded title".into());
    }
    view.begin_departure(&incoming, ms(10), true);
    view.render(ms(110), true);
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.title = Some("Latest title".into());
        value.artist = Some("Another Artist".into());
        value.tracked_zone = "New grouped Zone".into();
    }
    view.begin_departure(&incoming, ms(110), true);
    assert!(
        !view.departure_complete(ms(235), true),
        "newly changed fields must complete departure before the coordinated reveal"
    );
    assert!(view.departure_complete(ms(335), true));
    let prepared = preparation
        .prepare(&incoming, viewport, repository, true)
        .unwrap();
    view.replace(prepared, &incoming, 2, ms(335), true);
    let zero = view.render(ms(335), true);
    for field in [Field::Title, Field::Artist, Field::Zone] {
        assert!(
            zero.sprites
                .iter()
                .filter(|sprite| sprite.field == Some(field))
                .all(|sprite| sprite.geometry.color.alpha == 0.0)
        );
    }
    let middle = view.render(ms(435), true);
    let alpha = |scene: &Scene<'_>, field| {
        scene
            .sprites
            .iter()
            .find(|sprite| sprite.field == Some(field))
            .unwrap()
            .geometry
            .color
            .alpha
    };
    close(alpha(&middle, Field::Title), alpha(&middle, Field::Artist));
    close(alpha(&middle, Field::Output), 1.0);
    let mut newest = incoming.clone();
    if let Presentation::NowPlaying(value) = &mut newest {
        value.title = Some("Interrupted reveal".into());
    }
    view.begin_departure(&newest, ms(435), true);
    close(
        alpha(&view.render(ms(435), true), Field::Title),
        alpha(&middle, Field::Title),
    );
    // Reduced animation applies the complete latest destination at once.
    view.replace(
        preparation
            .prepare(&newest, viewport, repository, true)
            .unwrap(),
        &newest,
        3,
        ms(450),
        false,
    );
    close(alpha(&view.render(ms(450), false), Field::Title), 1.0);
}

fn departing_fields_follow_palette(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("playing");
    let first = preparation
        .prepare(&playing, viewport, repository, true)
        .unwrap();
    let source_palette = first.palette;
    let mut view = dynamic_view(first, 1);
    view.render(ms(0), true);
    let mut incoming = fixture("light-artwork");
    if let (Presentation::NowPlaying(value), Presentation::NowPlaying(old)) =
        (&mut incoming, &playing)
    {
        value.title = None;
        value.artist.clone_from(&old.artist);
        value.album.clone_from(&old.album);
    }
    let prepared = preparation
        .prepare(&incoming, viewport, repository, true)
        .unwrap();
    let destination_palette = prepared.palette;
    view.install(prepared, ms(10), true);
    view.update(&incoming, 2);
    view.render(ms(10), true);
    let middle = view.render(ms(120), true);
    let expected = qt_window::Color::new(
        source_palette
            .mix(
                destination_palette,
                scene::motion_phase(110.0 / 225.0, 0.0, 1.0),
            )
            .primary_text,
        1.0,
    );
    let title = middle
        .sprites
        .iter()
        .find(|sprite| sprite.field == Some(qt_window::Field::Title))
        .unwrap();
    close(title.geometry.color.red, expected.red);
    close(title.geometry.color.green, expected.green);
    close(title.geometry.color.blue, expected.blue);
    assert!(title.geometry.color.alpha > 0.4 && title.geometry.color.alpha < 0.6);
    let cleared = view.render(ms(235), true);
    assert!(
        !cleared
            .sprites
            .iter()
            .any(|sprite| sprite.field == Some(qt_window::Field::Title)),
        "missing incoming Title clears the outgoing value"
    );
}

fn interrupted_status_screen_boundaries(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::Field;
    let viewport = Viewport::new(1280, 720);
    let full = fixture("disconnected");
    let playing = fixture("playing");
    let mut view = dynamic_view(
        preparation
            .prepare(&full, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    view.replace(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        &playing,
        2,
        ms(225),
        true,
    );
    let middle = view.render(ms(325), true);
    let alpha = |scene: &Scene<'_>, field| {
        scene
            .sprites
            .iter()
            .find(|sprite| sprite.field == Some(field))
            .unwrap()
            .geometry
            .color
            .alpha
    };
    let mut next = playing.clone();
    if let Presentation::NowPlaying(value) = &mut next {
        value.title = Some("Interrupt entry".into());
    }
    view.begin_departure(&next, ms(325), true);
    let interrupted = view.render(ms(325), true);
    close(
        alpha(&interrupted, Field::Artist),
        alpha(&middle, Field::Artist),
    );
    close(
        alpha(&interrupted, Field::Title),
        alpha(&middle, Field::Title),
    );
    view.render(ms(400), true);
    view.replace(
        preparation
            .prepare(&next, viewport, repository, true)
            .unwrap(),
        &next,
        3,
        ms(550),
        true,
    );
    view.render(ms(550), true);
    let middle = view.render(ms(650), true);
    view.begin_departure(&full, ms(650), true);
    let interrupted = view.render(ms(650), true);
    close(
        alpha(&interrupted, Field::Artist),
        alpha(&middle, Field::Artist),
    );
    close(
        alpha(&interrupted, Field::Title),
        alpha(&middle, Field::Title),
    );
}

fn delayed_reveal_uses_one_clock(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("playing");
    let mut incoming = fixture("light-artwork");
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.title = Some("New artwork and Title".into());
    }
    let mut view = dynamic_view(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    view.begin_departure(&incoming, ms(10), true);
    view.render(ms(120), true);
    view.replace(
        preparation
            .prepare(&incoming, viewport, repository, true)
            .unwrap(),
        &incoming,
        2,
        ms(235),
        true,
    );
    let middle = view.render(ms(347), true);
    let title = middle
        .sprites
        .iter()
        .find(|sprite| sprite.field == Some(qt_window::Field::Title))
        .unwrap();
    assert_eq!(middle.graphics.len(), 2);
    close(
        title.geometry.color.alpha,
        middle.graphics[1].geometry.weight,
    );
}

fn partial_removal_preserves_field_spacing(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::Field;
    let viewport = Viewport::new(1280, 720);
    let playing = fixture("long-metadata");
    let mut view = dynamic_view(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    let mut incoming = playing.clone();
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.artist = None;
    }
    view.install(
        preparation
            .prepare(&incoming, viewport, repository, true)
            .unwrap(),
        ms(10),
        true,
    );
    view.update(&incoming, 2);
    view.render(ms(10), true);
    for time in [60, 120, 200] {
        let frame = view.render(ms(time), true);
        let bounds = |field| {
            frame
                .sprites
                .iter()
                .find(|sprite| sprite.field == Some(field))
                .unwrap()
                .geometry
                .bounds
        };
        assert!(
            bounds(Field::Artist).y + bounds(Field::Artist).height <= bounds(Field::Album).y,
            "retained Album must not move through departing Artist at {time} ms"
        );
    }
}

fn identity_reflow_waits_for_invisible_replacement(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::Field;
    let viewport = Viewport::new(1280, 720);
    let mut playing = fixture("playing");
    if let Presentation::NowPlaying(value) = &mut playing {
        value.tracked_output =
            "A very long physical output name filling its allocated width".into();
    }
    let mut view = dynamic_view(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    let mut incoming = playing.clone();
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.tracked_output = "A".into();
    }
    view.install(
        preparation
            .prepare(&incoming, viewport, repository, true)
            .unwrap(),
        ms(10),
        true,
    );
    view.update(&incoming, 2);
    view.render(ms(10), true);
    for time in [60, 120, 200, 235, 280, 347, 460] {
        let frame = view.render(ms(time), true);
        let bounds = |field| {
            frame
                .sprites
                .iter()
                .find(|sprite| sprite.field == Some(field))
                .unwrap()
                .geometry
                .bounds
        };
        assert!(
            bounds(Field::Output).x + bounds(Field::Output).width <= bounds(Field::Separator).x,
            "retained separator must clear the departing Output at {time} ms"
        );
    }
}

fn identity_row_fades_before_lowering_the_footer(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let presentation = fixture("paused");
    let Presentation::NowPlaying(value) = &presentation else {
        panic!("Now Playing");
    };
    let layout = roonscape_renderer::NowPlayingLayout::for_presentation(value, viewport);
    let prepared = preparation
        .prepare(&presentation, viewport, repository, true)
        .unwrap();
    let PreparedContent::NowPlaying(content) = &prepared.content else {
        panic!("Now Playing");
    };
    let travel = content.ordinary_identity.height + layout.footer_gap_px as f32;
    let mut view = dynamic_view(prepared, 1);
    let first = view.render(ms(4_000), true);
    let top = progress_top(&first);
    for (time, opacity, lowered, wakeup, active) in [
        (13_999, 1.0, 0.0, Some(ms(14_000)), false),
        (14_000, 1.0, 0.0, None, true),
        (14_250, 0.5, 0.0, None, true),
        (14_500, 0.0, 0.0, None, true),
        (14_750, 0.0, 0.5, None, true),
        (15_000, 0.0, 1.0, None, false),
        (16_000, 0.0, 1.0, None, false),
    ] {
        let frame = view.render(ms(time), true);
        close(progress_top(&frame), top + travel * lowered);
        assert_identity_alpha(&frame, opacity);
        assert_eq!(view.wakeup(), wakeup);
        assert_eq!(view.active(ms(time)), active);
    }
}

fn progress_top(scene: &Scene<'_>) -> f32 {
    scene
        .sprites
        .iter()
        .find(|sprite| sprite.geometry.kind == SpriteKind::Progress)
        .unwrap()
        .geometry
        .bounds
        .y
}

fn lowered_timing_slot_respects_the_footer_anchor(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::Field;

    for viewport in representative_viewports::REPRESENTATIVE_VIEWPORTS {
        for scenario in [
            "paused",
            "indeterminate-progress",
            "lyrics-reel-lift-tour-paused",
        ] {
            let presentation = fixture(scenario);
            let Presentation::NowPlaying(value) = &presentation else {
                panic!("Now Playing");
            };
            let layout = roonscape_renderer::NowPlayingLayout::for_presentation(value, viewport);
            let prepared = preparation
                .prepare(&presentation, viewport, repository, true)
                .unwrap();
            let PreparedContent::NowPlaying(content) = &prepared.content else {
                panic!("Now Playing");
            };
            let identity = if value.lyrics.is_some() {
                &content.lyric_identity
            } else {
                &content.ordinary_identity
            };
            let travel = identity.height + layout.footer_gap_px as f32;
            let timing_height = layout.timing_height_px() as f32;
            let anchor = layout.footer_anchor.bottom_viewport_y_px as f32;
            let progress_height = (layout.progress_fill_height_px + layout.time_spacing_px) as f32
                + content.time_height;
            let mut view = dynamic_view(prepared, 1);
            let raised = view.render(ms(0), false);
            let lowered = view.render(ms(10_000), false);
            assert_identity_alpha(&raised, 1.0);
            assert_identity_alpha(&lowered, 0.0);
            let timing_elements = if let Some(progress) = &value.progress {
                let slot_bottom = progress_top(&lowered) + (timing_height + progress_height) / 2.0;
                close(slot_bottom, anchor);
                1 + progress.elapsed.chars().count() + progress.remaining.chars().count()
            } else {
                let activity = value.activity.as_ref().unwrap();
                activity.waveform.reference_heights_percent.len() + 2
            };
            let timing = |scene: &Scene<'_>| {
                scene
                    .sprites
                    .iter()
                    .filter(|sprite| sprite.field.is_none() && sprite.geometry.fade_bottom == 0.0)
                    .map(|sprite| sprite.geometry.bounds)
                    .collect::<Vec<_>>()
            };
            let (raised_timing, lowered_timing) = (timing(&raised), timing(&lowered));
            assert_eq!(
                raised_timing.len(),
                timing_elements,
                "{scenario} at {viewport:?}"
            );
            assert_eq!(
                lowered_timing.len(),
                timing_elements,
                "{scenario} at {viewport:?}"
            );
            assert!(anchor + 12.0 <= viewport.height_px as f32);
            for (before, after) in raised_timing.iter().zip(lowered_timing) {
                close(after.y - before.y, travel);
                close(after.x, before.x);
                close(after.width, before.width);
                close(after.height, before.height);
                assert!(after.y + after.height + 12.0 <= viewport.height_px as f32);
            }
            let metadata_y = |scene: &Scene<'_>| {
                scene
                    .sprites
                    .iter()
                    .filter(|sprite| {
                        matches!(
                            sprite.field,
                            Some(Field::Title | Field::Artist | Field::Album)
                        )
                    })
                    .map(|sprite| sprite.geometry.bounds.y)
                    .collect::<Vec<_>>()
            };
            assert!(!metadata_y(&raised).is_empty());
            assert_eq!(metadata_y(&raised), metadata_y(&lowered));
        }
    }
}

fn lyric_reel_expands_below_its_fixed_primary_position(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let Presentation::NowPlaying(paused) = fixture("paused") else {
        panic!("Now Playing");
    };
    let mut presentation = fixture("lyrics-reel-capacity");
    let Presentation::NowPlaying(value) = &mut presentation else {
        panic!("Now Playing");
    };
    value.status = paused.status;
    let prepared = preparation
        .prepare(&presentation, Viewport::new(1280, 720), repository, true)
        .unwrap();
    let primary_ink = qt_window::Color::new(prepared.palette.primary_text, 1.0);
    let mut view = dynamic_view(prepared, 1);
    let raised = view.render(ms(0), true);
    let select_cues = |scene: &Scene<'_>| {
        scene
            .sprites
            .iter()
            .map(|sprite| sprite.geometry)
            .filter(|geometry| geometry.fade_bottom > 0.0)
            .collect::<Vec<_>>()
    };
    let raised_cues = select_cues(&raised);
    let focal = |cues: &[qt_window::SpriteGeometry]| {
        cues.iter()
            .copied()
            .find(|cue| {
                cue.color.red == primary_ink.red
                    && cue.color.green == primary_ink.green
                    && cue.color.blue == primary_ink.blue
            })
            .unwrap()
    };
    let clip_bottom = |cue: qt_window::SpriteGeometry| cue.clip.y + cue.clip.height;
    let initial = focal(&raised_cues);
    let margin = progress_top(&raised) - clip_bottom(initial);
    assert!(margin > 0.0);
    for time in [10_750, 11_000] {
        let frame = view.render(ms(time), true);
        let cues = select_cues(&frame);
        let current = focal(&cues);
        let timing_y = progress_top(&frame);
        assert!(timing_y > progress_top(&raised));
        close(timing_y - clip_bottom(current), margin);
        close(current.clip.y, initial.clip.y);
        close(current.fade_bottom, initial.fade_bottom);
        close(current.bounds.y, initial.bounds.y);
        close(current.bounds.width, initial.bounds.width);
        close(current.bounds.height, initial.bounds.height);
        assert!(cues.iter().any(|cue| {
            cue.bounds.y + cue.bounds.height > clip_bottom(initial)
                && cue.bounds.y < clip_bottom(current)
        }));
    }
}

fn reel_sprites(scene: &Scene<'_>) -> Vec<(f32, f32)> {
    scene
        .sprites
        .iter()
        .filter(|sprite| sprite.geometry.fade_bottom > 0.0)
        .map(|sprite| (sprite.geometry.bounds.y, sprite.geometry.color.alpha))
        .collect()
}

fn prepare_identity_transition<'window>(
    preparation: &mut PresentationPreparation<'window>,
    repository: &Path,
    presentation: &Presentation,
) -> PreparedPresentation<'window> {
    preparation
        .prepare(presentation, Viewport::new(1280, 720), repository, true)
        .unwrap()
}

fn identity_name_changes_keep_the_lyric_reel_visible(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    use qt_window::Field;

    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    for name in [Field::Output, Field::Zone] {
        for (starts_at, identity_alpha) in [(1_000, 1.0), (12_000, 0.0)] {
            let mut view = dynamic_view(
                prepare_identity_transition(preparation, repository, &outgoing),
                1,
            );
            let raised_reel = reel_sprites(&view.render(ms(0), true));
            assert!(!raised_reel.is_empty());
            let before = view.render(ms(starts_at), true);
            assert_identity_alpha(&before, identity_alpha);
            let mut renamed = outgoing.clone();
            let Presentation::NowPlaying(value) = &mut renamed else {
                panic!("Now Playing");
            };
            match name {
                Field::Output => value.tracked_output = "Main Speakers".into(),
                Field::Zone => value.tracked_zone = "Living Room + Kitchen".into(),
                _ => unreachable!(),
            }
            view.begin_departure(&renamed, ms(starts_at), true);
            for elapsed in [0, 112, 224, 225, 337, 449, 450, 1_100] {
                let now = ms(starts_at + elapsed);
                if elapsed == 225 {
                    let departing = view.render(now, true);
                    for cue in &raised_reel {
                        assert!(reel_sprites(&departing).contains(cue));
                    }
                    view.replace(
                        prepare_identity_transition(preparation, repository, &renamed),
                        &renamed,
                        2,
                        now,
                        true,
                    );
                }
                let frame = view.render(now, true);
                let sprites = reel_sprites(&frame);
                for cue in &raised_reel {
                    assert!(
                        sprites.contains(cue),
                        "{name:?} rename at {starts_at} ms, frame {elapsed} ms"
                    );
                }
                assert!(view.visible_lyrics());
            }
        }
    }
}

fn confirmed_absence_exits_from_inherited_artwork_geometry(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    for animated in [true, false] {
        for (side, confirmation_delay) in [
            (LayoutFlip::ArtworkLeft, 0),
            (LayoutFlip::ArtworkLeft, 700),
            (LayoutFlip::ArtworkRight, 0),
            (LayoutFlip::ArtworkRight, 700),
        ] {
            let mut incoming = fixture("playing");
            let Presentation::NowPlaying(value) = &mut incoming else {
                panic!("Now Playing");
            };
            value.title = Some("Incoming track".into());
            value.layout_flip = side;
            assert!(value.lyric_information.is_known());
            let confirmed = incoming.clone();
            if confirmation_delay > 0 {
                let Presentation::NowPlaying(value) = &mut incoming else {
                    unreachable!();
                };
                value.lyric_information = roonscape_renderer::LyricInformation::Pending;
            }
            let mut prepare = |presentation: &Presentation| {
                prepare_identity_transition(preparation, repository, presentation)
            };
            let mut view = dynamic_view(prepare(&outgoing), 1);
            let width =
                |scene: &Scene<'_>| scene.graphics.last().unwrap().geometry.artwork_bounds.width;
            let expected_ordinary =
                width(&dynamic_view(prepare(&confirmed), 1).render(ms(0), false));
            let compact = width(&view.render(ms(0), animated));
            close(width(&view.render(ms(11_000), animated)), compact);
            assert_eq!(view.wakeup(), None);

            view.begin_departure(&incoming, ms(12_000), animated);
            let reveal = view.reveal_at(ms(12_000), animated);
            view.replace(prepare(&incoming), &incoming, 2, reveal, animated);
            let at_replacement = view.render(reveal, animated);

            if !animated {
                if confirmation_delay == 0 {
                    close(width(&at_replacement), expected_ordinary);
                    assert!(expected_ordinary > compact);
                    assert!(!view.active(reveal));
                    assert_eq!(view.wakeup(), None);
                    close(
                        expected_ordinary,
                        width(&view.render(reveal + ms(900), false)),
                    );
                } else {
                    let deadline = reveal + ms(3_000);
                    close(width(&at_replacement), compact);
                    assert!(!view.active(reveal));
                    assert_eq!(view.wakeup(), Some(deadline));
                    let start = reveal + ms(confirmation_delay);
                    close(width(&view.render(start, false)), compact);
                    assert_eq!(view.wakeup(), Some(deadline));
                    view.update(&confirmed, 3);
                    let snapped = width(&view.render(start, false));
                    close(snapped, expected_ordinary);
                    assert!(snapped > compact);
                    assert!(!view.active(start));
                    assert_eq!(view.wakeup(), None);
                    close(snapped, width(&view.render(start + ms(900), false)));
                }
                continue;
            }

            if side == LayoutFlip::ArtworkLeft {
                close(width(&at_replacement), compact);
            }
            let start = reveal + ms(confirmation_delay);
            if confirmation_delay == 0 {
                assert_eq!(view.wakeup(), None);
            } else {
                let deadline = reveal + ms(3_000);
                assert_eq!(view.wakeup(), Some(deadline));
                close(width(&view.render(reveal + ms(1), true)), compact);
                close(width(&view.render(start, true)), compact);
                assert_eq!(view.wakeup(), Some(deadline));
                view.update(&confirmed, 3);
                view.render(start, true);
                assert_eq!(view.wakeup(), None);
            }
            let during_reveal = width(&view.render(start + ms(112), true));
            let halfway = width(&view.render(start + ms(290), true));
            let ordinary = width(&view.render(start + ms(580), true));
            assert!(compact < during_reveal && during_reveal < halfway && halfway < ordinary);
            close(ordinary, expected_ordinary);
            close(ordinary, width(&view.render(start + ms(900), true)));
            assert_eq!(view.wakeup(), None);
        }
    }
}

fn snapshot_presentation_with_cues(
    fixture_name: &str,
    title: &str,
    side: LayoutFlip,
    position_seconds: f64,
    cues: &[(f64, &str)],
) -> Presentation {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../shared/fixtures/{fixture_name}.json")),
    )
    .unwrap();
    let mut snapshot = parse_snapshot(&source).unwrap();
    snapshot.now_playing.as_mut().unwrap().title = Some(title.into());
    snapshot
        .timing
        .as_mut()
        .unwrap()
        .position
        .as_mut()
        .unwrap()
        .seconds = position_seconds;
    snapshot.lyrics = Some(roonscape_renderer::LyricState::Timed(
        roonscape_renderer::SynchronizedLyrics {
            cues: cues
                .iter()
                .map(|(at_seconds, text)| roonscape_renderer::LyricCue {
                    at_seconds: *at_seconds,
                    text: (*text).to_owned(),
                })
                .collect(),
        },
    ));
    let mut presentation = presentation_from_snapshot(&snapshot).unwrap();
    if let Presentation::NowPlaying(value) = &mut presentation {
        value.layout_flip = side;
    }
    presentation
}

fn short_opening_holds_inherited_lyrics_layout_until_preparation(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    let width = |scene: &Scene<'_>| scene.graphics.last().unwrap().geometry.artwork_bounds.width;
    for animated in [true, false] {
        for side in [LayoutFlip::ArtworkLeft, LayoutFlip::ArtworkRight] {
            let mut prepare = |presentation: &Presentation| {
                prepare_identity_transition(preparation, repository, presentation)
            };

            let short_cues = [(3.92, "Incoming opening"), (10.0, "Second line")];
            let mut pending = fixture("playing");
            if let Presentation::NowPlaying(value) = &mut pending {
                value.title = Some("Short opening track".into());
                value.layout_flip = side;
                value.lyrics = None;
                value.lyric_information = roonscape_renderer::LyricInformation::Pending;
            }
            let arriving = snapshot_presentation_with_cues(
                "playing",
                "Short opening track",
                side,
                0.154,
                &short_cues,
            );
            let preparing = snapshot_presentation_with_cues(
                "playing",
                "Short opening track",
                side,
                0.92,
                &short_cues,
            );

            let mut view = dynamic_view(prepare(&outgoing), 1);
            let compact = width(&view.render(ms(0), animated));
            close(width(&view.render(ms(11_000), animated)), compact);
            assert_eq!(view.wakeup(), None);

            view.begin_departure(&pending, ms(12_000), animated);
            let reveal = view.reveal_at(ms(12_000), animated);
            view.replace(prepare(&pending), &pending, 2, reveal, animated);
            let at_reveal = view.render(reveal, animated);
            if !animated || side == LayoutFlip::ArtworkLeft {
                close(width(&at_reveal), compact);
            }
            assert_eq!(view.wakeup(), Some(reveal + ms(3_000)));

            view.update(&arriving, 3);
            for offset in [154, 444, 919] {
                let scene = view.render(reveal + ms(offset), animated);
                close(width(&scene), compact);
                assert!(reel_sprites(&scene).is_empty());
                assert_eq!(view.wakeup(), None);
            }

            let prep_at = reveal + ms(920);
            view.install(prepare(&preparing), prep_at, animated);
            view.update(&preparing, 4);
            let prepared_scene = view.render(prep_at, animated);
            close(width(&prepared_scene), compact);
            assert!(!reel_sprites(&prepared_scene).is_empty());
            assert_eq!(view.wakeup(), None);

            let mid_cues = [(7.5, "Mid opening"), (15.0, "Second line")];
            let mid_opening = snapshot_presentation_with_cues(
                "playing",
                "Mid opening track",
                side,
                0.0,
                &mid_cues,
            );
            let mid_preparing = snapshot_presentation_with_cues(
                "playing",
                "Mid opening track",
                side,
                4.5,
                &mid_cues,
            );

            let mut view = dynamic_view(prepare(&outgoing), 1);
            close(width(&view.render(ms(0), animated)), compact);
            close(width(&view.render(ms(11_000), animated)), compact);
            view.begin_departure(&mid_opening, ms(12_000), animated);
            let reveal = view.reveal_at(ms(12_000), animated);
            view.replace(prepare(&mid_opening), &mid_opening, 2, reveal, animated);
            let at_reveal = view.render(reveal, animated);
            if !animated || side == LayoutFlip::ArtworkLeft {
                close(width(&at_reveal), compact);
            }
            assert_eq!(view.wakeup(), None);
            for offset in [1, 290, 3_000, 3_500, 4_400] {
                let scene = view.render(reveal + ms(offset), animated);
                close(width(&scene), compact);
                assert!(reel_sprites(&scene).is_empty());
                assert_eq!(view.wakeup(), None);
            }

            let prep_at = reveal + ms(4_500);
            view.install(prepare(&mid_preparing), prep_at, animated);
            view.update(&mid_preparing, 3);
            let prepared_scene = view.render(prep_at, animated);
            close(width(&prepared_scene), compact);
            assert!(!reel_sprites(&prepared_scene).is_empty());
            assert_eq!(view.wakeup(), None);
        }
    }
}

fn long_opening_exits_inherited_lyrics_layout_and_reenters_at_entry_lead(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    let cues = [(8.5, "Distant opening"), (18.0, "Second line")];
    let opening = snapshot_presentation_with_cues(
        "playing",
        "Long opening track",
        LayoutFlip::ArtworkLeft,
        0.0,
        &cues,
    );
    let preparing = snapshot_presentation_with_cues(
        "playing",
        "Long opening track",
        LayoutFlip::ArtworkLeft,
        5.5,
        &cues,
    );
    let width = |scene: &Scene<'_>| scene.graphics.last().unwrap().geometry.artwork_bounds.width;

    for animated in [true, false] {
        let mut prepare = |presentation: &Presentation| {
            prepare_identity_transition(preparation, repository, presentation)
        };
        let expected_ordinary = width(&dynamic_view(prepare(&opening), 1).render(ms(0), false));
        let mut view = dynamic_view(prepare(&outgoing), 1);
        let compact = width(&view.render(ms(0), animated));
        close(width(&view.render(ms(11_000), animated)), compact);

        view.begin_departure(&opening, ms(12_000), animated);
        let reveal = view.reveal_at(ms(12_000), animated);
        view.replace(prepare(&opening), &opening, 2, reveal, animated);
        let at_reveal = view.render(reveal, animated);
        assert_eq!(view.wakeup(), None);

        if animated {
            close(width(&at_reveal), compact);
            let halfway = width(&view.render(reveal + ms(290), true));
            let settled = width(&view.render(reveal + ms(580), true));
            assert!(compact < halfway && halfway < settled);
            close(settled, expected_ordinary);
        } else {
            close(width(&at_reveal), expected_ordinary);
        }

        let prep_at = reveal + ms(5_500);
        view.install(prepare(&preparing), prep_at, animated);
        view.update(&preparing, 3);
        let at_prep = view.render(prep_at, animated);
        if animated {
            close(width(&at_prep), expected_ordinary);
            let halfway = width(&view.render(prep_at + ms(290), true));
            let settled = width(&view.render(prep_at + ms(580), true));
            assert!(expected_ordinary > halfway && halfway > settled);
            close(settled, compact);
        } else {
            close(width(&at_prep), compact);
        }
        assert!(!reel_sprites(&view.render(prep_at + ms(580), animated)).is_empty());
    }
}

fn ordinary_now_playing_waits_for_entry_lead_for_short_openings(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("playing");
    let width = |scene: &Scene<'_>| scene.graphics.last().unwrap().geometry.artwork_bounds.width;
    let mut prepare = |presentation: &Presentation| {
        prepare_identity_transition(preparation, repository, presentation)
    };
    let expected_ordinary = width(&dynamic_view(prepare(&outgoing), 1).render(ms(0), false));

    for first_cue in [4.0, 7.5] {
        let cues = [(first_cue, "Fresh opening"), (15.0, "Second line")];
        let opening = snapshot_presentation_with_cues(
            "playing",
            "Fresh entry track",
            LayoutFlip::ArtworkLeft,
            0.0,
            &cues,
        );
        let preparing = snapshot_presentation_with_cues(
            "playing",
            "Fresh entry track",
            LayoutFlip::ArtworkLeft,
            first_cue - 3.0,
            &cues,
        );

        let mut view = dynamic_view(prepare(&outgoing), 1);
        close(width(&view.render(ms(0), true)), expected_ordinary);
        close(width(&view.render(ms(11_000), true)), expected_ordinary);

        view.begin_departure(&opening, ms(12_000), true);
        let reveal = view.reveal_at(ms(12_000), true);
        view.replace(prepare(&opening), &opening, 2, reveal, true);
        let before_lead_ms = ((first_cue - 3.0) * 1_000.0) as u64 - 1;
        for offset in [0, 500, before_lead_ms] {
            let scene = view.render(reveal + ms(offset), true);
            close(width(&scene), expected_ordinary);
            assert!(reel_sprites(&scene).is_empty());
            assert_eq!(view.wakeup(), None);
        }

        let prep_at = reveal + ms(before_lead_ms + 1);
        view.install(prepare(&preparing), prep_at, true);
        view.update(&preparing, 3);
        close(width(&view.render(prep_at, true)), expected_ordinary);
        let entered = view.render(prep_at + ms(580), true);
        assert!(width(&entered) < expected_ordinary);
        assert!(!reel_sprites(&entered).is_empty());
    }
}

fn replacement_during_discovery_keeps_compact_geometry_until_its_own_deadline(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    for animated in [true, false] {
        let mut prepare = |presentation: &Presentation| {
            prepare_identity_transition(preparation, repository, presentation)
        };
        let mut view = dynamic_view(prepare(&outgoing), 1);
        let artwork_width = |scene: &Scene<'_>| scene.graphics[0].geometry.artwork_bounds.width;
        let compact_artwork_width = artwork_width(&view.render(ms(0), animated));

        let mut second = fixture("paused");
        let Presentation::NowPlaying(value) = &mut second else {
            panic!("Now Playing");
        };
        value.title = Some("Second track".into());
        view.begin_departure(&second, ms(1000), animated);
        view.replace(prepare(&second), &second, 2, ms(1225), animated);
        close(
            artwork_width(&view.render(ms(2225), animated)),
            compact_artwork_width,
        );
        assert_eq!(view.wakeup(), Some(ms(4225)));

        let mut third = second.clone();
        let Presentation::NowPlaying(value) = &mut third else {
            panic!("Now Playing");
        };
        value.title = Some("Third track".into());
        if !animated {
            value.layout_flip = LayoutFlip::ArtworkRight;
        }
        view.begin_departure(&third, ms(4200), animated);
        view.observe_lyric_preparation(&third, true);
        close(
            artwork_width(&view.render(ms(4325), animated)),
            compact_artwork_width,
        );
        view.replace(prepare(&third), &third, 3, ms(4425), animated);
        view.observe_lyric_preparation(&third, false);
        view.render(ms(4425), animated);
        let width = artwork_width(&view.render(ms(7_424), animated));
        close(width, compact_artwork_width);
        assert_eq!(view.wakeup(), Some(ms(7_425)));
    }
}

fn reduced_animation_same_side_discovery_uses_exact_reveal_deadline(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    let mut prepare = |presentation: &Presentation| {
        prepare_identity_transition(preparation, repository, presentation)
    };
    let mut view = dynamic_view(prepare(&outgoing), 1);
    let artwork_width = |scene: &Scene<'_>| scene.graphics[0].geometry.artwork_bounds.width;
    let compact_artwork_width = artwork_width(&view.render(ms(0), false));

    let mut second = fixture("paused");
    let Presentation::NowPlaying(value) = &mut second else {
        panic!("Now Playing");
    };
    assert!(!value.lyric_information.is_known());
    value.title = Some("Second track".into());
    view.begin_departure(&second, ms(1_000), false);
    assert!(view.departure_complete(ms(1_000), false));
    let second_reveal = view.reveal_at(ms(1_000), false);
    assert_eq!(second_reveal, ms(1_000));
    view.replace(prepare(&second), &second, 2, second_reveal, false);
    close(
        artwork_width(&view.render(ms(1_000), false)),
        compact_artwork_width,
    );
    assert_eq!(view.wakeup(), Some(ms(4_000)));
    assert!(!view.active(ms(1_000)));

    let mut third = second.clone();
    let Presentation::NowPlaying(value) = &mut third else {
        panic!("Now Playing");
    };
    value.title = Some("Third track".into());
    view.begin_departure(&third, ms(3_900), false);
    view.observe_lyric_preparation(&third, true);
    assert!(view.departure_complete(ms(3_900), false));
    let third_reveal = view.reveal_at(ms(3_950), false);
    assert_eq!(third_reveal, ms(3_950));
    view.replace(prepare(&third), &third, 3, third_reveal, false);
    view.observe_lyric_preparation(&third, false);
    close(
        artwork_width(&view.render(ms(3_950), false)),
        compact_artwork_width,
    );
    assert_eq!(view.wakeup(), Some(ms(6_950)));
    close(
        artwork_width(&view.render(ms(6_949), false)),
        compact_artwork_width,
    );
    assert_eq!(view.wakeup(), Some(ms(6_950)));
    assert!(artwork_width(&view.render(ms(6_950), false)) > compact_artwork_width);
    assert!(!view.active(ms(6_950)));
    assert_eq!(view.wakeup(), Some(ms(10_000)));
    assert!(artwork_width(&view.render(ms(10_000), false)) > compact_artwork_width);
    assert_eq!(view.wakeup(), None);
}

fn grouping_keeps_the_lyric_reel_during_discovery_grace(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let mut outgoing = fixture("lyrics-reel-lift-tour-paused");
    let Presentation::NowPlaying(value) = &mut outgoing else {
        panic!("Now Playing");
    };
    let lyrics = value.lyrics.as_mut().unwrap();
    lyrics.handoff = Some(roonscape_renderer::LyricHandoff {
        target_index: lyrics.current_index + 1,
        elapsed: ms(238),
        duration: ms(480),
    });

    let mut grouped = outgoing.clone();
    let Presentation::NowPlaying(value) = &mut grouped else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    let restored = grouped.clone();
    let Presentation::NowPlaying(value) = &mut grouped else {
        panic!("Now Playing");
    };
    value.title = None;
    value.lyrics = None;
    value.lyric_information = roonscape_renderer::LyricInformation::Pending;
    let mut view = dynamic_view(
        prepare_identity_transition(preparation, repository, &outgoing),
        1,
    );
    let handoff = reel_sprites(&view.render(ms(0), true));
    assert!(handoff.len() > 1);

    view.begin_departure(&grouped, ms(1_000), true);
    assert_eq!(reel_sprites(&view.render(ms(1_112), true)), handoff);
    view.replace(
        prepare_identity_transition(preparation, repository, &grouped),
        &grouped,
        2,
        ms(1_225),
        true,
    );
    for time in [1_225, 1_337, 1_450, 4_000] {
        assert_eq!(reel_sprites(&view.render(ms(time), true)), handoff);
    }
    assert_eq!(view.wakeup(), Some(ms(4_225)));
    view.install(
        prepare_identity_transition(preparation, repository, &restored),
        ms(4_001),
        true,
    );
    view.update(&restored, 3);
    assert_eq!(reel_sprites(&view.render(ms(4_001), true)), handoff);

    let mut ungrouped = outgoing;
    let Presentation::NowPlaying(value) = &mut ungrouped else {
        panic!("Now Playing");
    };
    value.lyrics = None;
    value.lyric_information = roonscape_renderer::LyricInformation::Pending;
    view.begin_departure(&ungrouped, ms(5_000), true);
    view.replace(
        prepare_identity_transition(preparation, repository, &ungrouped),
        &ungrouped,
        4,
        ms(5_225),
        true,
    );
    assert_eq!(reel_sprites(&view.render(ms(8_224), true)), handoff);
    assert_eq!(view.wakeup(), Some(ms(8_225)));
    view.render(ms(8_225), true);
    assert!(reel_sprites(&view.render(ms(11_225), true)).is_empty());
}

fn a_playing_reel_lift_finishes_during_lyric_discovery(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let Presentation::NowPlaying(playing) = fixture("playing") else {
        panic!("Now Playing");
    };
    let mut outgoing = fixture("lyrics-reel-lift-tour-paused");
    let Presentation::NowPlaying(value) = &mut outgoing else {
        panic!("Now Playing");
    };
    value.status = playing.status;
    let lyrics = value.lyrics.as_mut().unwrap();
    lyrics.handoff = Some(roonscape_renderer::LyricHandoff {
        target_index: lyrics.current_index + 1,
        elapsed: ms(240),
        duration: ms(480),
    });
    let mut grouped = outgoing.clone();
    let Presentation::NowPlaying(value) = &mut grouped else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    let mut settled = grouped.clone();
    let Presentation::NowPlaying(value) = &mut settled else {
        panic!("Now Playing");
    };
    let lyrics = value.lyrics.as_mut().unwrap();
    lyrics.current_index = lyrics.handoff.take().unwrap().target_index;
    let expected = reel_sprites(
        &dynamic_view(
            prepare_identity_transition(preparation, repository, &settled),
            2,
        )
        .render(ms(0), true),
    );
    let Presentation::NowPlaying(value) = &mut grouped else {
        panic!("Now Playing");
    };
    value.lyrics = None;
    value.lyric_information = roonscape_renderer::LyricInformation::Pending;

    let mut view = dynamic_view(
        prepare_identity_transition(preparation, repository, &outgoing),
        1,
    );
    view.render(ms(0), true);
    view.begin_departure(&grouped, ms(100), true);
    let handoff = reel_sprites(&view.render(ms(325), true));
    assert!(!handoff.is_empty());
    assert!(!expected.is_empty());
    assert_ne!(handoff, expected);
    view.replace(
        prepare_identity_transition(preparation, repository, &grouped),
        &grouped,
        2,
        ms(325),
        true,
    );
    assert_eq!(reel_sprites(&view.render(ms(325), true)), handoff);
    let moving = reel_sprites(&view.render(ms(445), true));
    assert_ne!(moving, handoff);
    assert_ne!(moving, expected);
    assert_eq!(reel_sprites(&view.render(ms(565), true)), expected);
}

fn a_different_timeline_replaces_the_reel_during_discovery(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    let mut different = outgoing.clone();
    let Presentation::NowPlaying(value) = &mut different else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    let lyrics = value.lyrics.as_mut().unwrap();
    lyrics.timeline_signature += 1;
    let mut timeline = lyrics.timeline.to_vec();
    timeline[lyrics.current_index] = "Lyrics from the new timeline".into();
    lyrics.timeline = timeline.into();
    let mut grouped = different.clone();
    let Presentation::NowPlaying(value) = &mut grouped else {
        panic!("Now Playing");
    };
    value.lyrics = None;
    value.lyric_information = roonscape_renderer::LyricInformation::Pending;

    let mut view = dynamic_view(
        prepare_identity_transition(preparation, repository, &outgoing),
        1,
    );
    view.render(ms(0), true);
    view.begin_departure(&grouped, ms(100), true);
    view.replace(
        prepare_identity_transition(preparation, repository, &grouped),
        &grouped,
        2,
        ms(325),
        true,
    );
    let discovered_at = ms(437);
    let retained = reel_sprites(&view.render(discovered_at, true));
    assert!(!retained.is_empty());
    assert!(!view.replaces_discovered_lyrics(&grouped));
    assert!(view.replaces_discovered_lyrics(&different));
    view.begin_departure(&different, discovered_at, true);
    assert_eq!(reel_sprites(&view.render(discovered_at, true)), retained);
    let faded_at = discovered_at + ms(225);
    assert!(reel_sprites(&view.render(faded_at, true)).is_empty());
    view.replace(
        prepare_identity_transition(preparation, repository, &different),
        &different,
        3,
        faded_at,
        true,
    );
    assert!(reel_sprites(&view.render(faded_at, true)).is_empty());
    let revealing = reel_sprites(&view.render(faded_at + Duration::from_micros(112_500), true));
    assert!(!revealing.is_empty());
    assert!(
        revealing
            .iter()
            .all(|(_, alpha)| *alpha > 0.0 && *alpha <= 0.5)
    );
    assert!(!view.replaces_discovered_lyrics(&different));
}

fn a_rename_continues_an_active_lyric_reveal(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    let mut next = outgoing.clone();
    let Presentation::NowPlaying(value) = &mut next else {
        panic!("Now Playing");
    };
    value.title = Some("Another track".into());
    value.lyrics.as_mut().unwrap().timeline_signature += 1;
    let mut renamed = next.clone();
    let Presentation::NowPlaying(value) = &mut renamed else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    for flip_layout in [false, true] {
        let mut view = dynamic_view(
            prepare_identity_transition(preparation, repository, &outgoing),
            1,
        );
        view.render(ms(0), true);
        view.begin_departure(&next, ms(100), true);
        view.replace(
            prepare_identity_transition(preparation, repository, &next),
            &next,
            2,
            ms(325),
            true,
        );
        let interrupted_at = ms(437);
        let visible = reel_sprites(&view.render(interrupted_at, true));
        assert!(!visible.is_empty());
        assert!(
            visible
                .iter()
                .all(|(_, alpha)| *alpha > 0.0 && *alpha < 1.0)
        );

        view.begin_departure(&renamed, interrupted_at, true);
        assert_eq!(reel_sprites(&view.render(interrupted_at, true)), visible);
        let continuing = reel_sprites(&view.render(ms(520), true));
        assert_eq!(continuing.len(), visible.len());
        for ((_, actual), (_, before)) in continuing.iter().zip(visible) {
            assert!(*actual > before);
        }
        if flip_layout {
            let Presentation::NowPlaying(value) = &mut renamed else {
                panic!("Now Playing");
            };
            value.layout_flip = LayoutFlip::ArtworkRight;
            view.begin_departure(&renamed, ms(520), true);
            assert_eq!(reel_sprites(&view.render(ms(520), true)), continuing);
            let midway = ms(520) + Duration::from_micros(112_500);
            let fading = reel_sprites(&view.render(midway, true));
            assert_eq!(fading.len(), continuing.len());
            for ((_, actual), (_, before)) in fading.iter().zip(continuing) {
                close(*actual, before * 0.5);
            }
            assert!(
                reel_sprites(&view.render(ms(745), true))
                    .iter()
                    .all(|(_, alpha)| *alpha == 0.0)
            );
            break;
        }
        let renamed_at = interrupted_at + ms(225);
        view.replace(
            prepare_identity_transition(preparation, repository, &renamed),
            &renamed,
            3,
            renamed_at,
            true,
        );
        let settled = reel_sprites(&view.render(renamed_at, true));
        assert!(!settled.is_empty());
        assert!(settled.iter().all(|(_, alpha)| *alpha == 1.0));
    }
}

fn a_new_timeline_fades_out_the_reel_after_an_interrupted_rename(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let outgoing = fixture("lyrics-reel-lift-tour-paused");
    let mut renamed = outgoing.clone();
    let Presentation::NowPlaying(value) = &mut renamed else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    let mut next = renamed.clone();
    let Presentation::NowPlaying(value) = &mut next else {
        panic!("Now Playing");
    };
    value.title = Some("Another track".into());
    value.lyrics.as_mut().unwrap().timeline_signature += 1;
    let mut view = dynamic_view(
        prepare_identity_transition(preparation, repository, &outgoing),
        1,
    );
    view.render(ms(0), true);
    view.begin_departure(&renamed, ms(100), true);
    view.replace(
        prepare_identity_transition(preparation, repository, &renamed),
        &renamed,
        2,
        ms(325),
        true,
    );
    let interrupted_at = ms(437);
    let visible = reel_sprites(&view.render(interrupted_at, true));
    assert!(!visible.is_empty());

    view.begin_departure(&next, interrupted_at, true);
    assert_eq!(reel_sprites(&view.render(interrupted_at, true)), visible);
    let midway = interrupted_at + Duration::from_micros(112_500);
    let fading = reel_sprites(&view.render(midway, true));
    assert_eq!(fading.len(), visible.len());
    for ((_, actual), (_, before)) in fading.iter().zip(visible) {
        close(*actual, before * 0.5);
    }
    assert!(reel_sprites(&view.render(interrupted_at + ms(225), true)).is_empty());
}

fn interrupted_entry_from_idle_fades_the_identity_from_full_opacity(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let idle = fixture("stopped");
    let mut paused = fixture("paused");
    let Presentation::NowPlaying(value) = &mut paused else {
        panic!("Now Playing");
    };
    value.layout_flip = LayoutFlip::ArtworkRight;
    let mut view = dynamic_view(
        preparation
            .prepare(&idle, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    view.begin_departure(&paused, ms(1_000), true);
    view.replace(
        preparation
            .prepare(&paused, viewport, repository, true)
            .unwrap(),
        &paused,
        2,
        ms(1_225),
        true,
    );

    let entry = view.render(ms(1_225), true);
    assert_identity_alpha(&entry, 1.0);
    assert_eq!(view.wakeup(), Some(ms(11_225)));
    let interrupted_at = ms(1_337);
    let revealing = view.render(interrupted_at, true);
    close(progress_top(&entry), progress_top(&revealing));
    assert_identity_alpha(&revealing, 1.0);
    assert!(progress_alpha(&revealing) < 1.0);

    let mut next = paused.clone();
    if let Presentation::NowPlaying(value) = &mut next {
        value.title = Some("Another track".into());
    }
    view.begin_departure(&next, interrupted_at, true);
    let interrupted = view.render(interrupted_at, true);
    assert_identity_alpha(&interrupted, 1.0);
    close(progress_alpha(&revealing), progress_alpha(&interrupted));
    let midway = interrupted_at + Duration::from_micros(112_500);
    assert_identity_alpha(&view.render(midway, true), 0.5);
    assert_identity_alpha(&view.render(interrupted_at + ms(225), true), 0.0);
}

fn recovery_before_a_status_screen_paint_shows_the_new_identity_immediately(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let paused = fixture("paused");
    let mut view = dynamic_view(
        preparation
            .prepare(&paused, viewport, repository, true)
            .unwrap(),
        1,
    );
    let upper = progress_top(&view.render(ms(0), true));
    assert!(progress_top(&view.render(ms(11_000), true)) > upper);
    view.observe_status_screen();
    let mut renamed = paused;
    let Presentation::NowPlaying(value) = &mut renamed else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    let prepared = preparation
        .prepare(&renamed, viewport, repository, true)
        .unwrap();
    let expected_zone = {
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("Now Playing");
        };
        content
            .ordinary_identity
            .text
            .last()
            .unwrap()
            .text
            .sprite(
                0.0,
                0.0,
                qt_window::Color::new(WHITE, 1.0),
                Rect::viewport(viewport),
            )
            .texture
            .unwrap()
            .identity()
    };
    view.begin_departure(&renamed, ms(12_000), true);
    view.render(ms(12_000), true);
    view.replace(prepared, &renamed, 2, ms(12_225), true);

    let recovered = view.render(ms(12_225), true);
    assert_identity_alpha(&recovered, 1.0);
    close(progress_top(&recovered), upper);
    assert_eq!(view.wakeup(), Some(ms(22_225)));
    let zone = recovered
        .sprites
        .iter()
        .find(|sprite| sprite.field == Some(qt_window::Field::Zone))
        .unwrap();
    assert_eq!(zone.texture.as_ref().unwrap().identity(), expected_zone);
}

fn a_slow_rename_gets_a_full_hold_after_its_text_is_visible(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let paused = fixture("paused");
    let mut view = dynamic_view(
        preparation
            .prepare(&paused, viewport, repository, true)
            .unwrap(),
        1,
    );
    let upper = progress_top(&view.render(ms(0), true));
    assert!(progress_top(&view.render(ms(11_000), true)) > upper);
    let mut renamed = paused;
    let Presentation::NowPlaying(value) = &mut renamed else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    view.begin_departure(&renamed, ms(12_000), true);
    view.render(ms(12_000), true);
    let waiting = view.render(ms(23_000), true);
    close(progress_top(&waiting), upper);
    assert_eq!(view.wakeup(), None);
    view.replace(
        preparation
            .prepare(&renamed, viewport, repository, true)
            .unwrap(),
        &renamed,
        2,
        ms(23_100),
        true,
    );
    view.render(ms(23_200), true);
    assert_eq!(view.wakeup(), None);
    assert_identity_alpha(&view.render(ms(23_325), true), 1.0);
    assert_eq!(view.wakeup(), Some(ms(33_325)));
}

fn assert_identity_alpha(scene: &Scene<'_>, opacity: f32) {
    use qt_window::Field;

    for field in [
        Field::OutputLabel,
        Field::Output,
        Field::Separator,
        Field::ZoneLabel,
        Field::Zone,
    ] {
        let sprite = scene
            .sprites
            .iter()
            .find(|sprite| sprite.field == Some(field))
            .unwrap();
        close(sprite.geometry.color.alpha, opacity);
    }
}

fn hidden_identity_stays_hidden_during_reduced_animation_departure(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let paused = fixture("paused");
    let mut view = dynamic_view(
        preparation
            .prepare(&paused, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), false);
    assert_identity_alpha(&view.render(ms(10_000), false), 0.0);

    let mut renamed = paused;
    let Presentation::NowPlaying(value) = &mut renamed else {
        panic!("Now Playing");
    };
    value.tracked_zone = "Living Room + Kitchen".into();
    view.begin_departure(&renamed, ms(11_000), false);
    assert_identity_alpha(&view.render(ms(11_000), false), 0.0);
    assert_identity_alpha(&view.render(ms(13_000), false), 0.0);
    view.replace(
        preparation
            .prepare(&renamed, viewport, repository, true)
            .unwrap(),
        &renamed,
        2,
        ms(13_500),
        false,
    );
    assert_identity_alpha(&view.render(ms(13_500), false), 1.0);
    assert_eq!(view.wakeup(), Some(ms(23_500)));
    assert_identity_alpha(&view.render(ms(23_500), false), 0.0);

    view.begin_departure(&fixture("disconnected"), ms(24_000), false);
    assert_identity_alpha(&view.render(ms(24_000), false), 0.0);
}

fn routine_now_playing_updates_do_not_reveal_the_identity_row(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let paused = fixture("paused");
    let mut view = dynamic_view(
        preparation
            .prepare(&paused, viewport, repository, true)
            .unwrap(),
        1,
    );
    view.render(ms(0), true);
    let mut next = paused.clone();
    let Presentation::NowPlaying(value) = &mut next else {
        panic!("Now Playing");
    };
    value.title = Some("Next song".into());
    view.begin_departure(&next, ms(10_100), true);
    assert_identity_alpha(&view.render(ms(10_100), true), 0.8);
    view.replace(
        preparation
            .prepare(&next, viewport, repository, true)
            .unwrap(),
        &next,
        2,
        ms(10_325),
        true,
    );
    assert_identity_alpha(&view.render(ms(10_350), true), 0.3);
    let lowered = view.render(ms(11_000), true);
    let lowered_y = progress_top(&lowered);
    assert_identity_alpha(&lowered, 0.0);

    let mut playing = fixture("playing");
    let Presentation::NowPlaying(value) = &mut playing else {
        panic!("Now Playing");
    };
    value.title = Some("Next song".into());
    value.playback_position_seconds = Some(50.0);
    view.update(&playing, 3);
    assert_identity_alpha(&view.render(ms(11_250), true), 0.0);

    let lyrics = fixture("lyrics-reel-capacity");
    let Presentation::NowPlaying(value) = &mut playing else {
        panic!("Now Playing");
    };
    let Presentation::NowPlaying(lyrics) = lyrics else {
        panic!("Now Playing");
    };
    value.lyrics = lyrics.lyrics;
    value.lyric_information = roonscape_renderer::LyricInformation::Known {
        short_opening: false,
    };
    view.install(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        ms(12_000),
        true,
    );
    view.update(&playing, 4);
    assert_identity_alpha(&view.render(ms(12_250), true), 0.0);
    let synchronized = view.render(ms(13_000), true);
    assert_identity_alpha(&synchronized, 0.0);
    close(progress_top(&synchronized), lowered_y);

    let Presentation::NowPlaying(value) = &mut playing else {
        panic!("Now Playing");
    };
    value.layout_flip = LayoutFlip::ArtworkRight;
    value.title = Some("Next layout".into());
    view.begin_departure(&playing, ms(13_100), true);
    let departing = view.render(ms(13_200), true);
    assert_identity_alpha(&departing, 0.0);
    close(progress_top(&departing), lowered_y);
    view.replace(
        preparation
            .prepare(&playing, viewport, repository, true)
            .unwrap(),
        &playing,
        5,
        ms(13_325),
        true,
    );
    let flipped = view.render(ms(13_600), true);
    assert_identity_alpha(&flipped, 0.0);
    close(progress_top(&flipped), lowered_y);
}

fn remaining_time_aligns_with_progress_rail_end(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(1280, 720);
    let mut presentation = fixture("paused");
    for layout_flip in [LayoutFlip::ArtworkLeft, LayoutFlip::ArtworkRight] {
        let Presentation::NowPlaying(value) = &mut presentation else {
            panic!("expected Now Playing");
        };
        value.layout_flip = layout_flip;
        let progress = value.progress.as_mut().unwrap();
        progress.elapsed = "0:30".into();
        progress.remaining = "−1:17".into();

        let prepared = preparation
            .prepare(&presentation, viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            panic!("expected Now Playing content");
        };
        let last_digit = &content.digits[&'7'];
        let glyph_end = last_digit.width - last_digit.bounds.x;
        let digit_texture = last_digit
            .sprite(
                0.0,
                0.0,
                qt_window::Color::default(),
                Rect::viewport(viewport),
            )
            .texture
            .unwrap()
            .identity();

        let scene = dynamic_view(prepared, 1).render(ms(0), false);
        let rail = scene
            .sprites
            .iter()
            .find(|sprite| sprite.geometry.kind == SpriteKind::Progress)
            .unwrap()
            .geometry
            .bounds;
        let digit = scene
            .sprites
            .iter()
            .find(|sprite| {
                sprite.texture.as_ref().map(|texture| texture.identity()) == Some(digit_texture)
            })
            .unwrap()
            .geometry
            .bounds;
        close(digit.x + glyph_end, rail.x + rail.width);
    }
}

fn continuous_progress(preparation: &mut PresentationPreparation<'_>, repository: &Path) {
    let viewport = Viewport::new(1280, 720);
    let mut outgoing = fixture("playing");
    if let Presentation::NowPlaying(value) = &mut outgoing {
        let progress = value.progress.as_mut().unwrap();
        progress.fraction = 0.8;
        value.playback_position_seconds = Some(80.0);
    }
    let first = preparation
        .prepare(&outgoing, viewport, repository, true)
        .unwrap();
    let old_palette = first.palette;
    let mut view = dynamic_view(first, 1);
    view.render(ms(0), true);
    let mut incoming = fixture("light-artwork");
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.title = Some("Incoming progress".into());
        let progress = value.progress.as_mut().unwrap();
        progress.fraction = 0.3;
        progress.elapsed = "0:30".into();
        progress.remaining = "−1:10".into();
        value.playback_position_seconds = Some(30.0);
    }
    let prepared = preparation
        .prepare(&incoming, viewport, repository, true)
        .unwrap();
    let new_palette = prepared.palette;
    let PreparedContent::NowPlaying(content) = &prepared.content else {
        panic!()
    };
    let glyphs = content
        .digits
        .iter()
        .map(|(ch, glyph)| {
            let sprite = glyph.sprite(
                0.0,
                0.0,
                qt_window::Color::new(new_palette.muted_text, 1.0),
                qt_window::Rect::viewport(viewport),
            );
            (sprite.texture.unwrap().identity(), *ch)
        })
        .collect::<std::collections::HashMap<_, _>>();
    let numerals = |scene: &Scene<'_>| {
        scene
            .sprites
            .iter()
            .filter_map(|sprite| {
                let ch = glyphs.get(&sprite.texture.as_ref()?.identity())?;
                close(sprite.geometry.color.alpha, 1.0);
                Some(*ch)
            })
            .collect::<String>()
    };
    let fill = |scene: &Scene<'_>| {
        scene
            .sprites
            .iter()
            .find(|sprite| sprite.geometry.kind == SpriteKind::Progress)
            .unwrap()
            .geometry
    };
    view.begin_departure(&incoming, ms(10), true);
    for time in [10, 120, 234] {
        let frame = view.render(ms(time), true);
        close(progress_alpha(&frame), 1.0);
        close(fill(&frame).uv.x, 0.8);
    }
    view.replace(prepared, &incoming, 2, ms(235), true);
    for (time, fraction) in [(235.0, 0.8), (291.25, 0.55), (347.5, 0.3), (460.0, 0.3)] {
        let frame = view.render(Duration::from_secs_f64(time / 1000.0), true);
        close(fill(&frame).uv.x, fraction);
        close(progress_alpha(&frame), 1.0);
        assert_eq!(numerals(&frame), "0:30−1:10");
        let palette = old_palette.mix(
            new_palette,
            scene::motion_phase((time - 235.0) / 225.0, 0.0, 1.0),
        );
        assert_color(fill(&frame).color, palette.progress_fill, 1.0);
        assert_color(fill(&frame).secondary, palette.progress_track, 1.0);
    }
    // The incoming rail survives absent duration, without any outgoing numerals.
    let mut missing = incoming.clone();
    if let Presentation::NowPlaying(value) = &mut missing {
        value.title = Some("Waiting for timing".into());
        value.progress = None;
        value.playback_position_seconds = None;
        value.timing_grace_active = true;
        value.activity = None;
    }
    view.replace(
        preparation
            .prepare(&missing, viewport, repository, true)
            .unwrap(),
        &missing,
        3,
        ms(500),
        true,
    );
    let frame = view.render(ms(500), true);
    close(fill(&frame).uv.x, 0.3);
    assert_eq!(numerals(&frame), "");
    let frame = view.render(ms(568), true);
    close(fill(&frame).uv.x, 0.0);
    close(progress_alpha(&frame), 1.0);
    if let Presentation::NowPlaying(value) = &mut missing {
        value.playback_position_seconds = Some(12.0);
    }
    view.update(&missing, 4);
    assert_eq!(numerals(&view.render(ms(600), true)), "0:12");
    view.update(&incoming, 5);
    let frame = view.render(ms(650), true);
    close(fill(&frame).uv.x, 0.0);
    assert_eq!(numerals(&frame), "0:30−1:10");
    close(fill(&view.render(ms(718), true)).uv.x, 0.3);
    // A new seek interrupts travel immediately; reduced animation settles it.
    if let Presentation::NowPlaying(value) = &mut incoming {
        value.progress.as_mut().unwrap().fraction = 0.9;
        value.playback_position_seconds = Some(90.0);
    }
    view.update(&incoming, 6);
    close(fill(&view.render(ms(800), true)).uv.x, 0.3);
    let before = fill(&view.render(ms(840), true)).uv.x;
    view.replace(
        preparation
            .prepare(&outgoing, viewport, repository, true)
            .unwrap(),
        &outgoing,
        7,
        ms(840),
        true,
    );
    close(fill(&view.render(ms(840), true)).uv.x, before);
    close(fill(&view.render(ms(841), false)).uv.x, 0.8);
    // Grace expiry removes the retained rail using the existing timing fade.
    if let Presentation::NowPlaying(value) = &mut missing {
        value.timing_grace_active = false;
    }
    view.update(&missing, 8);
    view.render(ms(900), true);
    assert!(
        !view
            .render(ms(1400), true)
            .sprites
            .iter()
            .any(|sprite| sprite.geometry.kind == SpriteKind::Progress)
    );
    if let Presentation::NowPlaying(value) = &mut missing {
        value.timing_grace_active = true;
    }
    view.replace(
        preparation
            .prepare(&missing, viewport, repository, true)
            .unwrap(),
        &missing,
        9,
        ms(1500),
        true,
    );
    assert!(
        !view
            .render(ms(1500), true)
            .sprites
            .iter()
            .any(|sprite| sprite.geometry.kind == SpriteKind::Progress),
        "a rail that already expired is not an outgoing rail to retain"
    );
}

fn oversized_metadata_preserves_native_geometry(
    preparation: &mut PresentationPreparation<'_>,
    repository: &Path,
) {
    let viewport = Viewport::new(3840, 2160);
    for role in ["title", "artist", "album"] {
        let mut presentation = fixture("playing");
        let Presentation::NowPlaying(value) = &mut presentation else {
            unreachable!()
        };
        let text = Some(format!(
            "{} alpha beta gamma delta epsilon",
            "W".repeat(200)
        ));
        match role {
            "title" => {
                value.title = text;
                value.artist = None;
                value.album = None;
            }
            "artist" => {
                value.artist = text;
                value.album = None;
            }
            _ => value.album = text,
        }
        let prepared = preparation
            .prepare(&presentation, viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = &prepared.content else {
            unreachable!()
        };
        let mut found_tiled = false;
        for text in &content.metadata.ordinary {
            let sprite = text.text.sprite(
                0.0,
                0.0,
                qt_window::Color::default(),
                qt_window::Rect::viewport(viewport),
            );
            if let Some(tiles) = &sprite.tiles {
                found_tiled = true;
                assert!(tiles.len() > 1);
                assert_eq!(tiles[0].bounds.x, 0.0);
                let last = tiles.last().unwrap();
                assert!((last.bounds.x + last.bounds.width - 1.0).abs() < 0.00001);
                for tile in tiles.iter() {
                    let width = tile.bounds.width * text.text.bounds.width / tile.uv.width;
                    let height = tile.bounds.height * text.text.bounds.height / tile.uv.height;
                    assert!(width <= 4096.01 && height <= 4096.01);
                }
            }
        }
        assert!(
            found_tiled,
            "oversized {role} exercises bounded native uploads"
        );
        // A later ordinary snapshot must still prepare with complete metadata.
        let next = preparation
            .prepare(&fixture("playing"), viewport, repository, true)
            .unwrap();
        let PreparedContent::NowPlaying(content) = &next.content else {
            unreachable!()
        };
        assert_eq!(content.metadata.ordinary.len(), 3);
    }
}

fn render_loop_paces_after_idle_and_drains_painted_on_quit(window: &Window) {
    const RESUME_EVENT: i32 = 1;
    const WATCHDOG: i32 = 2;

    enum Phase {
        Warmup,
        Idle,
        Resumed,
        FinalInFlight,
    }

    struct Probe {
        phase: Phase,
        warmup_paints: usize,
        warmup_scene: Option<u64>,
        last_frame: u64,
        timed_out: bool,
        resumed_times: Vec<i64>,
        refresh_millihertz: u32,
        final_serial: Option<u64>,
        final_painted: bool,
    }

    impl WindowEvents for Probe {
        fn render(&mut self, frame: &RenderFrame<'_>) {
            self.refresh_millihertz = frame.rate;
            match self.phase {
                Phase::Warmup => {
                    self.warmup_scene.get_or_insert_with(|| {
                        frame.submit_with_notify(&Scene::default(), PaintNotification::EverySwap)
                    });
                }
                Phase::Resumed => {
                    frame.submit(&Scene::default());
                }
                Phase::Idle => {}
                Phase::FinalInFlight => {
                    if self.final_serial.is_none() {
                        let serial = frame.submit(&Scene::default());
                        self.final_serial = Some(serial);
                        // Request quit while this submitted scene is still in
                        // flight; swapBuffers() and its painted callback must
                        // still complete before the GUI event loop exits.
                        frame.quit();
                    }
                }
            }
        }

        fn update(&mut self, _window: &Window, _now: i64, _viewport: Viewport, rate: u32) {
            self.refresh_millihertz = rate;
        }

        fn input(&mut self, window: &Window, event: i32) {
            if event == WATCHDOG {
                self.timed_out = true;
                window.quit();
            } else if event == RESUME_EVENT {
                self.phase = Phase::Resumed;
                window.animate(true);
                window.wake();
            }
        }

        fn painted(&mut self, window: &Window, frame: PaintedFrame) {
            match self.phase {
                Phase::Warmup => {
                    self.warmup_paints += 1;
                    assert_eq!(Some(frame.scene), self.warmup_scene);
                    assert!(frame.frame > self.last_frame);
                    self.last_frame = frame.frame;
                    if self.warmup_paints >= 24 {
                        self.phase = Phase::Idle;
                        window.animate(false);
                        window.timer_once(Duration::from_millis(80), RESUME_EVENT);
                    }
                }
                Phase::Idle => {}
                Phase::Resumed => {
                    self.resumed_times.push(frame.time_micros);
                    if self.resumed_times.len() >= 6 {
                        self.phase = Phase::FinalInFlight;
                        window.animate(false);
                        window.wake();
                    }
                }
                Phase::FinalInFlight => {
                    if Some(frame.scene) == self.final_serial {
                        self.final_painted = true;
                    }
                }
            }
        }
    }

    let mut probe = Probe {
        phase: Phase::Warmup,
        warmup_paints: 0,
        warmup_scene: None,
        last_frame: 0,
        timed_out: false,
        resumed_times: Vec::new(),
        refresh_millihertz: 60_000,
        final_serial: None,
        final_painted: false,
    };
    window.animate(true);
    window.wake();
    window.timer_once(Duration::from_secs(15), WATCHDOG);
    window.run(&mut probe).unwrap();
    assert!(
        !probe.timed_out,
        "paint watchdog expired after {} swaps of the warmup scene",
        probe.warmup_paints
    );

    assert!(probe.resumed_times.len() >= 6);
    let refresh_micros = (1_000_000_000i64 / i64::from(probe.refresh_millihertz.max(1000))).max(1);
    let resumed_span = probe.resumed_times[5] - probe.resumed_times[0];
    assert!(
        resumed_span >= refresh_micros * 3,
        "resumed animation after idle burst 6 frames in {resumed_span} us (refresh {refresh_micros} us): {:?}",
        probe.resumed_times
    );
    assert!(
        probe.final_painted,
        "window.quit() exited before delivering painted callback for in-flight scene {:?}",
        probe.final_serial
    );
}

fn main() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    register_packaged_fallback_fonts(&repository.join("src/renderer")).unwrap();
    let families = pangocairo::FontMap::new()
        .list_families()
        .into_iter()
        .map(|family| family.name().to_string())
        .collect::<HashSet<_>>();
    let typography = select_capture_typography(&families, NowPlayingTitleFace::Fallback).unwrap();
    let window = Window::new(Viewport::new(1280, 720), false).unwrap();
    dark_only_artwork_palette(&window, typography, repository);
    let mut preparation =
        PresentationPreparation::new(window.uploader(), typography, 1.0, false).unwrap();
    decoded_artwork(repository);
    cover_choreography_survives_texture_caps(&window, typography, repository);
    repeated_replacements_evict_old_prepared_artwork(&mut preparation, repository);
    arriving_artwork_is_prepared_once_and_keyed_by_revision(&mut preparation, repository);
    artwork_palettes(&mut preparation, repository);
    gradient_reuse_survives_content_changes(&mut preparation, repository);
    metadata_wrapping(&mut preparation, repository);
    transitions(&mut preparation, repository);
    pigment_currents_settle_on_pause(&mut preparation, repository);
    pigment_currents_keep_phase_during_content_changes(&mut preparation, repository);
    pigment_currents_fallbacks(&mut preparation, repository);
    layout_flip_fades_the_whole_foreground(&mut preparation, repository);
    remaining_time_aligns_with_progress_rail_end(&mut preparation, repository);
    continuous_progress(&mut preparation, repository);
    disabling_animation_settles_active_graphics(&mut preparation, repository);
    lyrics(&mut preparation, repository);
    word_motion_meets_native_endpoints(&mut preparation, repository);
    composition_keeps_shared_metadata_visible(&mut preparation, repository);
    composition_preserves_clipped_title_at_motion_boundary(&mut preparation, repository);
    oversized_metadata_preserves_native_geometry(&mut preparation, repository);
    partially_retained_words_follow_native_ellipsis(&mut preparation, repository);
    wrapping_words_do_not_collide_during_composition(&mut preparation, repository);
    cue_preparation_reuses_metadata_words(&mut preparation, repository);
    composition_reel_translation_and_clipping(&mut preparation, repository);
    compatible_content(&mut preparation, repository);
    retained_track_fields(&mut preparation, repository);
    interrupted_fields(&mut preparation, repository);
    departing_fields_follow_palette(&mut preparation, repository);
    interrupted_status_screen_boundaries(&mut preparation, repository);
    delayed_reveal_uses_one_clock(&mut preparation, repository);
    partial_removal_preserves_field_spacing(&mut preparation, repository);
    identity_reflow_waits_for_invisible_replacement(&mut preparation, repository);
    identity_row_fades_before_lowering_the_footer(&mut preparation, repository);
    identity_name_changes_keep_the_lyric_reel_visible(&mut preparation, repository);
    a_rename_continues_an_active_lyric_reveal(&mut preparation, repository);
    confirmed_absence_exits_from_inherited_artwork_geometry(&mut preparation, repository);
    short_opening_holds_inherited_lyrics_layout_until_preparation(&mut preparation, repository);
    long_opening_exits_inherited_lyrics_layout_and_reenters_at_entry_lead(
        &mut preparation,
        repository,
    );
    ordinary_now_playing_waits_for_entry_lead_for_short_openings(&mut preparation, repository);
    replacement_during_discovery_keeps_compact_geometry_until_its_own_deadline(
        &mut preparation,
        repository,
    );
    reduced_animation_same_side_discovery_uses_exact_reveal_deadline(&mut preparation, repository);
    grouping_keeps_the_lyric_reel_during_discovery_grace(&mut preparation, repository);
    a_playing_reel_lift_finishes_during_lyric_discovery(&mut preparation, repository);
    a_different_timeline_replaces_the_reel_during_discovery(&mut preparation, repository);
    a_new_timeline_fades_out_the_reel_after_an_interrupted_rename(&mut preparation, repository);
    interrupted_entry_from_idle_fades_the_identity_from_full_opacity(&mut preparation, repository);
    recovery_before_a_status_screen_paint_shows_the_new_identity_immediately(
        &mut preparation,
        repository,
    );
    a_slow_rename_gets_a_full_hold_after_its_text_is_visible(&mut preparation, repository);
    lowered_timing_slot_respects_the_footer_anchor(&mut preparation, repository);
    lyric_reel_expands_below_its_fixed_primary_position(&mut preparation, repository);
    hidden_identity_stays_hidden_during_reduced_animation_departure(&mut preparation, repository);
    routine_now_playing_updates_do_not_reveal_the_identity_row(&mut preparation, repository);
    palette_surfaces(&mut preparation, repository);
    shifted_foreground_stays_visible(&mut preparation, repository);
    fitted_text(&text_preparation::TextPreparation::new(
        typography,
        window.uploader(),
        1.0,
    ));
    // Platform-independent status symbols remain available before an in-place
    // replacement starts, including the less common Status Screen statuses.
    let prepared = preparation
        .prepare(
            &fixture("disconnected"),
            Viewport::new(1280, 720),
            repository,
            true,
        )
        .unwrap();
    let PreparedContent::StatusScreen(content) = prepared.content else {
        panic!("Status Screen");
    };
    assert!(
        content
            .statuses
            .iter()
            .any(|(symbol, _)| *symbol == StatusIndicatorSymbol::Starting)
    );
    render_loop_paces_after_idle_and_drains_painted_on_quit(&window);
}
