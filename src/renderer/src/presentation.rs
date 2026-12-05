use std::error::Error;
use std::f64::consts::PI;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, SystemTime};

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::contract::{
    Availability, NowPlaying, Playback, PresentationSnapshot, SynchronizedLyrics, TimingPosition,
    TrackedOutput, TrackedZone,
};
use crate::display_configuration::OledProtectionConfiguration;

const PIXEL_SHIFT_HORIZONTAL_BOUND: i32 = 18;
const PIXEL_SHIFT_VERTICAL_BOUND: i32 = 12;
const PROVISIONAL_TIMING_GRACE: Duration = Duration::from_secs(5);

fn pixel_shift_offset(tick: u128) -> LayoutOffset {
    // Walk from the center to both right corners and back, then mirror the
    // same 20 steps on the left. Diagonals move (3, 2) px, verticals 3 px.
    let tick = (tick % 40) as i32;
    let step = tick % 20;
    let (x, y) = match step {
        0..6 => (3 * step, 2 * step),
        6..14 => (
            PIXEL_SHIFT_HORIZONTAL_BOUND,
            PIXEL_SHIFT_VERTICAL_BOUND - 3 * (step - 6),
        ),
        _ => (3 * (20 - step), -2 * (20 - step)),
    };
    let direction = if tick < 20 { 1 } else { -1 };
    LayoutOffset {
        x: direction * x,
        y: direction * y,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Presentation {
    NowPlaying(NowPlayingPresentation),
    FullField(FullFieldPresentation),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentationStatus {
    pub label: &'static str,
    pub symbol: PresentationStatusSymbol,
    pub motion: PresentationStatusMotion,
    pub emphasis: PresentationStatusEmphasis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationStatusSymbol {
    Playing,
    Paused,
    Starting,
    Idle,
    PairingRequired,
    Disconnected,
    OutputUnavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationStatusMotion {
    Static,
    ContinuousRotation { period: Duration },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationStatusEmphasis {
    FullAccent,
    MutedAccent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlayingPresentation {
    pub orientation: NowPlayingOrientation,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub tracked_output: String,
    pub tracked_zone: String,
    pub status: PresentationStatus,
    pub progress: Option<PresentationProgress>,
    pub playback_position_seconds: Option<f64>,
    /// Existing timing grace, shared by provisional timing and visual rail retention.
    pub timing_grace_active: bool,
    pub activity: Option<Box<PresentationActivity>>,
    pub artwork_revision: Option<u64>,
    pub artwork_path: Option<String>,
    pub lyrics: Option<Box<LyricPresentation>>,
    /// A timeline is available even when playback is outside its composition interval.
    pub lyrics_known: bool,
}

impl NowPlayingPresentation {
    pub fn has_compatible_metadata(&self, other: &Self) -> bool {
        compatible_metadata(
            [&self.title, &self.artist, &self.album],
            [&other.title, &other.artist, &other.album],
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NowPlayingOrientation {
    #[default]
    ArtworkLeft,
    ArtworkRight,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricPresentation {
    pub timeline_signature: u64,
    pub timeline: Vec<String>,
    pub current_index: usize,
    pub preparing: bool,
    /// Playback-relative phase of the handoff into the next timed cue.
    pub handoff: Option<LyricHandoff>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricHandoff {
    pub target_index: usize,
    pub elapsed: Duration,
    pub duration: Duration,
}

impl LyricPresentation {
    pub fn current(&self) -> &str {
        if self.preparing {
            ""
        } else {
            &self.timeline[self.current_index]
        }
    }

    pub fn previous_index(&self) -> Option<usize> {
        if self.preparing {
            return None;
        }
        self.timeline[..self.current_index]
            .iter()
            .rposition(|text| !text.trim().is_empty())
    }

    pub fn previous(&self) -> Option<&str> {
        self.previous_index()
            .map(|index| self.timeline[index].as_str())
    }

    pub fn next_index(&self) -> Option<usize> {
        let start = self.current_index + usize::from(!self.preparing);
        self.timeline
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, text)| !text.trim().is_empty())
            .map(|(index, _)| index)
    }

    pub fn next(&self) -> Option<&str> {
        self.next_index().map(|index| self.timeline[index].as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresentationIdentity {
    OutputAndZone {
        tracked_output: String,
        tracked_zone: String,
    },
    OutputOnly {
        tracked_output: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullFieldPresentation {
    pub status: PresentationStatus,
    pub heading: &'static str,
    pub explanation: Option<&'static str>,
    pub identity: Option<PresentationIdentity>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PresentationProgress {
    pub fraction: f64,
    pub elapsed: String,
    pub remaining: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentationActivity {
    pub waveform: PresentationActivityWaveform,
    pub heading: &'static str,
    pub detail: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentationActivityWaveform {
    pub reference_heights_percent: [u8; 7],
    pub minimum_scale_percent: u8,
    pub phase_offsets: [Duration; 7],
    pub motion: PresentationActivityMotion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationActivityMotion {
    AlternatingEaseInOut { period: Duration },
}

impl PresentationActivityWaveform {
    pub fn bar_scales_at(self, elapsed: Duration, animations_enabled: bool) -> [f64; 7] {
        let PresentationActivityMotion::AlternatingEaseInOut { period } = self.motion;
        if !animations_enabled || period.is_zero() {
            return [1.0; 7];
        }

        let period_seconds = period.as_secs_f64();
        let minimum_scale = f64::from(self.minimum_scale_percent) / 100.0;
        self.phase_offsets.map(|offset| {
            let phase = elapsed
                .saturating_add(offset)
                .as_secs_f64()
                .rem_euclid(period_seconds)
                / period_seconds;
            let alternating_progress = 1.0 - (phase * 2.0 - 1.0).abs();
            let eased = (1.0 - (alternating_progress * PI).cos()) / 2.0;
            1.0 - eased * (1.0 - minimum_scale)
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct PresentationFrame {
    pub presentation: Presentation,
    pub inactivity_opacity: f64,
    pub foreground_offset: LayoutOffset,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutOffset {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PresentationError(&'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationUpdate {
    InPlace,
    TransitionRequired,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresentationBehavior {
    #[default]
    Dynamic,
    StaticFixture,
}

impl PresentationBehavior {
    pub fn animations_enabled(self, system_animations_enabled: bool) -> bool {
        self == Self::Dynamic && system_animations_enabled
    }
}

impl PresentationStatusMotion {
    pub fn rotation_at(self, elapsed: Duration, animations_enabled: bool) -> f64 {
        let Self::ContinuousRotation { period } = self else {
            return 0.0;
        };
        if !animations_enabled || period.is_zero() {
            return 0.0;
        }
        elapsed.as_secs_f64().rem_euclid(period.as_secs_f64()) / period.as_secs_f64() * (2.0 * PI)
    }
}

#[derive(Clone)]
pub struct PresentationState {
    snapshot: PresentationSnapshot,
    timing: TimingContinuity,
    now_playing_generation: u64,
    orientation: NowPlayingOrientation,
    target_orientation: NowPlayingOrientation,
    orientation_dwell: Duration,
    now_playing_anchored_at: Option<Duration>,
    displayed_now_playing: Option<DisplayedNowPlaying>,
    oled_protection: OledProtectionConfiguration,
    pixel_shift_anchored_at: Duration,
    inactivity_condition: Option<InactivityCondition>,
    inactivity_anchored_at: Duration,
    behavior: PresentationBehavior,
}

#[derive(Clone)]
struct TimingContinuity {
    retained_position: Option<PositionAnchor>,
    retained_duration_seconds: Option<f64>,
    grace: TimingGrace,
    known_now_playing: Option<KnownNowPlaying>,
    awaiting_first_track: bool,
}

#[derive(Clone, Copy, Debug)]
struct PositionAnchor {
    seconds: f64,
    anchored_at: Duration,
    basis: PositionBasis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PositionBasis {
    Authoritative,
    Zero,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimingGrace {
    Ready,
    Active { started_at: Duration },
    Expired,
}

#[derive(Clone, Debug)]
struct KnownNowPlaying {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
}

#[derive(Clone, Debug)]
struct DisplayedNowPlaying {
    zone_id: Option<String>,
    track: Option<KnownNowPlaying>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NowPlayingContinuity {
    Continues,
    Replacement,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default)]
struct ResolvedTiming {
    position_seconds: Option<f64>,
    duration_seconds: Option<f64>,
}

impl TimingContinuity {
    fn new(
        snapshot: &PresentationSnapshot,
        anchored_at: PresentationTime,
        behavior: PresentationBehavior,
    ) -> Result<Self, PresentationError> {
        let retained_position = authoritative_position_anchor(snapshot, anchored_at, behavior)?;
        let retained_duration_seconds = authoritative_duration(snapshot);
        let grace = if has_complete_authoritative_timing(snapshot) {
            TimingGrace::Ready
        } else if can_observe_timing(snapshot) && behavior == PresentationBehavior::Dynamic {
            TimingGrace::Active {
                started_at: anchored_at.monotonic,
            }
        } else {
            TimingGrace::Expired
        };
        Ok(Self {
            retained_position,
            retained_duration_seconds,
            grace,
            known_now_playing: snapshot.now_playing.as_ref().map(KnownNowPlaying::from),
            awaiting_first_track: snapshot.availability == Availability::Available
                && snapshot.playback == Some(Playback::Stopped),
        })
    }

    fn discarded() -> Self {
        Self {
            retained_position: None,
            retained_duration_seconds: None,
            grace: TimingGrace::Expired,
            known_now_playing: None,
            awaiting_first_track: false,
        }
    }

    fn update(
        &mut self,
        previous: &PresentationSnapshot,
        next: &PresentationSnapshot,
        anchored_at: PresentationTime,
        behavior: PresentationBehavior,
    ) -> Result<NowPlayingContinuity, PresentationError> {
        let next_authoritative_position =
            authoritative_position_anchor(next, anchored_at, behavior)?;
        let zone_continues = previous.availability == Availability::Available
            && next.availability == Availability::Available
            && previous.tracked_zone.as_ref().map(|zone| zone.id.as_str())
                == next.tracked_zone.as_ref().map(|zone| zone.id.as_str());
        let next_known = next.now_playing.as_ref().map(KnownNowPlaying::from);
        let track_compatibility = self
            .known_now_playing
            .as_ref()
            .zip(next_known.as_ref())
            .map(|(known, next)| known.is_compatible_with(next));
        let now_playing_continues = zone_continues && track_compatibility == Some(true);
        let now_playing_changed = zone_continues
            && next_known.is_some()
            && (self.awaiting_first_track
                || (self.known_now_playing.is_some() && !now_playing_continues));
        let keeps_timing =
            can_observe_timing(next) && (now_playing_continues || now_playing_changed);

        // Starting can arrive before Now Playing; retain the observed Idle boundary.
        self.awaiting_first_track = next.availability == Availability::Available
            && (next.playback == Some(Playback::Stopped)
                || (zone_continues && self.awaiting_first_track && next_known.is_none()));

        if self.grace.has_expired_at(anchored_at.monotonic) {
            self.grace = TimingGrace::Expired;
        }

        let retained_position_now = self.retained_position.map(|position| PositionAnchor {
            seconds: projected_position(
                position,
                previous.playback,
                self.retained_duration_seconds,
                anchored_at.monotonic,
                behavior,
            ),
            anchored_at: anchored_at.monotonic,
            basis: position.basis,
        });

        if !keeps_timing {
            self.retained_position = next_authoritative_position;
            self.retained_duration_seconds = authoritative_duration(next);
            self.grace = if has_complete_authoritative_timing(next) {
                TimingGrace::Ready
            } else if can_observe_timing(next) && behavior == PresentationBehavior::Dynamic {
                TimingGrace::Active {
                    started_at: anchored_at.monotonic,
                }
            } else {
                TimingGrace::Expired
            };
        } else {
            if now_playing_changed {
                self.retained_position = None;
                self.retained_duration_seconds = None;
            } else {
                self.retained_position = retained_position_now;
            }

            if let Some(duration_seconds) = authoritative_duration(next) {
                self.retained_duration_seconds = Some(duration_seconds);
            }
            if let Some(position) = next_authoritative_position {
                self.retained_position = Some(position);
            } else if now_playing_changed {
                self.retained_position = Some(PositionAnchor {
                    seconds: 0.0,
                    anchored_at: anchored_at.monotonic,
                    basis: PositionBasis::Zero,
                });
            }

            if let (Some(position), Some(duration_seconds)) =
                (&mut self.retained_position, self.retained_duration_seconds)
            {
                position.seconds = position.seconds.min(duration_seconds);
            }

            if has_complete_authoritative_timing(next) {
                self.grace = TimingGrace::Ready;
            } else if behavior == PresentationBehavior::StaticFixture {
                self.grace = TimingGrace::Expired;
            } else if now_playing_changed || self.grace == TimingGrace::Ready {
                self.grace = TimingGrace::Active {
                    started_at: anchored_at.monotonic,
                };
            }
        }

        self.known_now_playing = match (now_playing_continues, next_known) {
            (true, Some(next)) => self
                .known_now_playing
                .take()
                .map(|known| known.enriched_with(next)),
            (_, next) => next,
        };
        Ok(if now_playing_continues {
            NowPlayingContinuity::Continues
        } else if !zone_continues || track_compatibility == Some(false) {
            NowPlayingContinuity::Replacement
        } else {
            NowPlayingContinuity::Unknown
        })
    }

    fn resolved_at(
        &self,
        snapshot: &PresentationSnapshot,
        now: Duration,
        behavior: PresentationBehavior,
    ) -> ResolvedTiming {
        let position_is_authoritative = authoritative_position(snapshot).is_some();
        let duration_is_authoritative = authoritative_duration(snapshot).is_some();
        let provisional_allowed = self.grace.is_active_at(now);
        let provisional_position_allowed = provisional_allowed
            && self.retained_position.is_some_and(|position| {
                position.basis == PositionBasis::Authoritative
                    || self.retained_duration_seconds.is_some()
            });
        let position_seconds = (position_is_authoritative || provisional_position_allowed)
            .then(|| {
                self.retained_position.map(|position| {
                    projected_position(
                        position,
                        snapshot.playback,
                        self.retained_duration_seconds,
                        now,
                        behavior,
                    )
                })
            })
            .flatten();
        let duration_seconds = (duration_is_authoritative || provisional_allowed)
            .then_some(self.retained_duration_seconds)
            .flatten();

        ResolvedTiming {
            position_seconds,
            duration_seconds,
        }
        .clamped()
    }

    fn influences_presentation_at(
        &self,
        snapshot: &PresentationSnapshot,
        now: Duration,
        behavior: PresentationBehavior,
    ) -> bool {
        if !self.grace.is_active_at(now) {
            return false;
        }
        let timing = self.resolved_at(snapshot, now, behavior);
        let progress_depends_on_provisional = timing.position_seconds.is_some()
            && timing.duration_seconds.is_some()
            && (authoritative_position(snapshot).is_none()
                || authoritative_duration(snapshot).is_none());
        let lyrics_depend_on_provisional = snapshot.lyrics.is_some()
            && timing.position_seconds.is_some()
            && authoritative_position(snapshot).is_none();
        progress_depends_on_provisional || lyrics_depend_on_provisional
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InactivityCondition {
    Paused,
    Stopped,
    Unavailable(Availability),
}

#[derive(Clone, Copy, Debug)]
pub struct PresentationTime {
    monotonic: Duration,
    utc: SystemTime,
}

impl fmt::Display for PresentationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl Error for PresentationError {}

impl PresentationTime {
    pub fn new(monotonic: Duration, utc: SystemTime) -> Self {
        Self { monotonic, utc }
    }
}

impl PresentationState {
    pub fn disconnected() -> Self {
        Self::disconnected_with_oled_protection(
            Duration::ZERO,
            OledProtectionConfiguration::default(),
        )
    }

    pub fn disconnected_with_oled_protection(
        anchored_at: Duration,
        oled_protection: OledProtectionConfiguration,
    ) -> Self {
        Self::disconnected_with_behavior(
            anchored_at,
            oled_protection,
            PresentationBehavior::Dynamic,
        )
    }

    pub fn disconnected_with_behavior(
        anchored_at: Duration,
        oled_protection: OledProtectionConfiguration,
        behavior: PresentationBehavior,
    ) -> Self {
        Self {
            snapshot: disconnected_snapshot(0),
            timing: TimingContinuity::discarded(),
            now_playing_generation: 0,
            orientation: NowPlayingOrientation::default(),
            target_orientation: NowPlayingOrientation::default(),
            orientation_dwell: Duration::ZERO,
            now_playing_anchored_at: None,
            displayed_now_playing: None,
            oled_protection,
            pixel_shift_anchored_at: anchored_at,
            inactivity_condition: Some(InactivityCondition::Unavailable(
                Availability::Disconnected,
            )),
            inactivity_anchored_at: anchored_at,
            behavior,
        }
    }

    pub fn new(
        snapshot: PresentationSnapshot,
        anchored_at: PresentationTime,
    ) -> Result<Self, PresentationError> {
        Self::new_with_oled_protection(
            snapshot,
            anchored_at,
            OledProtectionConfiguration::default(),
        )
    }

    pub fn new_with_oled_protection(
        snapshot: PresentationSnapshot,
        anchored_at: PresentationTime,
        oled_protection: OledProtectionConfiguration,
    ) -> Result<Self, PresentationError> {
        Self::new_with_behavior(
            snapshot,
            anchored_at,
            oled_protection,
            PresentationBehavior::Dynamic,
        )
    }

    pub fn new_with_behavior(
        snapshot: PresentationSnapshot,
        anchored_at: PresentationTime,
        oled_protection: OledProtectionConfiguration,
        behavior: PresentationBehavior,
    ) -> Result<Self, PresentationError> {
        presentation_from_snapshot(&snapshot)?;
        let timing = TimingContinuity::new(&snapshot, anchored_at, behavior)?;
        let inactivity_condition = inactivity_condition(&snapshot);
        Ok(Self {
            snapshot,
            timing,
            now_playing_generation: 0,
            orientation: NowPlayingOrientation::default(),
            target_orientation: NowPlayingOrientation::default(),
            orientation_dwell: Duration::ZERO,
            now_playing_anchored_at: None,
            displayed_now_playing: None,
            oled_protection,
            pixel_shift_anchored_at: anchored_at.monotonic,
            inactivity_condition,
            inactivity_anchored_at: anchored_at.monotonic,
            behavior,
        })
    }

    pub fn update(
        &mut self,
        snapshot: PresentationSnapshot,
        anchored_at: PresentationTime,
    ) -> Result<PresentationUpdate, PresentationError> {
        self.update_snapshot(snapshot, anchored_at, false)
    }

    pub fn update_for_fixture_selection(
        &mut self,
        snapshot: PresentationSnapshot,
        anchored_at: PresentationTime,
    ) -> Result<PresentationUpdate, PresentationError> {
        self.update_snapshot(snapshot, anchored_at, true)
    }

    fn update_snapshot(
        &mut self,
        snapshot: PresentationSnapshot,
        anchored_at: PresentationTime,
        restart_inactivity: bool,
    ) -> Result<PresentationUpdate, PresentationError> {
        let previous_presentation = self.presentation_at(anchored_at.monotonic)?;
        let reconciles_provisional_timing =
            self.timing.influences_presentation_at(
                &self.snapshot,
                anchored_at.monotonic,
                self.behavior,
            ) && replaces_provisional_dimension(&self.snapshot, &snapshot)
                && same_composition_except_timing(&self.snapshot, &snapshot);
        let next_presentation = presentation_from_snapshot(&snapshot)?;
        let next_inactivity_condition = inactivity_condition(&snapshot);
        let continuity =
            self.timing
                .update(&self.snapshot, &snapshot, anchored_at, self.behavior)?;
        if continuity != NowPlayingContinuity::Continues {
            self.now_playing_generation += 1;
        }
        if self.inactivity_condition != next_inactivity_condition
            || (restart_inactivity && next_inactivity_condition.is_some())
        {
            self.inactivity_condition = next_inactivity_condition;
            self.inactivity_anchored_at = anchored_at.monotonic;
        }
        self.snapshot = snapshot;
        if matches!(next_presentation, Presentation::NowPlaying(_)) {
            let next_zone_id = self
                .snapshot
                .tracked_zone
                .as_ref()
                .map(|zone| zone.id.as_str());
            let next_track = self
                .snapshot
                .now_playing
                .as_ref()
                .map(KnownNowPlaying::from);
            let continues_displayed =
                self.displayed_now_playing
                    .as_ref()
                    .is_some_and(|displayed| {
                        displayed.zone_id.as_deref() == next_zone_id
                            && displayed
                                .track
                                .as_ref()
                                .zip(next_track.as_ref())
                                .is_some_and(|(prev, next)| prev.is_compatible_with(next))
                    });
            let replaces_displayed = match &self.displayed_now_playing {
                None => true,
                Some(_) if continues_displayed => false,
                Some(displayed) => {
                    displayed.zone_id.as_deref() != next_zone_id
                        || displayed
                            .track
                            .as_ref()
                            .zip(next_track.as_ref())
                            .is_some_and(|(prev, next)| !prev.is_compatible_with(next))
                        || continuity == NowPlayingContinuity::Replacement
                }
            };
            if replaces_displayed {
                self.choose_orientation(anchored_at.monotonic);
            } else {
                self.target_orientation = self.orientation;
            }
        }
        let next_presentation = self.presentation_at(anchored_at.monotonic)?;
        Ok(
            if continuity != NowPlayingContinuity::Continues
                && matches!(previous_presentation, Presentation::NowPlaying(_))
                && matches!(next_presentation, Presentation::NowPlaying(_))
            {
                PresentationUpdate::TransitionRequired
            } else if reconciles_provisional_timing {
                PresentationUpdate::InPlace
            } else {
                classify_presentation_update(&previous_presentation, &next_presentation)
            },
        )
    }

    pub fn disconnect(&mut self, anchored_at: Duration) -> PresentationUpdate {
        let snapshot = disconnected_snapshot(self.snapshot.revision);
        let previous_presentation = presentation_from_snapshot(&self.snapshot)
            .expect("PresentationState retains a validated snapshot");
        let next_presentation =
            presentation_from_snapshot(&snapshot).expect("the disconnected snapshot is valid");
        let update = classify_presentation_update(&previous_presentation, &next_presentation);
        let next_inactivity_condition = inactivity_condition(&snapshot);
        if self.inactivity_condition != next_inactivity_condition {
            self.inactivity_condition = next_inactivity_condition;
            self.inactivity_anchored_at = anchored_at;
        }
        self.snapshot = snapshot;
        self.timing = TimingContinuity::discarded();
        self.now_playing_generation += 1;
        update
    }

    fn choose_orientation(&mut self, now: Duration) {
        let elapsed = self
            .now_playing_anchored_at
            .map_or(Duration::ZERO, |start| now.saturating_sub(start));
        let dwell = self.orientation_dwell.saturating_add(elapsed);
        self.target_orientation = if self.behavior == PresentationBehavior::Dynamic
            && self
                .oled_protection
                .layout_flip_dwell()
                .is_some_and(|threshold| dwell >= threshold)
        {
            match self.orientation {
                NowPlayingOrientation::ArtworkLeft => NowPlayingOrientation::ArtworkRight,
                NowPlayingOrientation::ArtworkRight => NowPlayingOrientation::ArtworkLeft,
            }
        } else {
            self.orientation
        };
    }

    /// Account for the resolved presentation when it becomes visible.
    pub fn observe_displayed(&mut self, presentation: &Presentation, now: Duration) {
        if self.behavior == PresentationBehavior::StaticFixture {
            return;
        }
        match presentation {
            Presentation::NowPlaying(value) if value.orientation != self.orientation => {
                self.orientation = value.orientation;
                self.orientation_dwell = Duration::ZERO;
                self.now_playing_anchored_at = Some(now);
                self.record_displayed_now_playing();
            }
            Presentation::NowPlaying(_) => {
                self.now_playing_anchored_at.get_or_insert(now);
                self.record_displayed_now_playing();
            }
            Presentation::FullField(_) => {
                self.displayed_now_playing = None;
                if let Some(start) = self.now_playing_anchored_at.take() {
                    self.orientation_dwell = self
                        .orientation_dwell
                        .saturating_add(now.saturating_sub(start));
                }
            }
        }
    }

    fn record_displayed_now_playing(&mut self) {
        let zone_id = self
            .snapshot
            .tracked_zone
            .as_ref()
            .map(|zone| zone.id.clone());
        let track = self
            .snapshot
            .now_playing
            .as_ref()
            .map(KnownNowPlaying::from);
        self.displayed_now_playing = Some(match self.displayed_now_playing.take() {
            Some(previous) if previous.zone_id == zone_id => {
                let track = match (previous.track, track) {
                    (Some(prev), Some(next)) if prev.is_compatible_with(&next) => {
                        Some(prev.enriched_with(next))
                    }
                    (_, next) => next,
                };
                DisplayedNowPlaying { zone_id, track }
            }
            _ => DisplayedNowPlaying { zone_id, track },
        });
    }

    pub fn presentation_at(&self, now: Duration) -> Result<Presentation, PresentationError> {
        let mut presentation = presentation_from_snapshot_with_timing(
            &self.snapshot,
            self.timing.resolved_at(&self.snapshot, now, self.behavior),
            self.timing.grace.is_active_at(now),
        )?;
        if let Presentation::NowPlaying(value) = &mut presentation {
            value.orientation = self.target_orientation;
        }
        Ok(presentation)
    }

    pub fn revision(&self) -> u64 {
        self.snapshot.revision
    }

    /// Apply same-song playback changes while retaining this timeline and its
    /// revision until the incoming lyric destination has been prepared.
    pub fn synchronize_playback(&mut self, incoming: &Self, now: Duration) {
        if self.now_playing_generation != incoming.now_playing_generation
            || self.snapshot.playback == incoming.snapshot.playback
        {
            return;
        }
        self.timing.retained_position =
            self.timing
                .retained_position
                .map(|position| PositionAnchor {
                    seconds: projected_position(
                        position,
                        self.snapshot.playback,
                        self.timing.retained_duration_seconds,
                        now,
                        self.behavior,
                    ),
                    anchored_at: now,
                    ..position
                });
        self.snapshot.playback = incoming.snapshot.playback;
    }

    /// Changes when the timing continuity rule observes a new track or a break
    /// in Tracked Zone availability, including boundaries between rendered frames.
    pub fn now_playing_generation(&self) -> u64 {
        self.now_playing_generation
    }

    pub fn frame_at(&self, now: Duration) -> Result<PresentationFrame, PresentationError> {
        Ok(PresentationFrame {
            presentation: self.presentation_at(now)?,
            inactivity_opacity: self.inactivity_opacity_at(now),
            foreground_offset: self.foreground_offset_at(now),
        })
    }

    fn inactivity_opacity_at(&self, now: Duration) -> f64 {
        if self.behavior == PresentationBehavior::Dynamic
            && self.inactivity_condition.is_some()
            && now.saturating_sub(self.inactivity_anchored_at)
                >= self.oled_protection.inactivity_grace_period()
        {
            self.oled_protection.inactivity_dimmed_opacity()
        } else {
            1.0
        }
    }

    fn foreground_offset_at(&self, now: Duration) -> LayoutOffset {
        if self.behavior == PresentationBehavior::StaticFixture {
            return LayoutOffset::default();
        }
        let elapsed = now.saturating_sub(self.pixel_shift_anchored_at);
        pixel_shift_offset(
            elapsed.as_nanos() / self.oled_protection.pixel_shift_cadence().as_nanos(),
        )
    }

    /// The first foreground pixel-shift deadline strictly after `now`.
    pub fn next_pixel_shift_at(&self, now: Duration) -> Option<Duration> {
        if self.behavior == PresentationBehavior::StaticFixture {
            return None;
        }
        let now = now.max(self.pixel_shift_anchored_at);
        let cadence = self.oled_protection.pixel_shift_cadence();
        let elapsed = now - self.pixel_shift_anchored_at;
        let nanos_per_second = Duration::from_secs(1).as_nanos();
        let remainder = elapsed.as_nanos() % cadence.as_nanos();
        let into_tick = Duration::new(
            (remainder / nanos_per_second) as u64,
            (remainder % nanos_per_second) as u32,
        );
        now.checked_add(cadence - into_tick)
    }
}

impl TimingGrace {
    fn is_active_at(self, now: Duration) -> bool {
        matches!(self, Self::Active { started_at } if now.saturating_sub(started_at) < PROVISIONAL_TIMING_GRACE)
    }

    fn has_expired_at(self, now: Duration) -> bool {
        matches!(self, Self::Active { started_at } if now.saturating_sub(started_at) >= PROVISIONAL_TIMING_GRACE)
    }
}

impl KnownNowPlaying {
    fn is_compatible_with(&self, other: &Self) -> bool {
        compatible_metadata(
            [&self.title, &self.artist, &self.album],
            [&other.title, &other.artist, &other.album],
        )
    }

    fn enriched_with(self, other: Self) -> Self {
        Self {
            title: other.title.or(self.title),
            artist: other.artist.or(self.artist),
            album: other.album.or(self.album),
        }
    }
}

fn compatible_metadata(left: [&Option<String>; 3], right: [&Option<String>; 3]) -> bool {
    left.into_iter()
        .zip(right)
        .all(|(left, right)| left.is_none() || right.is_none() || left == right)
}

impl From<&NowPlaying> for KnownNowPlaying {
    fn from(now_playing: &NowPlaying) -> Self {
        Self {
            title: usable_metadata_line(now_playing.title.as_deref()),
            artist: usable_metadata_line(now_playing.artist.as_deref()),
            album: usable_metadata_line(now_playing.album.as_deref()),
        }
    }
}

impl ResolvedTiming {
    fn clamped(mut self) -> Self {
        if let (Some(position_seconds), Some(duration_seconds)) =
            (self.position_seconds, self.duration_seconds)
        {
            self.position_seconds = Some(position_seconds.min(duration_seconds));
        }
        self
    }
}

fn same_composition_except_timing(
    left: &PresentationSnapshot,
    right: &PresentationSnapshot,
) -> bool {
    left.availability == right.availability
        && left.tracked_output == right.tracked_output
        && left.tracked_zone == right.tracked_zone
        && left.now_playing == right.now_playing
        && left.artwork == right.artwork
        && left.lyrics == right.lyrics
}

pub fn classify_presentation_update(
    previous: &Presentation,
    next: &Presentation,
) -> PresentationUpdate {
    let mut comparable = previous.clone();
    match (&mut comparable, next) {
        (Presentation::NowPlaying(previous), Presentation::NowPlaying(next)) => {
            if previous.has_compatible_metadata(next) {
                previous.title.clone_from(&next.title);
                previous.artist.clone_from(&next.artist);
                previous.album.clone_from(&next.album);
            }
            previous.status = next.status;
            previous.playback_position_seconds = next.playback_position_seconds;
            previous.timing_grace_active = next.timing_grace_active;
            previous.progress.clone_from(&next.progress);
            previous.activity.clone_from(&next.activity);
            previous.lyrics.clone_from(&next.lyrics);
            previous.lyrics_known = next.lyrics_known;
            previous.artwork_path.clone_from(&next.artwork_path);
            previous.artwork_revision = next.artwork_revision;
        }
        (Presentation::FullField(previous), Presentation::FullField(next)) => {
            previous.status = next.status;
        }
        _ => return PresentationUpdate::TransitionRequired,
    }
    if comparable == *next {
        PresentationUpdate::InPlace
    } else {
        PresentationUpdate::TransitionRequired
    }
}

fn inactivity_condition(snapshot: &PresentationSnapshot) -> Option<InactivityCondition> {
    if snapshot.availability != Availability::Available {
        return Some(InactivityCondition::Unavailable(snapshot.availability));
    }

    match snapshot.playback {
        Some(Playback::Paused) => Some(InactivityCondition::Paused),
        Some(Playback::Stopped) => Some(InactivityCondition::Stopped),
        Some(Playback::Playing | Playback::Loading) | None => None,
    }
}

fn disconnected_snapshot(revision: u64) -> PresentationSnapshot {
    PresentationSnapshot {
        schema_version: 4,
        revision,
        availability: Availability::Disconnected,
        playback: None,
        tracked_output: None,
        tracked_zone: None,
        now_playing: None,
        timing: None,
        artwork: None,
        lyrics: None,
    }
}

fn authoritative_position_anchor(
    snapshot: &PresentationSnapshot,
    received_at: PresentationTime,
    behavior: PresentationBehavior,
) -> Result<Option<PositionAnchor>, PresentationError> {
    let Some(position) = authoritative_position(snapshot) else {
        return Ok(None);
    };
    let sample_age = if behavior == PresentationBehavior::Dynamic
        && snapshot.playback == Some(Playback::Playing)
    {
        source_sample_age(position, received_at.utc)?
    } else {
        Duration::ZERO
    };
    let duration_seconds = authoritative_duration(snapshot);
    let seconds = (position.seconds + sample_age.as_secs_f64())
        .min(duration_seconds.unwrap_or(f64::INFINITY));
    Ok(Some(PositionAnchor {
        seconds,
        anchored_at: received_at.monotonic,
        basis: PositionBasis::Authoritative,
    }))
}

fn source_sample_age(
    position: &TimingPosition,
    received_at: SystemTime,
) -> Result<Duration, PresentationError> {
    let sampled_at = OffsetDateTime::parse(&position.sampled_at, &Rfc3339).map_err(|_| {
        PresentationError("timing position sampledAt must be an RFC 3339 timestamp")
    })?;
    let sample_age = OffsetDateTime::from(received_at) - sampled_at;
    if sample_age.is_negative() {
        return Ok(Duration::ZERO);
    }

    Duration::try_from(sample_age)
        .map_err(|_| PresentationError("timing position sampledAt is outside the supported range"))
}

fn authoritative_position(snapshot: &PresentationSnapshot) -> Option<&TimingPosition> {
    snapshot.timing.as_ref()?.position.as_ref()
}

fn authoritative_duration(snapshot: &PresentationSnapshot) -> Option<f64> {
    snapshot.timing.as_ref()?.duration_seconds
}

fn can_observe_timing(snapshot: &PresentationSnapshot) -> bool {
    snapshot.availability == Availability::Available
        && snapshot.playback != Some(Playback::Stopped)
        && snapshot.now_playing.is_some()
}

fn has_complete_authoritative_timing(snapshot: &PresentationSnapshot) -> bool {
    authoritative_position(snapshot).is_some() && authoritative_duration(snapshot).is_some()
}

fn replaces_provisional_dimension(
    previous: &PresentationSnapshot,
    next: &PresentationSnapshot,
) -> bool {
    (authoritative_position(previous).is_none() && authoritative_position(next).is_some())
        || (authoritative_duration(previous).is_none() && authoritative_duration(next).is_some())
}

fn projected_position(
    position: PositionAnchor,
    playback: Option<Playback>,
    duration_seconds: Option<f64>,
    now: Duration,
    behavior: PresentationBehavior,
) -> f64 {
    let advancement =
        if behavior == PresentationBehavior::Dynamic && playback == Some(Playback::Playing) {
            now.saturating_sub(position.anchored_at).as_secs_f64()
        } else {
            0.0
        };
    (position.seconds + advancement).min(duration_seconds.unwrap_or(f64::INFINITY))
}

pub fn presentation_from_snapshot(
    snapshot: &PresentationSnapshot,
) -> Result<Presentation, PresentationError> {
    let timing = ResolvedTiming {
        position_seconds: authoritative_position(snapshot).map(|position| position.seconds),
        duration_seconds: authoritative_duration(snapshot),
    }
    .clamped();
    presentation_from_snapshot_with_timing(snapshot, timing, false)
}

fn presentation_from_snapshot_with_timing(
    snapshot: &PresentationSnapshot,
    timing: ResolvedTiming,
    timing_grace_active: bool,
) -> Result<Presentation, PresentationError> {
    if snapshot.availability != Availability::Available {
        return Ok(Presentation::FullField(unavailable_presentation(
            snapshot.availability,
            snapshot.tracked_output.as_ref(),
        )?));
    }

    let playback = snapshot.playback.ok_or(PresentationError(
        "an available snapshot requires playback state",
    ))?;
    let tracked_output = snapshot.tracked_output.as_ref().ok_or(PresentationError(
        "an available snapshot requires a Tracked Output",
    ))?;
    let tracked_zone = snapshot.tracked_zone.as_ref().ok_or(PresentationError(
        "an available snapshot requires a Tracked Zone",
    ))?;
    if playback == Playback::Stopped {
        return Ok(Presentation::FullField(available_full_field(
            presentation_status_for_playback(playback),
            "Nothing is playing",
            tracked_output,
            tracked_zone,
        )));
    }
    let now_playing = snapshot.now_playing.as_ref();
    let lyric_presentation = timing.position_seconds.and_then(|position_seconds| {
        snapshot
            .lyrics
            .as_ref()
            .and_then(|lyrics| lyric_presentation(lyrics, position_seconds))
    });
    let now_playing = NowPlayingPresentation {
        orientation: NowPlayingOrientation::default(),
        title: usable_metadata_line(
            now_playing.and_then(|now_playing| now_playing.title.as_deref()),
        ),
        artist: usable_metadata_line(
            now_playing.and_then(|now_playing| now_playing.artist.as_deref()),
        ),
        album: usable_metadata_line(
            now_playing.and_then(|now_playing| now_playing.album.as_deref()),
        ),
        tracked_output: tracked_output.name.clone(),
        tracked_zone: tracked_zone.name.clone(),
        status: presentation_status_for_playback(playback),
        playback_position_seconds: timing.position_seconds,
        timing_grace_active,
        progress: timing.position_seconds.zip(timing.duration_seconds).map(
            |(position_seconds, duration_seconds)| {
                presentation_progress(position_seconds, duration_seconds)
            },
        ),
        activity: (playback == Playback::Playing
            && !timing_grace_active
            && (timing.position_seconds.is_none() || timing.duration_seconds.is_none()))
        .then(|| Box::new(indeterminate_activity())),
        artwork_revision: snapshot.artwork.as_ref().map(|artwork| artwork.revision),
        artwork_path: snapshot
            .artwork
            .as_ref()
            .map(|artwork| artwork.path.clone()),
        lyrics: lyric_presentation.map(Box::new),
        lyrics_known: snapshot.lyrics.is_some(),
    };
    if !now_playing.has_usable_metadata() && now_playing.artwork_path.is_none() {
        return Ok(Presentation::FullField(trackless_full_field(&now_playing)));
    }

    Ok(Presentation::NowPlaying(now_playing))
}

fn indeterminate_activity() -> PresentationActivity {
    PresentationActivity {
        waveform: PresentationActivityWaveform {
            reference_heights_percent: [30, 70, 100, 48, 100, 70, 30],
            minimum_scale_percent: 28,
            phase_offsets: [0, 90, 180, 270, 360, 450, 540].map(Duration::from_millis),
            motion: PresentationActivityMotion::AlternatingEaseInOut {
                period: Duration::from_millis(1_100),
            },
        },
        heading: "Audio active",
        detail: "Timing unavailable",
    }
}

fn usable_metadata_line(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| is_usable_metadata_line(value))
        .map(str::to_owned)
}

fn is_usable_metadata_line(value: &str) -> bool {
    !value.trim().is_empty()
}

fn available_full_field(
    status: PresentationStatus,
    heading: &'static str,
    tracked_output: &TrackedOutput,
    tracked_zone: &TrackedZone,
) -> FullFieldPresentation {
    FullFieldPresentation {
        status,
        heading,
        explanation: None,
        identity: Some(PresentationIdentity::OutputAndZone {
            tracked_output: tracked_output.name.clone(),
            tracked_zone: tracked_zone.name.clone(),
        }),
    }
}

impl NowPlayingPresentation {
    /// Supported elapsed timing, even when duration is not yet available.
    pub fn elapsed_time(&self) -> Option<String> {
        self.playback_position_seconds.map(format_duration)
    }

    pub fn has_usable_metadata(&self) -> bool {
        [
            self.title.as_deref(),
            self.artist.as_deref(),
            self.album.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(is_usable_metadata_line)
    }
}

pub(crate) fn trackless_full_field(presentation: &NowPlayingPresentation) -> FullFieldPresentation {
    let heading = match presentation.status.symbol {
        PresentationStatusSymbol::Starting => "Preparing playback",
        PresentationStatusSymbol::Paused | PresentationStatusSymbol::Playing => {
            "Now Playing details unavailable"
        }
        _ => unreachable!("Now Playing fallback requires a playback Presentation Status"),
    };
    FullFieldPresentation {
        status: presentation.status,
        heading,
        explanation: None,
        identity: Some(PresentationIdentity::OutputAndZone {
            tracked_output: presentation.tracked_output.clone(),
            tracked_zone: presentation.tracked_zone.clone(),
        }),
    }
}

fn unavailable_presentation(
    availability: Availability,
    tracked_output: Option<&TrackedOutput>,
) -> Result<FullFieldPresentation, PresentationError> {
    let status = presentation_status_for_availability(availability);
    Ok(match availability {
        Availability::PairingRequired => FullFieldPresentation {
            status,
            heading: "Enable RoonScape",
            explanation: Some("In a Roon client, open Settings → Extensions and enable RoonScape."),
            identity: None,
        },
        Availability::Disconnected => FullFieldPresentation {
            status,
            heading: "Waiting for Roon",
            explanation: Some("Check Roon Server and the network."),
            identity: None,
        },
        Availability::OutputUnavailable => FullFieldPresentation {
            status,
            heading: "Check the selected output",
            explanation: Some(
                "Open RoonScape setup to choose another Tracked Output, or make the selected output available in Roon.",
            ),
            identity: Some(PresentationIdentity::OutputOnly {
                tracked_output: tracked_output
                    .ok_or(PresentationError(
                        "an output-unavailable snapshot requires a Tracked Output",
                    ))?
                    .name
                    .clone(),
            }),
        },
        Availability::Available => unreachable!("available snapshots use Now Playing"),
    })
}

fn presentation_status_for_playback(playback: Playback) -> PresentationStatus {
    match playback {
        Playback::Playing => PresentationStatus {
            label: "PLAYING",
            symbol: PresentationStatusSymbol::Playing,
            motion: PresentationStatusMotion::Static,
            emphasis: PresentationStatusEmphasis::FullAccent,
        },
        Playback::Paused => PresentationStatus {
            label: "PAUSED",
            symbol: PresentationStatusSymbol::Paused,
            motion: PresentationStatusMotion::Static,
            emphasis: PresentationStatusEmphasis::MutedAccent,
        },
        Playback::Loading => PresentationStatus {
            label: "STARTING",
            symbol: PresentationStatusSymbol::Starting,
            motion: PresentationStatusMotion::ContinuousRotation {
                period: Duration::from_millis(1_800),
            },
            emphasis: PresentationStatusEmphasis::FullAccent,
        },
        Playback::Stopped => PresentationStatus {
            label: "IDLE",
            symbol: PresentationStatusSymbol::Idle,
            motion: PresentationStatusMotion::Static,
            emphasis: PresentationStatusEmphasis::MutedAccent,
        },
    }
}

fn presentation_status_for_availability(availability: Availability) -> PresentationStatus {
    let (label, symbol) = match availability {
        Availability::PairingRequired => (
            "PAIRING REQUIRED",
            PresentationStatusSymbol::PairingRequired,
        ),
        Availability::Disconnected => ("DISCONNECTED", PresentationStatusSymbol::Disconnected),
        Availability::OutputUnavailable => (
            "OUTPUT UNAVAILABLE",
            PresentationStatusSymbol::OutputUnavailable,
        ),
        Availability::Available => {
            unreachable!("available snapshots use playback Presentation Status")
        }
    };
    PresentationStatus {
        label,
        symbol,
        motion: PresentationStatusMotion::Static,
        emphasis: PresentationStatusEmphasis::FullAccent,
    }
}

fn presentation_progress(position_seconds: f64, duration_seconds: f64) -> PresentationProgress {
    let remaining = duration_seconds - position_seconds;

    PresentationProgress {
        fraction: position_seconds / duration_seconds,
        elapsed: format_duration(position_seconds),
        remaining: format!("−{}", format_duration(remaining)),
    }
}

fn lyric_presentation(
    lyrics: &SynchronizedLyrics,
    position_seconds: f64,
) -> Option<LyricPresentation> {
    const FINAL_HOLD_SECONDS: f64 = 3.0;
    const ENTRY_LEAD_SECONDS: f64 = 3.0;

    let first_index = lyrics
        .cues
        .iter()
        .position(|cue| !cue.text.trim().is_empty())?;
    let first = &lyrics.cues[first_index];
    let last = lyrics.cues.last()?;
    if position_seconds + ENTRY_LEAD_SECONDS < first.at_seconds
        || position_seconds > last.at_seconds + FINAL_HOLD_SECONDS
    {
        return None;
    }
    let preparing = position_seconds < first.at_seconds;
    let current_index = if preparing {
        first_index
    } else {
        lyrics
            .cues
            .iter()
            .rposition(|cue| cue.at_seconds <= position_seconds)?
    };
    let target_index = if preparing {
        first_index
    } else {
        current_index + 1
    };
    let handoff = lyrics.cues.get(target_index).and_then(|target| {
        // Preserve the existing visual pace: the former 620/440 ms motions
        // reached their visible endpoints at 78% of their nominal durations.
        let lead = if target.text.trim().is_empty() {
            0.3432
        } else {
            0.4836
        };
        let start = (target.at_seconds - lead).max(if preparing {
            0.0
        } else {
            lyrics.cues[current_index].at_seconds
        });
        (position_seconds > start && position_seconds < target.at_seconds).then(|| LyricHandoff {
            target_index,
            elapsed: Duration::from_secs_f64(position_seconds - start),
            duration: Duration::from_secs_f64(target.at_seconds - start),
        })
    });
    Some(LyricPresentation {
        timeline_signature: lyric_timeline_signature(lyrics),
        timeline: lyrics.cues.iter().map(|cue| cue.text.clone()).collect(),
        current_index,
        preparing,
        handoff,
    })
}

fn lyric_timeline_signature(lyrics: &SynchronizedLyrics) -> u64 {
    let mut hasher = DefaultHasher::new();
    lyrics.cues.len().hash(&mut hasher);
    for cue in &lyrics.cues {
        cue.at_seconds.to_bits().hash(&mut hasher);
        cue.text.hash(&mut hasher);
    }
    hasher.finish()
}

fn format_duration(seconds: f64) -> String {
    let total_seconds = seconds.round() as u64;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}
