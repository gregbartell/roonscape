use std::time::Duration;

use roonscape_renderer::{
    IdentityNames, IdentityRowVisibility, NowPlayingIdentityRow, PresentationBehavior,
};

const NAMES: IdentityNames<&str> = IdentityNames {
    tracked_output: "Speaker System",
    tracked_zone: "Living Room",
};

const GROUPED: IdentityNames<&str> = IdentityNames {
    tracked_zone: "Living Room + Kitchen",
    ..NAMES
};

const RENAMED: IdentityNames<&str> = IdentityNames {
    tracked_output: "Living Room Speakers",
    ..GROUPED
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn assert_held(visibility: IdentityRowVisibility, deadline_ms: u64) {
    assert!(
        matches!(visibility, IdentityRowVisibility::Held { until } if until == ms(deadline_ms))
    );
    assert_sample(visibility, 1.0, 0.0, false);
}

fn assert_sample(visibility: IdentityRowVisibility, opacity: f32, lowered: f32, animated: bool) {
    assert!((visibility.opacity() - opacity).abs() < 0.001);
    assert!((visibility.lowered_fraction() - lowered).abs() < 0.001);
    assert_eq!(visibility.is_animating(), animated);
}

#[test]
fn first_now_playing_holds_then_fades_before_lowering_the_footer() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(row.update_visibility(ms(30_000), true, Some(NAMES)), 40_000);
    assert_held(row.update_visibility(ms(39_999), true, Some(NAMES)), 40_000);
    for (time, alpha, lowered, active) in [
        (40_250, 0.5, 0.0, true),
        (40_500, 0.0, 0.0, true),
        (40_600, 0.0, 0.032, true),
        (40_750, 0.0, 0.5, true),
        (40_900, 0.0, 0.968, true),
        (41_000, 0.0, 1.0, false),
        (50_000, 0.0, 1.0, false),
    ] {
        assert_sample(
            row.update_visibility(ms(time), true, Some(NAMES)),
            alpha,
            lowered,
            active,
        );
    }
}

#[test]
fn now_playing_after_status_screen_enters_raised_with_unchanged_names() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(row.update_visibility(ms(0), true, Some(NAMES)), 10_000);
    row.observe_status_screen();
    assert_sample(
        row.update_visibility(ms(19_000), true, None),
        0.0,
        1.0,
        false,
    );
    assert_held(row.update_visibility(ms(20_000), true, Some(NAMES)), 30_000);
}

#[test]
fn live_names_restart_the_hold_or_raise_then_fade_in() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(row.update_visibility(ms(0), true, Some(NAMES)), 10_000);
    assert_held(
        row.update_visibility(ms(5_000), true, Some(GROUPED)),
        15_000,
    );
    for (time, alpha, lowered) in [
        (20_000, 0.0, 1.0),
        (20_250, 0.0, 0.5),
        (20_500, 0.0, 0.0),
        (20_750, 0.5, 0.0),
    ] {
        assert_sample(
            row.update_visibility(ms(time), true, Some(RENAMED)),
            alpha,
            lowered,
            true,
        );
    }
    assert_held(
        row.update_visibility(ms(21_000), true, Some(RENAMED)),
        31_000,
    );
}

#[test]
fn live_names_reverse_an_interrupted_fade_from_current_opacity() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    row.update_visibility(ms(0), true, Some(NAMES));
    assert_sample(
        row.update_visibility(ms(10_250), true, Some(NAMES)),
        0.5,
        0.0,
        true,
    );
    assert_sample(
        row.update_visibility(ms(10_250), true, Some(GROUPED)),
        0.5,
        0.0,
        true,
    );
    assert_sample(
        row.update_visibility(ms(10_350), true, Some(GROUPED)),
        0.7,
        0.0,
        true,
    );
    assert_held(
        row.update_visibility(ms(10_500), true, Some(GROUPED)),
        20_500,
    );
}

#[test]
fn live_names_reverse_an_interrupted_slide_from_current_position() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    row.update_visibility(ms(0), true, Some(NAMES));
    assert_sample(
        row.update_visibility(ms(10_750), true, Some(NAMES)),
        0.0,
        0.5,
        true,
    );
    assert_sample(
        row.update_visibility(ms(10_750), true, Some(GROUPED)),
        0.0,
        0.5,
        true,
    );
    assert_sample(
        row.update_visibility(ms(10_900), true, Some(RENAMED)),
        0.0,
        0.032,
        true,
    );
    assert_sample(
        row.update_visibility(ms(11_000), true, Some(RENAMED)),
        0.0,
        0.0,
        true,
    );
    assert_held(
        row.update_visibility(ms(11_500), true, Some(RENAMED)),
        21_500,
    );
}

#[test]
fn reduced_animation_snaps_the_footer_and_static_fixture_stays_raised() {
    let mut reduced = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(reduced.update_visibility(ms(0), false, Some(NAMES)), 10_000);
    assert_sample(
        reduced.update_visibility(ms(10_000), false, Some(NAMES)),
        0.0,
        1.0,
        false,
    );
    assert_sample(
        reduced.update_visibility(ms(10_500), true, Some(NAMES)),
        0.0,
        1.0,
        false,
    );
    assert_held(
        reduced.update_visibility(ms(11_000), false, Some(GROUPED)),
        21_000,
    );

    let mut fixture = NowPlayingIdentityRow::new(PresentationBehavior::StaticFixture);
    for now in [ms(0), ms(10_000), ms(11_000), ms(60_000)] {
        assert_sample(
            fixture.update_visibility(now, false, Some(NAMES)),
            1.0,
            0.0,
            false,
        );
    }
}
