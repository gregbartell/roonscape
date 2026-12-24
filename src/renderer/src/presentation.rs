use std::error::Error;
use std::f64::consts::PI;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::configuration::OledProtectionConfiguration;
use crate::contract::{
    LyricCue, NowPlaying, Playback, PlaybackSnapshot, RoonAvailability, SynchronizedLyrics,
    TimingPosition, TrackedOutput, TrackedZone,
};

const PIXEL_SHIFT_HORIZONTAL_BOUND: i32 = 18;
const PIXEL_SHIFT_VERTICAL_BOUND: i32 = 12;
const ESTIMATED_TIMING_GRACE: Duration = Duration::from_secs(5);
const SEEK_DISCONTINUITY_SECONDS: f64 = 0.5;
const TIMING_CONVERGENCE_RATE: f64 = 0.75;
const LYRIC_ENTRY_LEAD_SECONDS: f64 = 3.0;
const LYRIC_FINAL_HOLD_SECONDS: f64 = 3.0;
const LYRIC_SHORT_OPENING_SECONDS: f64 = 8.0;
const MIN_INTERIOR_BLANK_CUE_SECONDS: f64 = 2.0;

fn pixel_shift_offset(tick: u128) -> LayoutOffset {
    let tick = (tick % 120) as i32;
    let step = tick % 60;
    let diagonal_rise = |run| (2 * run + 1) / 3;
    let (x, y) = match step {
        0..18 => (step, diagonal_rise(step)),
        18..42 => (
            PIXEL_SHIFT_HORIZONTAL_BOUND,
            PIXEL_SHIFT_VERTICAL_BOUND - (step - 18),
        ),
        _ => (60 - step, -diagonal_rise(60 - step)),
    };
    let direction = if tick < 60 { 1 } else { -1 };
    LayoutOffset {
        x: f64::from(direction * x),
        y: f64::from(direction * y),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Presentation {
    NowPlaying(NowPlayingPresentation),
    StatusScreen(StatusScreen),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusIndicator {
    pub label: &'static str,
    pub symbol: StatusIndicatorSymbol,
    pub motion: StatusIndicatorMotion,
    pub emphasis: StatusIndicatorEmphasis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusIndicatorSymbol {
    Playing,
    Paused,
    Starting,
    Idle,
    AuthorizationRequired,
    Disconnected,
    OutputUnavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusIndicatorMotion {
    Static,
    ContinuousRotation { period: Duration },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusIndicatorEmphasis {
    FullAccent,
    MutedAccent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlayingPresentation {
    pub layout_flip: LayoutFlip,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub tracked_output: String,
    pub tracked_zone: String,
    pub status: StatusIndicator,
    pub progress: Option<PresentationProgress>,
    pub playback_position_seconds: Option<f64>,
    /// Existing timing grace, shared by estimated timing and visual rail retention.
    pub timing_grace_active: bool,
    pub activity: Option<Box<PresentationActivity>>,
    pub artwork_revision: Option<u64>,
    pub artwork_path: Option<String>,
    pub lyrics: Option<Box<LyricPresentation>>,
    pub lyric_information: LyricInformation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricInformation {
    Pending,
    Known,
    ShortOpening,
    LongOpening,
}

impl LyricInformation {
    pub fn is_known(self) -> bool {
        self != Self::Pending
    }

    pub fn is_short_opening(self) -> bool {
        self == Self::ShortOpening
    }

    pub fn is_before_preparation(self) -> bool {
        matches!(self, Self::ShortOpening | Self::LongOpening)
    }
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
pub enum LayoutFlip {
    #[default]
    ArtworkLeft,
    ArtworkRight,
}

#[derive(Clone, Debug)]
pub struct LyricPresentation {
    pub timeline_signature: u64,
    pub timeline: Arc<[String]>,
    pub current_index: usize,
    pub preparing: bool,
    /// Playback-relative phase of the handoff into the next timed cue.
    pub handoff: Option<LyricHandoff>,
}

impl PartialEq for LyricPresentation {
    fn eq(&self, other: &Self) -> bool {
        self.timeline_signature == other.timeline_signature
            && self.current_index == other.current_index
            && self.preparing == other.preparing
            && self.handoff == other.handoff
            && (Arc::ptr_eq(&self.timeline, &other.timeline) || self.timeline == other.timeline)
    }
}

impl Eq for LyricPresentation {}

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
pub struct StatusScreen {
    pub status: StatusIndicator,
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
    pub foreground_gliding: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutOffset {
    pub x: f64,
    pub y: f64,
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

impl StatusIndicatorMotion {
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
struct CachedLyricTimeline {
    retain_preparation: bool,
    signature: u64,
    timeline: Arc<[String]>,
}

impl CachedLyricTimeline {
    fn update(
        previous: Option<&Self>,
        lyrics: Option<&SynchronizedLyrics>,
        retain_preparation: bool,
    ) -> Option<Self> {
        let lyrics = lyrics?;
        let cues = display_lyric_cues(lyrics);
        let signature = lyric_timeline_signature(&cues);
        if let Some(previous) = previous
            && previous.signature == signature
            && previous.timeline.len() == cues.len()
            && previous
                .timeline
                .iter()
                .zip(&cues)
                .all(|(text, cue)| text == &cue.text)
        {
            return Some(Self {
                retain_preparation,
                ..previous.clone()
            });
        }
        Some(Self {
            signature,
            timeline: cues.iter().map(|cue| cue.text.clone()).collect(),
            retain_preparation: false,
        })
    }
}

#[derive(Clone)]
pub struct PresentationState {
    snapshot: PlaybackSnapshot,
    cached_lyrics: Option<CachedLyricTimeline>,
    timing: TimingContinuity,
    now_playing_generation: u64,
    layout_flip: LayoutFlip,
    target_layout_flip: LayoutFlip,
    layout_flip_dwell: Duration,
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
    last_raw_reported_seconds: Option<f64>,
    grace: TimingGrace,
    known_now_playing: Option<KnownNowPlaying>,
    awaiting_first_track: bool,
}

#[derive(Clone, Copy, Debug)]
struct PositionAnchor {
    seconds: f64,
    anchored_at: Duration,
    basis: PositionBasis,
    converge_from_seconds: Option<f64>,
}

impl PositionAnchor {
    fn clamped(mut self, duration_seconds: Option<f64>) -> Self {
        if let Some(duration_seconds) = duration_seconds {
            self.seconds = self.seconds.min(duration_seconds);
            if let Some(start) = &mut self.converge_from_seconds {
                *start = start.min(duration_seconds);
            }
        }
        self
    }

    fn initial_seconds(self) -> f64 {
        self.converge_from_seconds.unwrap_or(self.seconds)
    }

    fn project_at(
        self,
        playback: Option<Playback>,
        duration_seconds: Option<f64>,
        now: Duration,
        behavior: PresentationBehavior,
    ) -> (f64, bool) {
        let (raw, converging) =
            if behavior == PresentationBehavior::Dynamic && playback == Some(Playback::Playing) {
                let elapsed = now.saturating_sub(self.anchored_at).as_secs_f64();
                let target = self.seconds + elapsed;
                match self.converge_from_seconds {
                    Some(start) => {
                        let converging_position = start + elapsed * TIMING_CONVERGENCE_RATE;
                        (
                            target.max(converging_position),
                            converging_position > target,
                        )
                    }
                    None => (target, false),
                }
            } else {
                (self.initial_seconds(), false)
            };
        (
            raw.min(duration_seconds.unwrap_or(f64::INFINITY)),
            converging,
        )
    }

    fn reanchored_at(
        self,
        playback: Option<Playback>,
        duration_seconds: Option<f64>,
        now: Duration,
        behavior: PresentationBehavior,
    ) -> (Self, bool) {
        let (seconds, converging) = self.project_at(playback, duration_seconds, now, behavior);
        (
            Self {
                seconds,
                anchored_at: now,
                basis: self.basis,
                converge_from_seconds: None,
            },
            converging,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PositionUpdate {
    Continuous,
    Seek,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PositionBasis {
    Reported,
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
        snapshot: &PlaybackSnapshot,
        anchored_at: PresentationTime,
        behavior: PresentationBehavior,
    ) -> Result<Self, PresentationError> {
        let retained_position = reported_position_anchor(snapshot, anchored_at, behavior)?;
        let retained_duration_seconds = reported_duration(snapshot);
        let grace = if has_complete_reported_timing(snapshot) {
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
            last_raw_reported_seconds: reported_position(snapshot).map(|position| position.seconds),
            grace,
            known_now_playing: snapshot.now_playing.as_ref().map(KnownNowPlaying::from),
            awaiting_first_track: snapshot.availability == RoonAvailability::Available
                && snapshot.playback == Some(Playback::Stopped),
        })
    }

    fn discarded() -> Self {
        Self {
            retained_position: None,
            retained_duration_seconds: None,
            last_raw_reported_seconds: None,
            grace: TimingGrace::Expired,
            known_now_playing: None,
            awaiting_first_track: false,
        }
    }

    fn update(
        &mut self,
        previous: &PlaybackSnapshot,
        next: &PlaybackSnapshot,
        anchored_at: PresentationTime,
        behavior: PresentationBehavior,
    ) -> Result<(NowPlayingContinuity, PositionUpdate), PresentationError> {
        let mut position_update = PositionUpdate::Continuous;
        let next_raw_reported = reported_position(next).map(|position| position.seconds);
        let prev_raw_reported = self.last_raw_reported_seconds;
        let next_reported_position = reported_position_anchor(next, anchored_at, behavior)?;
        let zone_continues = previous.availability == RoonAvailability::Available
            && next.availability == RoonAvailability::Available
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
        self.awaiting_first_track = next.availability == RoonAvailability::Available
            && (next.playback == Some(Playback::Stopped)
                || (zone_continues && self.awaiting_first_track && next_known.is_none()));

        if self.grace.has_expired_at(anchored_at.monotonic) {
            self.grace = TimingGrace::Expired;
        }

        let (retained_position_now, previous_was_converging) = match self.retained_position {
            Some(position) => {
                let (reanchored, converging) = position.reanchored_at(
                    previous.playback,
                    self.retained_duration_seconds,
                    anchored_at.monotonic,
                    behavior,
                );
                (Some(reanchored), converging)
            }
            None => (None, false),
        };

        if !keeps_timing {
            self.retained_position = next_reported_position;
            self.retained_duration_seconds = reported_duration(next);
            self.last_raw_reported_seconds = next_raw_reported;
            self.grace = if has_complete_reported_timing(next) {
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
                self.last_raw_reported_seconds = None;
            }
            if let Some(duration_seconds) = reported_duration(next) {
                self.retained_duration_seconds = Some(duration_seconds);
            }
            if let Some(position) = next_reported_position {
                let reported = position.clamped(self.retained_duration_seconds);
                let raw_non_decreasing = prev_raw_reported
                    .zip(next_raw_reported)
                    .is_some_and(|(prev, next)| next >= prev);
                let resolved = if now_playing_continues
                    && behavior == PresentationBehavior::Dynamic
                    && previous.playback == Some(Playback::Playing)
                    && raw_non_decreasing
                    && let Some(current) = retained_position_now
                {
                    let projected_now = current.clamped(self.retained_duration_seconds).seconds;
                    resolve_continuing_position(
                        reported,
                        projected_now,
                        next.playback,
                        previous_was_converging,
                    )
                } else {
                    reported
                };
                if now_playing_continues && let Some(current) = retained_position_now {
                    // Starting and Paused can repeat a tick after local projection
                    // has advanced. A stationary clock cannot move on its own.
                    let was_advancing = previous.playback == Some(Playback::Playing);
                    let advancing = next.playback == Some(Playback::Playing);
                    let tick_changed = prev_raw_reported != next_raw_reported;
                    let jump = (resolved.initial_seconds() - current.seconds).abs();
                    let discontinuity = match (was_advancing, advancing) {
                        (false, false) => tick_changed,
                        (true, true) => jump > SEEK_DISCONTINUITY_SECONDS,
                        _ => tick_changed && jump > SEEK_DISCONTINUITY_SECONDS,
                    };
                    // The first report corrects a zero-based estimate. Only
                    // subsequent reports can establish a seek from a known tick.
                    if current.basis == PositionBasis::Reported
                        && (!raw_non_decreasing || discontinuity)
                    {
                        position_update = PositionUpdate::Seek;
                    }
                }
                self.retained_position = Some(resolved);
                self.last_raw_reported_seconds = next_raw_reported;
            } else if now_playing_changed {
                self.retained_position = Some(PositionAnchor {
                    seconds: 0.0,
                    anchored_at: anchored_at.monotonic,
                    basis: PositionBasis::Zero,
                    converge_from_seconds: None,
                });
            } else if previous.playback != Some(Playback::Playing)
                || next.playback != Some(Playback::Playing)
            {
                self.retained_position = retained_position_now;
            }

            if let Some(position) = &mut self.retained_position {
                *position = position.clamped(self.retained_duration_seconds);
            }

            if has_complete_reported_timing(next) {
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
        let continuity = if now_playing_continues {
            NowPlayingContinuity::Continues
        } else if !zone_continues || track_compatibility == Some(false) {
            NowPlayingContinuity::Replacement
        } else {
            NowPlayingContinuity::Unknown
        };
        Ok((continuity, position_update))
    }

    fn reanchor_at(
        &mut self,
        playback: Option<Playback>,
        now: Duration,
        behavior: PresentationBehavior,
    ) {
        self.retained_position = self.retained_position.map(|position| {
            position
                .reanchored_at(playback, self.retained_duration_seconds, now, behavior)
                .0
        });
    }

    fn resolved_at(
        &self,
        snapshot: &PlaybackSnapshot,
        now: Duration,
        behavior: PresentationBehavior,
    ) -> ResolvedTiming {
        let position_is_reported = reported_position(snapshot).is_some();
        let duration_is_reported = reported_duration(snapshot).is_some();
        let estimated_allowed = self.grace.is_active_at(now);
        let estimated_position_allowed = estimated_allowed
            && self.retained_position.is_some_and(|position| {
                position.basis == PositionBasis::Reported
                    || self.retained_duration_seconds.is_some()
            });
        let position_seconds = (position_is_reported || estimated_position_allowed)
            .then(|| {
                self.retained_position.map(|position| {
                    position
                        .project_at(
                            snapshot.playback,
                            self.retained_duration_seconds,
                            now,
                            behavior,
                        )
                        .0
                })
            })
            .flatten();
        let duration_seconds = (duration_is_reported || estimated_allowed)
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
        snapshot: &PlaybackSnapshot,
        now: Duration,
        behavior: PresentationBehavior,
    ) -> bool {
        if !self.grace.is_active_at(now) {
            return false;
        }
        let timing = self.resolved_at(snapshot, now, behavior);
        let progress_depends_on_estimated = timing.position_seconds.is_some()
            && timing.duration_seconds.is_some()
            && (reported_position(snapshot).is_none() || reported_duration(snapshot).is_none());
        let lyrics_depend_on_estimated = snapshot.timed_lyrics().is_some()
            && timing.position_seconds.is_some()
            && reported_position(snapshot).is_none();
        progress_depends_on_estimated || lyrics_depend_on_estimated
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InactivityCondition {
    Paused,
    Stopped,
    Unavailable(RoonAvailability),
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
            cached_lyrics: None,
            timing: TimingContinuity::discarded(),
            now_playing_generation: 0,
            layout_flip: LayoutFlip::default(),
            target_layout_flip: LayoutFlip::default(),
            layout_flip_dwell: Duration::ZERO,
            now_playing_anchored_at: None,
            displayed_now_playing: None,
            oled_protection,
            pixel_shift_anchored_at: anchored_at,
            inactivity_condition: Some(InactivityCondition::Unavailable(
                RoonAvailability::Disconnected,
            )),
            inactivity_anchored_at: anchored_at,
            behavior,
        }
    }

    pub fn new(
        snapshot: PlaybackSnapshot,
        anchored_at: PresentationTime,
    ) -> Result<Self, PresentationError> {
        Self::new_with_oled_protection(
            snapshot,
            anchored_at,
            OledProtectionConfiguration::default(),
        )
    }

    pub fn new_with_oled_protection(
        snapshot: PlaybackSnapshot,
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
        snapshot: PlaybackSnapshot,
        anchored_at: PresentationTime,
        oled_protection: OledProtectionConfiguration,
        behavior: PresentationBehavior,
    ) -> Result<Self, PresentationError> {
        presentation_from_snapshot(&snapshot)?;
        let cached_lyrics = CachedLyricTimeline::update(None, snapshot.timed_lyrics(), false);
        let timing = TimingContinuity::new(&snapshot, anchored_at, behavior)?;
        let inactivity_condition = inactivity_condition(&snapshot);
        Ok(Self {
            snapshot,
            cached_lyrics,
            timing,
            now_playing_generation: 0,
            layout_flip: LayoutFlip::default(),
            target_layout_flip: LayoutFlip::default(),
            layout_flip_dwell: Duration::ZERO,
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
        snapshot: PlaybackSnapshot,
        anchored_at: PresentationTime,
    ) -> Result<PresentationUpdate, PresentationError> {
        self.update_snapshot(snapshot, anchored_at, false)
    }

    pub fn update_for_fixture_selection(
        &mut self,
        snapshot: PlaybackSnapshot,
        anchored_at: PresentationTime,
    ) -> Result<PresentationUpdate, PresentationError> {
        self.update_snapshot(snapshot, anchored_at, true)
    }

    fn update_snapshot(
        &mut self,
        snapshot: PlaybackSnapshot,
        anchored_at: PresentationTime,
        restart_inactivity: bool,
    ) -> Result<PresentationUpdate, PresentationError> {
        let previous_presentation = self.presentation_at(anchored_at.monotonic)?;
        let reconciles_estimated_timing =
            self.timing.influences_presentation_at(
                &self.snapshot,
                anchored_at.monotonic,
                self.behavior,
            ) && replaces_estimated_dimension(&self.snapshot, &snapshot)
                && same_composition_except_timing(&self.snapshot, &snapshot);
        let next_presentation = presentation_from_snapshot(&snapshot)?;
        let next_inactivity_condition = inactivity_condition(&snapshot);
        let (continuity, position_update) =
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
        // Local projection may have started preparation before the first
        // report, or before Starting or Paused repeats an earlier tick.
        let retain_preparation = continuity == NowPlayingContinuity::Continues
            && position_update == PositionUpdate::Continuous
            && matches!(&previous_presentation, Presentation::NowPlaying(previous) if previous.lyrics.is_some())
            && matches!(&next_presentation, Presentation::NowPlaying(next) if next.lyrics.is_none());
        self.cached_lyrics = CachedLyricTimeline::update(
            self.cached_lyrics.as_ref(),
            snapshot.timed_lyrics(),
            retain_preparation,
        );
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
                self.choose_layout_flip(anchored_at.monotonic);
            } else {
                self.target_layout_flip = self.layout_flip;
            }
        }
        let next_presentation = self.presentation_at(anchored_at.monotonic)?;
        Ok(
            if continuity != NowPlayingContinuity::Continues
                && matches!(previous_presentation, Presentation::NowPlaying(_))
                && matches!(next_presentation, Presentation::NowPlaying(_))
            {
                PresentationUpdate::TransitionRequired
            } else if reconciles_estimated_timing {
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
        self.cached_lyrics = None;
        self.timing = TimingContinuity::discarded();
        self.now_playing_generation += 1;
        update
    }

    fn choose_layout_flip(&mut self, now: Duration) {
        let elapsed = self
            .now_playing_anchored_at
            .map_or(Duration::ZERO, |start| now.saturating_sub(start));
        let dwell = self.layout_flip_dwell.saturating_add(elapsed);
        self.target_layout_flip = if self.behavior == PresentationBehavior::Dynamic
            && self
                .oled_protection
                .layout_flip_dwell()
                .is_some_and(|threshold| dwell >= threshold)
        {
            match self.layout_flip {
                LayoutFlip::ArtworkLeft => LayoutFlip::ArtworkRight,
                LayoutFlip::ArtworkRight => LayoutFlip::ArtworkLeft,
            }
        } else {
            self.layout_flip
        };
    }

    /// Account for the resolved presentation when it becomes visible.
    pub fn observe_displayed(&mut self, presentation: &Presentation, now: Duration) {
        if self.behavior == PresentationBehavior::StaticFixture {
            return;
        }
        match presentation {
            Presentation::NowPlaying(value) if value.layout_flip != self.layout_flip => {
                self.layout_flip = value.layout_flip;
                self.layout_flip_dwell = Duration::ZERO;
                self.now_playing_anchored_at = Some(now);
                self.record_displayed_now_playing();
            }
            Presentation::NowPlaying(_) => {
                self.now_playing_anchored_at.get_or_insert(now);
                self.record_displayed_now_playing();
            }
            Presentation::StatusScreen(_) => {
                self.displayed_now_playing = None;
                if let Some(start) = self.now_playing_anchored_at.take() {
                    self.layout_flip_dwell = self
                        .layout_flip_dwell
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
            self.cached_lyrics.as_ref(),
        )?;
        if let Presentation::NowPlaying(value) = &mut presentation {
            value.layout_flip = self.target_layout_flip;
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
        self.timing
            .reanchor_at(self.snapshot.playback, now, self.behavior);
        self.snapshot.playback = incoming.snapshot.playback;
    }

    /// Changes when the timing continuity rule observes a new track or a break
    /// in Tracked Zone availability, including boundaries between rendered frames.
    pub fn now_playing_generation(&self) -> u64 {
        self.now_playing_generation
    }

    pub fn frame_at(&self, now: Duration) -> Result<PresentationFrame, PresentationError> {
        self.frame_at_with_animations(now, true)
    }

    pub fn frame_at_with_animations(
        &self,
        now: Duration,
        animations_enabled: bool,
    ) -> Result<PresentationFrame, PresentationError> {
        let (foreground_offset, foreground_gliding) =
            self.foreground_shift_at(now, animations_enabled);
        Ok(PresentationFrame {
            presentation: self.presentation_at(now)?,
            inactivity_opacity: self.inactivity_opacity_at(now),
            foreground_offset,
            foreground_gliding,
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

    fn foreground_shift_at(&self, now: Duration, animations_enabled: bool) -> (LayoutOffset, bool) {
        if self.behavior == PresentationBehavior::StaticFixture {
            return (LayoutOffset::default(), false);
        }
        let elapsed = now.saturating_sub(self.pixel_shift_anchored_at).as_nanos();
        let cadence = self.oled_protection.pixel_shift_cadence().as_nanos();
        let tick = elapsed / cadence;
        let target = pixel_shift_offset(tick);
        let phase = elapsed % cadence;
        let glide = cadence.min(Duration::from_secs(1).as_nanos());
        if tick == 0 || !animations_enabled || phase >= glide {
            return (target, false);
        }
        let previous = pixel_shift_offset(tick - 1);
        let t = phase as f64 / glide as f64;
        let eased = t * t * (3.0 - 2.0 * t);
        (
            LayoutOffset {
                x: previous.x + (target.x - previous.x) * eased,
                y: previous.y + (target.y - previous.y) * eased,
            },
            true,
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
        matches!(self, Self::Active { started_at } if now.saturating_sub(started_at) < ESTIMATED_TIMING_GRACE)
    }

    fn has_expired_at(self, now: Duration) -> bool {
        matches!(self, Self::Active { started_at } if now.saturating_sub(started_at) >= ESTIMATED_TIMING_GRACE)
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

fn same_composition_except_timing(left: &PlaybackSnapshot, right: &PlaybackSnapshot) -> bool {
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
    let in_place = match (previous, next) {
        (Presentation::NowPlaying(previous), Presentation::NowPlaying(next)) => {
            let NowPlayingPresentation {
                layout_flip,
                title,
                artist,
                album,
                tracked_output,
                tracked_zone,
                status: _,
                progress: _,
                playback_position_seconds: _,
                timing_grace_active: _,
                activity: _,
                artwork_revision: _,
                artwork_path: _,
                lyrics: _,
                lyric_information: _,
            } = previous;
            *layout_flip == next.layout_flip
                && *tracked_output == next.tracked_output
                && *tracked_zone == next.tracked_zone
                && ((*title == next.title && *artist == next.artist && *album == next.album)
                    || previous.has_compatible_metadata(next))
        }
        (Presentation::StatusScreen(previous), Presentation::StatusScreen(next)) => {
            let StatusScreen {
                status: _,
                heading,
                explanation,
                identity,
            } = previous;
            *heading == next.heading
                && *explanation == next.explanation
                && *identity == next.identity
        }
        _ => false,
    };
    if in_place {
        PresentationUpdate::InPlace
    } else {
        PresentationUpdate::TransitionRequired
    }
}

fn inactivity_condition(snapshot: &PlaybackSnapshot) -> Option<InactivityCondition> {
    if snapshot.availability != RoonAvailability::Available {
        return Some(InactivityCondition::Unavailable(snapshot.availability));
    }

    match snapshot.playback {
        Some(Playback::Paused) => Some(InactivityCondition::Paused),
        Some(Playback::Stopped) => Some(InactivityCondition::Stopped),
        Some(Playback::Playing | Playback::Loading) | None => None,
    }
}

fn disconnected_snapshot(revision: u64) -> PlaybackSnapshot {
    PlaybackSnapshot {
        schema_version: 5,
        revision,
        availability: RoonAvailability::Disconnected,
        playback: None,
        tracked_output: None,
        tracked_zone: None,
        now_playing: None,
        timing: None,
        artwork: None,
        lyrics: None,
    }
}

fn reported_position_anchor(
    snapshot: &PlaybackSnapshot,
    received_at: PresentationTime,
    behavior: PresentationBehavior,
) -> Result<Option<PositionAnchor>, PresentationError> {
    let Some(position) = reported_position(snapshot) else {
        return Ok(None);
    };
    let sample_age = if behavior == PresentationBehavior::Dynamic
        && snapshot.playback == Some(Playback::Playing)
    {
        source_sample_age(position, received_at.utc)?
    } else {
        Duration::ZERO
    };
    let duration_seconds = reported_duration(snapshot);
    let seconds = (position.seconds + sample_age.as_secs_f64())
        .min(duration_seconds.unwrap_or(f64::INFINITY));
    Ok(Some(PositionAnchor {
        seconds,
        anchored_at: received_at.monotonic,
        basis: PositionBasis::Reported,
        converge_from_seconds: None,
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

fn reported_position(snapshot: &PlaybackSnapshot) -> Option<&TimingPosition> {
    snapshot.timing.as_ref()?.position.as_ref()
}

fn reported_duration(snapshot: &PlaybackSnapshot) -> Option<f64> {
    snapshot.timing.as_ref()?.duration_seconds
}

fn can_observe_timing(snapshot: &PlaybackSnapshot) -> bool {
    snapshot.availability == RoonAvailability::Available
        && snapshot.playback != Some(Playback::Stopped)
        && snapshot.now_playing.is_some()
}

fn has_complete_reported_timing(snapshot: &PlaybackSnapshot) -> bool {
    reported_position(snapshot).is_some() && reported_duration(snapshot).is_some()
}

fn replaces_estimated_dimension(previous: &PlaybackSnapshot, next: &PlaybackSnapshot) -> bool {
    (reported_position(previous).is_none() && reported_position(next).is_some())
        || (reported_duration(previous).is_none() && reported_duration(next).is_some())
}

fn resolve_continuing_position(
    reported: PositionAnchor,
    projected_now: f64,
    next_playback: Option<Playback>,
    previous_was_converging: bool,
) -> PositionAnchor {
    let lag = projected_now - reported.seconds;
    match next_playback {
        Some(Playback::Playing) if lag > 0.0 && lag <= SEEK_DISCONTINUITY_SECONDS => {
            PositionAnchor {
                converge_from_seconds: Some(projected_now),
                ..reported
            }
        }
        Some(Playback::Paused) if previous_was_converging && lag > 0.0 => PositionAnchor {
            seconds: projected_now,
            converge_from_seconds: None,
            ..reported
        },
        _ => reported,
    }
}

pub fn presentation_from_snapshot(
    snapshot: &PlaybackSnapshot,
) -> Result<Presentation, PresentationError> {
    let timing = ResolvedTiming {
        position_seconds: reported_position(snapshot).map(|position| position.seconds),
        duration_seconds: reported_duration(snapshot),
    }
    .clamped();
    presentation_from_snapshot_with_timing(snapshot, timing, false, None)
}

fn presentation_from_snapshot_with_timing(
    snapshot: &PlaybackSnapshot,
    timing: ResolvedTiming,
    timing_grace_active: bool,
    cached_lyrics: Option<&CachedLyricTimeline>,
) -> Result<Presentation, PresentationError> {
    if snapshot.availability != RoonAvailability::Available {
        return Ok(Presentation::StatusScreen(unavailable_presentation(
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
        return Ok(Presentation::StatusScreen(available_status_screen(
            status_indicator_for_playback(playback),
            "Nothing is playing",
            tracked_output,
            tracked_zone,
        )));
    }
    let now_playing = snapshot.now_playing.as_ref();
    let lyric_presentation = timing.position_seconds.and_then(|position_seconds| {
        snapshot
            .timed_lyrics()
            .and_then(|lyrics| lyric_presentation(lyrics, position_seconds, cached_lyrics))
    });
    let now_playing = NowPlayingPresentation {
        layout_flip: LayoutFlip::default(),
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
        status: status_indicator_for_playback(playback),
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
        lyric_information: lyric_information(snapshot.lyrics.as_ref(), timing.position_seconds),
    };
    if !now_playing.has_usable_metadata() && now_playing.artwork_path.is_none() {
        return Ok(Presentation::StatusScreen(trackless_status_screen(
            &now_playing,
        )));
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

fn available_status_screen(
    status: StatusIndicator,
    heading: &'static str,
    tracked_output: &TrackedOutput,
    tracked_zone: &TrackedZone,
) -> StatusScreen {
    StatusScreen {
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

pub(crate) fn trackless_status_screen(presentation: &NowPlayingPresentation) -> StatusScreen {
    let heading = match presentation.status.symbol {
        StatusIndicatorSymbol::Starting => "Preparing playback",
        StatusIndicatorSymbol::Paused | StatusIndicatorSymbol::Playing => {
            "Now Playing details unavailable"
        }
        _ => unreachable!("Now Playing fallback requires a playback Status Indicator"),
    };
    StatusScreen {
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
    availability: RoonAvailability,
    tracked_output: Option<&TrackedOutput>,
) -> Result<StatusScreen, PresentationError> {
    let status = status_indicator_for_availability(availability);
    Ok(match availability {
        RoonAvailability::AuthorizationRequired => StatusScreen {
            status,
            heading: "Enable RoonScape",
            explanation: Some("In a Roon client, open Settings → Extensions and enable RoonScape."),
            identity: None,
        },
        RoonAvailability::Disconnected => StatusScreen {
            status,
            heading: "Waiting for Roon",
            explanation: Some("Check Roon Server and the network."),
            identity: None,
        },
        RoonAvailability::OutputUnavailable => StatusScreen {
            status,
            heading: "Check the selected output",
            explanation: Some(
                "Open RoonScape setup to choose another output, or make the selected output available in Roon.",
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
        RoonAvailability::Available => unreachable!("available snapshots use Now Playing"),
    })
}

fn status_indicator_for_playback(playback: Playback) -> StatusIndicator {
    match playback {
        Playback::Playing => StatusIndicator {
            label: "PLAYING",
            symbol: StatusIndicatorSymbol::Playing,
            motion: StatusIndicatorMotion::Static,
            emphasis: StatusIndicatorEmphasis::FullAccent,
        },
        Playback::Paused => StatusIndicator {
            label: "PAUSED",
            symbol: StatusIndicatorSymbol::Paused,
            motion: StatusIndicatorMotion::Static,
            emphasis: StatusIndicatorEmphasis::MutedAccent,
        },
        Playback::Loading => StatusIndicator {
            label: "STARTING",
            symbol: StatusIndicatorSymbol::Starting,
            motion: StatusIndicatorMotion::ContinuousRotation {
                period: Duration::from_millis(1_800),
            },
            emphasis: StatusIndicatorEmphasis::FullAccent,
        },
        Playback::Stopped => StatusIndicator {
            label: "IDLE",
            symbol: StatusIndicatorSymbol::Idle,
            motion: StatusIndicatorMotion::Static,
            emphasis: StatusIndicatorEmphasis::MutedAccent,
        },
    }
}

fn status_indicator_for_availability(availability: RoonAvailability) -> StatusIndicator {
    let (label, symbol) = match availability {
        RoonAvailability::AuthorizationRequired => (
            "AUTHORIZATION REQUIRED",
            StatusIndicatorSymbol::AuthorizationRequired,
        ),
        RoonAvailability::Disconnected => ("DISCONNECTED", StatusIndicatorSymbol::Disconnected),
        RoonAvailability::OutputUnavailable => (
            "OUTPUT UNAVAILABLE",
            StatusIndicatorSymbol::OutputUnavailable,
        ),
        RoonAvailability::Available => {
            unreachable!("available snapshots use playback Status Indicator")
        }
    };
    StatusIndicator {
        label,
        symbol,
        motion: StatusIndicatorMotion::Static,
        emphasis: StatusIndicatorEmphasis::FullAccent,
    }
}

struct CachedProgressStrings {
    elapsed_seconds: Option<u64>,
    elapsed: String,
    remaining_seconds: Option<u64>,
    remaining: String,
}

thread_local! {
    static PROGRESS_STRINGS: std::cell::RefCell<CachedProgressStrings> =
        const {
            std::cell::RefCell::new(CachedProgressStrings {
                elapsed_seconds: None,
                elapsed: String::new(),
                remaining_seconds: None,
                remaining: String::new(),
            })
        };
}

fn presentation_progress(position_seconds: f64, duration_seconds: f64) -> PresentationProgress {
    use std::fmt::Write;

    let remaining = duration_seconds - position_seconds;
    let elapsed_seconds = position_seconds.round() as u64;
    let remaining_seconds = remaining.round() as u64;
    let (elapsed, remaining) = PROGRESS_STRINGS.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.elapsed_seconds != Some(elapsed_seconds) {
            cache.elapsed_seconds = Some(elapsed_seconds);
            cache.elapsed.clear();
            let _ = write!(
                cache.elapsed,
                "{}:{:02}",
                elapsed_seconds / 60,
                elapsed_seconds % 60
            );
        }
        if cache.remaining_seconds != Some(remaining_seconds) {
            cache.remaining_seconds = Some(remaining_seconds);
            cache.remaining.clear();
            let _ = write!(
                cache.remaining,
                "−{}:{:02}",
                remaining_seconds / 60,
                remaining_seconds % 60
            );
        }
        (cache.elapsed.clone(), cache.remaining.clone())
    });

    PresentationProgress {
        fraction: position_seconds / duration_seconds,
        elapsed,
        remaining,
    }
}

fn is_blank_cue(cue: &LyricCue) -> bool {
    cue.text.trim().is_empty()
}

fn first_nonblank_cue_index(lyrics: &SynchronizedLyrics) -> Option<usize> {
    lyrics.cues.iter().position(|cue| !is_blank_cue(cue))
}

fn display_lyric_cues(lyrics: &SynchronizedLyrics) -> Vec<&LyricCue> {
    let mut display = Vec::with_capacity(lyrics.cues.len());
    let mut index = 0;
    let mut seen_nonblank = false;
    while index < lyrics.cues.len() {
        if !is_blank_cue(&lyrics.cues[index]) {
            display.push(&lyrics.cues[index]);
            seen_nonblank = true;
            index += 1;
            continue;
        }
        let run_end = lyrics.cues[index..]
            .iter()
            .position(|cue| !is_blank_cue(cue))
            .map_or(lyrics.cues.len(), |offset| index + offset);
        let keep_run = match lyrics.cues.get(run_end) {
            Some(next_nonblank) if seen_nonblank => {
                next_nonblank.at_seconds - lyrics.cues[index].at_seconds
                    >= MIN_INTERIOR_BLANK_CUE_SECONDS
            }
            _ => true,
        };
        if keep_run {
            display.extend(&lyrics.cues[index..run_end]);
        }
        index = run_end;
    }
    display
}

fn lyric_information(
    lyrics: Option<&crate::LyricState>,
    position_seconds: Option<f64>,
) -> LyricInformation {
    let timed = match lyrics {
        Some(crate::LyricState::Timed(timed)) => timed,
        Some(crate::LyricState::Absent) => return LyricInformation::Known,
        Some(crate::LyricState::Pending) | None => return LyricInformation::Pending,
    };
    let Some((position, first_index)) = position_seconds.zip(first_nonblank_cue_index(timed))
    else {
        return LyricInformation::Known;
    };
    let first = timed.cues[first_index].at_seconds;
    if position + LYRIC_ENTRY_LEAD_SECONDS >= first {
        LyricInformation::Known
    } else if position + LYRIC_SHORT_OPENING_SECONDS >= first {
        LyricInformation::ShortOpening
    } else {
        LyricInformation::LongOpening
    }
}

fn lyric_presentation(
    lyrics: &SynchronizedLyrics,
    position_seconds: f64,
    cached: Option<&CachedLyricTimeline>,
) -> Option<LyricPresentation> {
    let cues = display_lyric_cues(lyrics);
    let first_index = cues.iter().position(|cue| !is_blank_cue(cue))?;
    let first = cues[first_index];
    let last = cues.last()?;
    if (position_seconds + LYRIC_ENTRY_LEAD_SECONDS < first.at_seconds
        && !cached.is_some_and(|timeline| timeline.retain_preparation))
        || position_seconds > last.at_seconds + LYRIC_FINAL_HOLD_SECONDS
    {
        return None;
    }
    let preparing = position_seconds < first.at_seconds;
    let current_index = if preparing {
        first_index
    } else {
        cues.iter()
            .rposition(|cue| cue.at_seconds <= position_seconds)?
    };
    let target_index = if preparing {
        first_index
    } else {
        current_index + 1
    };
    let handoff = cues.get(target_index).and_then(|target| {
        // Preserve the existing visual pace: the former 620/440 ms motions
        // reached their visible endpoints at 78% of their nominal durations.
        let lead = if is_blank_cue(target) { 0.3432 } else { 0.4836 };
        let start = (target.at_seconds - lead).max(if preparing {
            0.0
        } else {
            cues[current_index].at_seconds
        });
        (position_seconds > start && position_seconds < target.at_seconds).then(|| LyricHandoff {
            target_index,
            elapsed: Duration::from_secs_f64(position_seconds - start),
            duration: Duration::from_secs_f64(target.at_seconds - start),
        })
    });
    let (timeline_signature, timeline) = match cached {
        Some(cached) => (cached.signature, Arc::clone(&cached.timeline)),
        None => (
            lyric_timeline_signature(&cues),
            cues.iter().map(|cue| cue.text.clone()).collect(),
        ),
    };
    Some(LyricPresentation {
        timeline_signature,
        timeline,
        current_index,
        preparing,
        handoff,
    })
}

fn lyric_timeline_signature(cues: &[&LyricCue]) -> u64 {
    let mut hasher = DefaultHasher::new();
    cues.len().hash(&mut hasher);
    for cue in cues {
        cue.at_seconds.to_bits().hash(&mut hasher);
        cue.text.hash(&mut hasher);
    }
    hasher.finish()
}

fn format_duration(seconds: f64) -> String {
    let total_seconds = seconds.round() as u64;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}
