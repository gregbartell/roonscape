use std::time::Duration;

use roonscape_renderer::{
    Availability, IdentityNames, IdentityRowVisibility, NowPlayingIdentityRow, PresentationBehavior,
};

const NAMES: IdentityNames<&str> = IdentityNames {
    tracked_output: "Speaker System",
    tracked_zone: "Living Room",
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn assert_held(visibility: IdentityRowVisibility, deadline_ms: u64) {
    assert!(
        matches!(visibility, IdentityRowVisibility::Held { until } if until == ms(deadline_ms))
    );
    assert_eq!(visibility.opacity(), 1.0);
}

#[test]
fn first_displayed_names_start_the_hold_after_time_without_now_playing() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(row.visibility_at(ms(30_000), true, Some(NAMES)), 40_000);
    assert_held(row.visibility_at(ms(39_999), true, Some(NAMES)), 40_000);
    assert!(matches!(
        row.visibility_at(ms(40_500), true, Some(NAMES)),
        IdentityRowVisibility::Fading { opacity: 0.5 }
    ));
    assert!(matches!(
        row.visibility_at(ms(41_000), true, Some(NAMES)),
        IdentityRowVisibility::Hidden
    ));
    assert!(matches!(
        row.visibility_at(ms(50_000), true, Some(NAMES)),
        IdentityRowVisibility::Hidden
    ));
}

#[test]
fn availability_recovery_renews_the_hold_even_with_unchanged_names() {
    for availability in [
        Availability::Disconnected,
        Availability::OutputUnavailable,
        Availability::PairingRequired,
    ] {
        let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
        assert_held(row.visibility_at(ms(0), true, Some(NAMES)), 10_000);
        row.observe_availability(availability);
        assert!(matches!(
            row.visibility_at(ms(19_000), true, None),
            IdentityRowVisibility::Hidden
        ));
        row.observe_availability(Availability::Available);
        assert_held(row.visibility_at(ms(20_000), true, Some(NAMES)), 30_000);
    }
}

#[test]
fn changing_either_displayed_name_restarts_the_hold_in_each_phase() {
    let mut row = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(row.visibility_at(ms(0), true, Some(NAMES)), 10_000);
    let grouped = IdentityNames {
        tracked_zone: "Living Room + Kitchen",
        ..NAMES
    };
    assert_held(row.visibility_at(ms(5_000), true, Some(grouped)), 15_000);
    assert!(matches!(
        row.visibility_at(ms(15_500), true, Some(grouped)),
        IdentityRowVisibility::Fading { opacity: 0.5 }
    ));
    let renamed = IdentityNames {
        tracked_output: "Living Room Speakers",
        ..grouped
    };
    assert_held(row.visibility_at(ms(15_500), true, Some(renamed)), 25_500);
    assert!(matches!(
        row.visibility_at(ms(27_000), true, Some(renamed)),
        IdentityRowVisibility::Hidden
    ));
    assert_held(row.visibility_at(ms(28_000), true, Some(NAMES)), 38_000);
}

#[test]
fn reduced_animation_hides_at_the_deadline_and_static_fixture_stays_visible() {
    let mut reduced = NowPlayingIdentityRow::new(PresentationBehavior::Dynamic);
    assert_held(reduced.visibility_at(ms(0), false, Some(NAMES)), 10_000);
    assert!(matches!(
        reduced.visibility_at(ms(10_000), false, Some(NAMES)),
        IdentityRowVisibility::Hidden
    ));
    assert!(matches!(
        reduced.visibility_at(ms(10_500), true, Some(NAMES)),
        IdentityRowVisibility::Hidden
    ));

    let mut fixture = NowPlayingIdentityRow::new(PresentationBehavior::StaticFixture);
    for now in [ms(0), ms(10_000), ms(11_000), ms(60_000)] {
        assert!(matches!(
            fixture.visibility_at(now, false, Some(NAMES)),
            IdentityRowVisibility::Visible
        ));
    }
}
