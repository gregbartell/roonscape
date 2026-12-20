use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;

use roonscape_renderer::{LyricHandoff, LyricInformation, LyricPresentation};

const COMPOSITION_TRANSITION_DURATION: Duration = Duration::from_millis(580);
const LYRIC_DISCOVERY_GRACE: Duration = Duration::from_secs(3);
// Roon timing is stamped on receipt, so a refreshed anchor can differ from
// local projection without a user seek. Small same-cue seeks are inherently
// indistinguishable from those corrections; preserve the lift within this
// half-second tolerance rather than cut it on ordinary timing jitter.
const SEEK_DISCONTINUITY_SECONDS: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LyricMotionCause {
    Settled,
    NaturalCueHandoff,
    BlankCueEntry,
    BlankCueExit,
    BlankCueContinuation,
    SkippedCueDestination,
    ExternalSeek,
    TimelineRevision,
    CompositionEntry,
    CompositionExit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LyricColorRole {
    Earlier,
    Focal,
    Upcoming,
}

impl LyricColorRole {
    fn weights(self) -> [f64; 3] {
        match self {
            Self::Earlier => [1.0, 0.0, 0.0],
            Self::Focal => [0.0, 1.0, 0.0],
            Self::Upcoming => [0.0, 0.0, 1.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LyricCueFrame {
    pub role: LyricColorRole,
    pub index: i64,
    pub extent: f64,
    pub text: String,
    pub emphasis: f64,
    pub opacity: f64,
    pub color_weights: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LyricFrame {
    pub composition_progress: f64,
    pub cause: LyricMotionCause,
    pub cues: Vec<LyricCueFrame>,
    pub anchors: Vec<(i64, f64)>,
    pub cue_motion_active: bool,
    pub composition_motion_active: bool,
}

#[derive(Clone, Debug)]
struct ScalarMotion {
    from: f64,
    target: f64,
    started_at: Option<Duration>,
}

impl ScalarMotion {
    fn settled(value: f64) -> Self {
        Self {
            from: value,
            target: value,
            started_at: None,
        }
    }

    fn value_at(&self, now: Duration) -> f64 {
        let Some(started_at) = self.started_at else {
            return self.target;
        };
        let progress = linear_progress(now, started_at, COMPOSITION_TRANSITION_DURATION);
        mix(self.from, self.target, progress)
    }

    fn is_active_at(&self, now: Duration) -> bool {
        self.started_at.is_some_and(|started_at| {
            now.saturating_sub(started_at) < COMPOSITION_TRANSITION_DURATION
        })
    }

    fn retarget(&mut self, target: f64, now: Duration, animate: bool) {
        let current = self.value_at(now);
        if !animate || approximately_equal(current, target) {
            *self = Self::settled(target);
            return;
        }
        self.from = current;
        self.target = target;
        self.started_at = Some(now);
    }
}

#[derive(Clone, Debug)]
struct MergedCue {
    role: LyricColorRole,
    index: i64,
    is_blank: bool,
    text: String,
    from_emphasis: f64,
    to_emphasis: f64,
    from_opacity: f64,
    to_opacity: f64,
    from_extent: f64,
    to_extent: f64,
    from_color_weights: [f64; 3],
    to_color_weights: [f64; 3],
}

#[derive(Clone, Debug)]
struct CueMotion {
    id: u64,
    source: LyricPresentation,
    target: LyricPresentation,
    source_anchor: i64,
    target_anchor: i64,
    cause: LyricMotionCause,
    merged: Vec<MergedCue>,
    elapsed: Duration,
    duration: Duration,
}

impl CueMotion {
    fn from_presentation(id: u64, lyrics: &LyricPresentation) -> Option<Self> {
        let handoff = lyrics.handoff.as_ref()?;
        let mut source = lyrics.clone();
        source.handoff = None;
        let mut target = source.clone();
        target.current_index = handoff.target_index;
        target.preparing = false;
        let source_anchor = anchor_index(&source);
        let target_anchor = anchor_index(&target);
        // Consecutive blanks share one anchor and require no visible handoff.
        if source_anchor == target_anchor && !source.preparing {
            return None;
        }
        let cause = cue_change_cause(&source, &target);
        let source_cues = stable_cues(Some(&source));
        let target_cues = stable_cues(Some(&target));
        let merged = merge_cues(&source_cues, &target_cues);
        Some(Self {
            id,
            source,
            target,
            source_anchor,
            target_anchor,
            cause,
            merged,
            elapsed: handoff.elapsed,
            duration: handoff.duration,
        })
    }

    fn matches_presentation(&self, lyrics: &LyricPresentation, handoff: &LyricHandoff) -> bool {
        self.target.current_index == handoff.target_index && same_lyric_base(&self.source, lyrics)
    }

    fn progress(&self) -> f64 {
        smoothstep(self.elapsed.as_secs_f64() / self.duration.as_secs_f64())
    }
}

#[derive(Clone, Debug)]
enum CachedFrameSource {
    Unset,
    Empty,
    Stable {
        timeline_signature: u64,
        timeline: Arc<[String]>,
        current_index: usize,
        preparing: bool,
    },
    Motion {
        id: u64,
    },
}

fn empty_lyric_frame() -> LyricFrame {
    LyricFrame {
        composition_progress: 0.0,
        cause: LyricMotionCause::Settled,
        cues: Vec::new(),
        anchors: Vec::new(),
        cue_motion_active: false,
        composition_motion_active: false,
    }
}

fn same_lyric_base(a: &LyricPresentation, b: &LyricPresentation) -> bool {
    a.timeline_signature == b.timeline_signature
        && a.current_index == b.current_index
        && a.preparing == b.preparing
        && (Arc::ptr_eq(&a.timeline, &b.timeline) || a.timeline == b.timeline)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LyricHold {
    Discovery { started_at: Duration },
    ShortOpening,
}

pub(crate) struct LyricMotion {
    revision: u64,
    semantic: Option<LyricPresentation>,
    displayed: Option<LyricPresentation>,
    cause: LyricMotionCause,
    cue_motion: Option<CueMotion>,
    next_motion_id: u64,
    composition: ScalarMotion,
    playback_sample: Option<PlaybackSample>,
    timing_discontinuity: bool,
    hold: Option<LyricHold>,
    pub(crate) discovery_expiry_deferred: bool,
    cached_frame: LyricFrame,
    cached_source: CachedFrameSource,
    cached_has_visible_cue: bool,
}

struct PlaybackSample {
    revision: u64,
    position_seconds: Option<f64>,
    advancing: bool,
    observed_at: Duration,
}

impl LyricMotion {
    pub(crate) fn new(revision: u64, lyrics: Option<&LyricPresentation>) -> Self {
        let mut next_motion_id = 1;
        let cue_motion = lyrics.and_then(|lyrics| {
            let id = next_motion_id;
            next_motion_id += 1;
            CueMotion::from_presentation(id, lyrics)
        });
        Self {
            revision,
            semantic: lyrics.cloned().map(|mut lyrics| {
                lyrics.handoff = None;
                lyrics
            }),
            displayed: lyrics.cloned(),
            cause: LyricMotionCause::Settled,
            cue_motion,
            next_motion_id,
            composition: ScalarMotion::settled(f64::from(lyrics.is_some())),
            playback_sample: None,
            timing_discontinuity: false,
            hold: None,
            discovery_expiry_deferred: false,
            cached_frame: empty_lyric_frame(),
            cached_source: CachedFrameSource::Unset,
            cached_has_visible_cue: false,
        }
    }

    pub(crate) fn inherit_composition(&self, displayed_at: Duration, now: Duration) -> Self {
        let mut incoming = Self::new(0, None);
        incoming.composition = self.composition.clone();
        // Continue from the last painted sample, preserving the remaining
        // movement instead of advancing unseen during replacement construction.
        if let Some(started_at) = incoming.composition.started_at.as_mut() {
            *started_at += now.saturating_sub(displayed_at);
        }
        incoming.start_discovery(now);
        incoming
    }

    pub(crate) fn timeline_signature(&self) -> Option<u64> {
        self.semantic
            .as_ref()
            .map(|lyrics| lyrics.timeline_signature)
    }

    pub(crate) fn start_discovery(&mut self, now: Duration) {
        self.hold = Some(LyricHold::Discovery { started_at: now });
    }

    pub(crate) fn await_discovery(&mut self, now: Duration) {
        if !matches!(self.hold, Some(LyricHold::Discovery { .. })) {
            self.hold = Some(LyricHold::Discovery { started_at: now });
        }
    }

    pub(crate) fn retaining_reel(&self) -> bool {
        matches!(self.hold, Some(LyricHold::Discovery { .. })) && self.semantic.is_some()
    }

    pub(crate) fn discovery_deadline(&self) -> Option<Duration> {
        if self.discovery_expiry_deferred
            || (self.semantic.is_none() && self.composition.target == 0.0)
        {
            return None;
        }
        match self.hold {
            Some(LyricHold::Discovery { started_at }) => Some(started_at + LYRIC_DISCOVERY_GRACE),
            Some(LyricHold::ShortOpening) | None => None,
        }
    }

    fn retained_hold(
        &self,
        hold: LyricHold,
        information: LyricInformation,
        now: Duration,
    ) -> Option<LyricHold> {
        match hold {
            LyricHold::Discovery { started_at } => {
                if information.is_short_opening()
                    && self.semantic.is_none()
                    && self.composition.target > 0.0
                {
                    Some(LyricHold::ShortOpening)
                } else if !information.is_known()
                    && (self.discovery_expiry_deferred
                        || now.saturating_sub(started_at) < LYRIC_DISCOVERY_GRACE)
                {
                    Some(hold)
                } else {
                    None
                }
            }
            LyricHold::ShortOpening => information.is_short_opening().then_some(hold),
        }
    }

    pub(crate) fn update_with_information(
        &mut self,
        revision: u64,
        lyrics: Option<&LyricPresentation>,
        information: LyricInformation,
        now: Duration,
        animations_enabled: bool,
    ) {
        if let Some(hold) = self.hold {
            if lyrics.is_none()
                && let Some(next_hold) = self.retained_hold(hold, information, now)
            {
                self.hold = Some(next_hold);
                if !animations_enabled {
                    self.composition = ScalarMotion::settled(self.composition.target);
                }
                return;
            }
            self.hold = None;
            let target = f64::from(lyrics.is_some());
            if self.composition.target != target {
                self.composition.retarget(target, now, animations_enabled);
            }
        }
        self.update(revision, lyrics, now, animations_enabled);
        // Returning to the opening gap is never a natural end-of-reel exit,
        // even when the seek is smaller than the playback jitter tolerance.
        if lyrics.is_none() && information.is_before_preparation() {
            self.displayed = None;
        }
    }

    pub(crate) fn observe_playback(
        &mut self,
        revision: u64,
        position_seconds: Option<f64>,
        advancing: bool,
        now: Duration,
    ) {
        if matches!(self.hold, Some(LyricHold::Discovery { .. }))
            && advancing
            && let Some(previous) = &self.playback_sample
            && previous.advancing
            && let Some(motion) = &mut self.cue_motion
        {
            motion.elapsed += now.saturating_sub(previous.observed_at);
            if motion.elapsed >= motion.duration {
                self.displayed = self.cue_motion.take().map(|motion| motion.target);
            }
        }
        self.timing_discontinuity = self.playback_sample.as_ref().is_some_and(|previous| {
            if previous.revision == revision || (previous.advancing && !advancing) {
                // A pause may stop the playback clock between ticks. Subsequent
                // paused seeks remain discontinuities.
                return false;
            }
            previous
                .position_seconds
                .zip(position_seconds)
                .is_some_and(|(before, after)| {
                    let elapsed = if previous.advancing {
                        now.saturating_sub(previous.observed_at).as_secs_f64()
                    } else {
                        0.0
                    };
                    (after - (before + elapsed)).abs() > SEEK_DISCONTINUITY_SECONDS
                })
        });
        self.playback_sample = Some(PlaybackSample {
            revision,
            position_seconds,
            advancing,
            observed_at: now,
        });
    }

    fn sync_cue_motion(&mut self, lyrics: Option<&LyricPresentation>, animations_enabled: bool) {
        let Some(incoming) = lyrics.filter(|_| animations_enabled) else {
            self.cue_motion = None;
            return;
        };
        let Some(handoff) = incoming.handoff.as_ref() else {
            self.cue_motion = None;
            return;
        };
        if let Some(existing) = &mut self.cue_motion
            && existing.matches_presentation(incoming, handoff)
        {
            existing.elapsed = handoff.elapsed;
            existing.duration = handoff.duration;
            return;
        }
        let id = self.next_motion_id;
        self.next_motion_id += 1;
        self.cue_motion = CueMotion::from_presentation(id, incoming);
    }

    pub(crate) fn update(
        &mut self,
        revision: u64,
        lyrics: Option<&LyricPresentation>,
        now: Duration,
        animations_enabled: bool,
    ) {
        let revision_changed = revision != self.revision;
        let external_seek = revision_changed && self.timing_discontinuity;
        if !external_seek {
            match (self.semantic.as_ref(), lyrics) {
                (None, None) => {
                    self.revision = revision;
                    self.cue_motion = None;
                    if !animations_enabled {
                        self.composition = ScalarMotion::settled(0.0);
                    }
                    return;
                }
                (Some(semantic), Some(incoming))
                    if same_lyric_base(semantic, incoming)
                        && self
                            .displayed
                            .as_ref()
                            .is_some_and(|displayed| same_lyric_base(displayed, incoming)) =>
                {
                    self.revision = revision;
                    self.sync_cue_motion(Some(incoming), animations_enabled);
                    if animations_enabled {
                        if let Some(motion) = &self.cue_motion {
                            self.cause = motion.cause;
                        }
                    } else {
                        self.composition = ScalarMotion::settled(1.0);
                    }
                    return;
                }
                _ => {}
            }
        }
        let mut next = lyrics.cloned();
        self.sync_cue_motion(lyrics, animations_enabled);
        if let Some(next) = &mut next {
            next.handoff = None;
        }
        self.revision = revision;
        let timeline_changed = self
            .semantic
            .as_ref()
            .zip(next.as_ref())
            .is_some_and(|(source, target)| source.timeline_signature != target.timeline_signature);
        let presence_changed = self.semantic.is_some() != next.is_some();
        if presence_changed {
            let target = f64::from(next.is_some());
            if !animations_enabled || self.composition.target != target {
                self.composition.retarget(target, now, animations_enabled);
            }
            // Continuous exits retain the old reel for its downward travel.
            if next.is_some() || external_seek || !animations_enabled {
                self.displayed.clone_from(&next);
            }
            self.cause = if next.is_some() {
                LyricMotionCause::CompositionEntry
            } else {
                LyricMotionCause::CompositionExit
            };
        } else if timeline_changed {
            self.displayed.clone_from(&next);
            self.cause = LyricMotionCause::TimelineRevision;
        } else if external_seek {
            self.displayed.clone_from(&next);
            self.cause = LyricMotionCause::ExternalSeek;
        } else {
            if let Some(motion) = &self.cue_motion {
                self.cause = motion.cause;
            } else if let Some((source, target)) = self.semantic.as_ref().zip(next.as_ref())
                && !same_lyric_base(source, target)
            {
                self.cause = cue_change_cause(source, target);
            }
            if next.is_some() {
                self.displayed.clone_from(&next);
            }
        }
        self.semantic = next;
        if !animations_enabled {
            self.composition = ScalarMotion::settled(f64::from(self.semantic.is_some()));
        }
    }

    pub(crate) fn prepare_frame(&mut self, now: Duration) -> f64 {
        let composition_progress = self.composition.value_at(now);
        let composition_motion_active = self.composition.is_active_at(now);
        self.cached_frame.composition_progress = composition_progress;
        self.cached_frame.cause = self.cause;
        self.cached_frame.composition_motion_active = composition_motion_active;
        if let Some(motion) = &self.cue_motion {
            self.cached_frame.cue_motion_active = true;
            let progress = motion.progress();
            let same_motion =
                matches!(self.cached_source, CachedFrameSource::Motion { id } if id == motion.id);
            if same_motion && self.cached_frame.cues.len() == motion.merged.len() {
                let mut has_visible = false;
                for (cue, entry) in self.cached_frame.cues.iter_mut().zip(&motion.merged) {
                    apply_merged_cue(cue, entry, progress);
                    if !entry.is_blank && cue.opacity > 0.0 {
                        has_visible = true;
                    }
                }
                self.cached_has_visible_cue = has_visible;
            } else {
                self.cached_frame.cues.clear();
                self.cached_frame.cues.reserve(motion.merged.len());
                let mut has_visible = false;
                for entry in &motion.merged {
                    let cue = materialize_merged_cue(entry, progress);
                    if !entry.is_blank && cue.opacity > 0.0 {
                        has_visible = true;
                    }
                    self.cached_frame.cues.push(cue);
                }
                self.cached_has_visible_cue = has_visible;
                self.cached_source = CachedFrameSource::Motion { id: motion.id };
            }
            self.cached_frame.anchors.clear();
            self.cached_frame
                .anchors
                .push((motion.source_anchor, 1.0 - progress));
            self.cached_frame
                .anchors
                .push((motion.target_anchor, progress));
        } else {
            self.cached_frame.cue_motion_active = false;
            match self.displayed.as_ref() {
                None => {
                    if !matches!(self.cached_source, CachedFrameSource::Empty) {
                        self.cached_frame.cues.clear();
                        self.cached_frame.anchors.clear();
                        self.cached_has_visible_cue = false;
                        self.cached_source = CachedFrameSource::Empty;
                    }
                }
                Some(lyrics) => {
                    let matches_cache = matches!(
                        &self.cached_source,
                        CachedFrameSource::Stable {
                            timeline_signature,
                            timeline,
                            current_index,
                            preparing,
                        } if *timeline_signature == lyrics.timeline_signature
                            && *current_index == lyrics.current_index
                            && *preparing == lyrics.preparing
                            && Arc::ptr_eq(timeline, &lyrics.timeline)
                    );
                    if !matches_cache {
                        self.cached_frame.cues = stable_cues(Some(lyrics));
                        self.cached_frame.anchors.clear();
                        self.cached_frame.anchors.push((anchor_index(lyrics), 1.0));
                        self.cached_has_visible_cue = self
                            .cached_frame
                            .cues
                            .iter()
                            .any(|cue| !cue.text.trim().is_empty() && cue.opacity > 0.0);
                        self.cached_source = CachedFrameSource::Stable {
                            timeline_signature: lyrics.timeline_signature,
                            timeline: Arc::clone(&lyrics.timeline),
                            current_index: lyrics.current_index,
                            preparing: lyrics.preparing,
                        };
                    }
                }
            }
        }
        composition_progress
    }

    pub(crate) fn cached_frame(&self) -> &LyricFrame {
        &self.cached_frame
    }

    pub(crate) fn cached_has_visible_cue(&self) -> bool {
        self.cached_has_visible_cue
    }

    pub(crate) fn frame_at(&self, now: Duration) -> LyricFrame {
        let cue_motion_active = self.cue_motion.is_some();
        let (cues, anchors) = match self.cue_motion.as_ref() {
            Some(motion) => cue_motion_frame(motion),
            None => (
                stable_cues(self.displayed.as_ref()),
                self.displayed
                    .as_ref()
                    .map(|lyrics| vec![(anchor_index(lyrics), 1.0)])
                    .unwrap_or_default(),
            ),
        };
        LyricFrame {
            composition_progress: self.composition.value_at(now),
            cause: self.cause,
            cues,
            anchors,
            cue_motion_active,
            composition_motion_active: self.composition.is_active_at(now),
        }
    }

    pub(crate) fn is_active_at(&self, now: Duration) -> bool {
        self.composition.is_active_at(now)
            || (self.cue_motion.is_some()
                && self
                    .playback_sample
                    .as_ref()
                    .is_some_and(|sample| sample.advancing))
    }
}

// A blank run shares its first entry's identity, including on direct seeks.
// Preparation uses the position immediately before the first nonblank cue.
fn anchor_index(lyrics: &LyricPresentation) -> i64 {
    if lyrics.preparing {
        lyrics.current_index as i64 - 1
    } else if lyrics.current().trim().is_empty() {
        lyrics.previous_index().map_or(0, |index| index + 1) as i64
    } else {
        lyrics.current_index as i64
    }
}

fn cue_change_cause(source: &LyricPresentation, target: &LyricPresentation) -> LyricMotionCause {
    let source_is_blank = source.current().trim().is_empty();
    let target_is_blank = target.current().trim().is_empty();
    let adjacent = target.current_index == source.current_index.saturating_add(1)
        || (source.preparing && target.current_index == source.current_index)
        || (!target_is_blank && target.previous_index() == Some(source.current_index))
        || (source_is_blank
            && !target_is_blank
            && target.current_index >= source.current_index
            && target
                .previous_index()
                .is_none_or(|index| index < source.current_index));
    if !adjacent {
        LyricMotionCause::SkippedCueDestination
    } else if source_is_blank && target_is_blank {
        LyricMotionCause::BlankCueContinuation
    } else if target_is_blank {
        LyricMotionCause::BlankCueEntry
    } else if source_is_blank {
        LyricMotionCause::BlankCueExit
    } else {
        LyricMotionCause::NaturalCueHandoff
    }
}

fn merge_cues(source: &[LyricCueFrame], target: &[LyricCueFrame]) -> Vec<MergedCue> {
    let mut merged = Vec::with_capacity(source.len().max(target.len()) + 1);
    let (mut i, mut j) = (0, 0);
    while i < source.len() || j < target.len() {
        let (before, after) = match (source.get(i), target.get(j)) {
            (Some(s), Some(t)) => match s.index.cmp(&t.index) {
                Ordering::Less => {
                    i += 1;
                    (Some(s), None)
                }
                Ordering::Greater => {
                    j += 1;
                    (None, Some(t))
                }
                Ordering::Equal => {
                    i += 1;
                    j += 1;
                    (Some(s), Some(t))
                }
            },
            (Some(s), None) => {
                i += 1;
                (Some(s), None)
            }
            (None, Some(t)) => {
                j += 1;
                (None, Some(t))
            }
            (None, None) => break,
        };
        let base = after.or(before).unwrap();
        let is_blank = base.text.trim().is_empty();
        merged.push(MergedCue {
            role: base.role,
            index: base.index,
            is_blank,
            text: base.text.clone(),
            from_emphasis: before.map_or(0.0, |cue| cue.emphasis),
            to_emphasis: after.map_or(0.0, |cue| cue.emphasis),
            from_opacity: before.map_or(0.0, |cue| cue.opacity),
            to_opacity: after.map_or(0.0, |cue| cue.opacity),
            // Timed blank rows keep their extent in both endpoints. Only the
            // synthetic preparation anchor yields its space as lyrics begin.
            from_extent: if is_blank {
                before.map_or(0.0, |cue| cue.extent)
            } else {
                1.0
            },
            to_extent: if is_blank {
                after.map_or(0.0, |cue| cue.extent)
            } else {
                1.0
            },
            from_color_weights: before.map_or(base.color_weights, |cue| cue.color_weights),
            to_color_weights: after.map_or(base.color_weights, |cue| cue.color_weights),
        });
    }
    merged
}

fn apply_merged_cue(cue: &mut LyricCueFrame, entry: &MergedCue, progress: f64) {
    cue.emphasis = mix(entry.from_emphasis, entry.to_emphasis, progress);
    cue.opacity = mix(entry.from_opacity, entry.to_opacity, progress);
    cue.extent = if entry.is_blank {
        mix(entry.from_extent, entry.to_extent, progress)
    } else {
        1.0
    };
    cue.color_weights = std::array::from_fn(|index| {
        mix(
            entry.from_color_weights[index],
            entry.to_color_weights[index],
            progress,
        )
    });
}

fn materialize_merged_cue(entry: &MergedCue, progress: f64) -> LyricCueFrame {
    let mut cue = LyricCueFrame {
        role: entry.role,
        index: entry.index,
        extent: 1.0,
        text: entry.text.clone(),
        emphasis: 0.0,
        opacity: 0.0,
        color_weights: entry.to_color_weights,
    };
    apply_merged_cue(&mut cue, entry, progress);
    cue
}

fn cue_motion_frame(motion: &CueMotion) -> (Vec<LyricCueFrame>, Vec<(i64, f64)>) {
    let progress = motion.progress();
    let cues = motion
        .merged
        .iter()
        .map(|entry| materialize_merged_cue(entry, progress))
        .collect();
    let anchors = vec![
        (motion.source_anchor, 1.0 - progress),
        (motion.target_anchor, progress),
    ];
    (cues, anchors)
}

fn stable_cues(lyrics: Option<&LyricPresentation>) -> Vec<LyricCueFrame> {
    let Some(lyrics) = lyrics else {
        return Vec::new();
    };
    let anchor = anchor_index(lyrics);
    let mut cues = Vec::new();
    let mut previous_was_blank = true;
    for (index, text) in lyrics.timeline.iter().enumerate() {
        let index = index as i64;
        let blank = text.trim().is_empty();
        let skip = blank && previous_was_blank;
        previous_was_blank = blank;
        // Ignore leading blanks and retain just the first row of each run.
        if skip {
            continue;
        }
        let role = if index < anchor {
            LyricColorRole::Earlier
        } else if index == anchor {
            LyricColorRole::Focal
        } else {
            LyricColorRole::Upcoming
        };
        cues.push(LyricCueFrame {
            role,
            index,
            text: if blank { String::new() } else { text.clone() },
            emphasis: f64::from(index == anchor),
            opacity: f64::from(!blank),
            extent: 1.0,
            color_weights: role.weights(),
        });
    }
    if lyrics.preparing {
        cues.push(LyricCueFrame {
            role: LyricColorRole::Focal,
            index: anchor,
            text: String::new(),
            emphasis: 1.0,
            opacity: 0.0,
            extent: 1.0,
            color_weights: LyricColorRole::Focal.weights(),
        });
    }
    cues.sort_by_key(|cue| cue.index);
    cues
}

fn linear_progress(now: Duration, started_at: Duration, duration: Duration) -> f64 {
    if duration.is_zero() {
        return 1.0;
    }
    let linear = now.saturating_sub(started_at).as_secs_f64() / duration.as_secs_f64();
    linear.clamp(0.0, 1.0)
}

fn smoothstep(value: f64) -> f64 {
    value * value * (3.0 - 2.0 * value)
}

fn mix(from: f64, to: f64, progress: f64) -> f64 {
    from + (to - from) * progress
}

fn approximately_equal(left: f64, right: f64) -> bool {
    (left - right).abs() <= f64::EPSILON
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lyrics(
        current_index: usize,
        previous: Option<&str>,
        current: &str,
        next: Option<&str>,
    ) -> LyricPresentation {
        lyrics_on_timeline(1, current_index, previous, current, next)
    }

    fn lyrics_on_timeline(
        timeline_signature: u64,
        current_index: usize,
        previous: Option<&str>,
        current: &str,
        next: Option<&str>,
    ) -> LyricPresentation {
        LyricPresentation {
            timeline_signature,
            timeline: (0..current_index)
                .map(|index| {
                    if index + 1 == current_index {
                        previous.unwrap_or("").to_owned()
                    } else {
                        String::new()
                    }
                })
                .chain(std::iter::once(current.to_owned()))
                .chain(next.map(str::to_owned))
                .collect(),
            current_index,
            preparing: false,
            handoff: None,
        }
    }

    fn timed_lyrics(position: f64, cues: &[(f64, &str)]) -> LyricPresentation {
        *timed_presentation(position, cues).lyrics.unwrap()
    }

    fn timed_presentation(
        position: f64,
        cues: &[(f64, &str)],
    ) -> roonscape_renderer::NowPlayingPresentation {
        use roonscape_renderer::{
            LyricCue, Presentation, SynchronizedLyrics, parse_snapshot, presentation_from_snapshot,
        };
        let mut snapshot =
            parse_snapshot(include_str!("../../shared/fixtures/paused.json")).unwrap();
        snapshot
            .timing
            .as_mut()
            .unwrap()
            .position
            .as_mut()
            .unwrap()
            .seconds = position;
        snapshot.lyrics = Some(roonscape_renderer::LyricState::Timed(SynchronizedLyrics {
            cues: cues
                .iter()
                .map(|(at, text)| LyricCue {
                    at_seconds: *at,
                    text: (*text).to_owned(),
                })
                .collect(),
        }));
        let Presentation::NowPlaying(value) = presentation_from_snapshot(&snapshot).unwrap() else {
            panic!("expected Now Playing")
        };
        value
    }

    #[test]
    fn incoming_cue_rises_before_its_timestamp_and_is_fully_emphasized_on_time() {
        let cues = [(170.0, "First"), (180.0, "Second")];
        let before = timed_lyrics(179.5, &cues);
        let mut motion = LyricMotion::new(1, Some(&before));
        let approaching = timed_lyrics(179.75, &cues);
        motion.update(1, Some(&approaching), Duration::ZERO, true);
        let frame = motion.frame_at(Duration::ZERO);
        let incoming = frame.cues.iter().find(|cue| cue.text == "Second").unwrap();
        assert!(incoming.emphasis > 0.0 && incoming.emphasis < 1.0);
        let on_time = timed_lyrics(180.0, &cues);
        motion.update(1, Some(&on_time), Duration::from_millis(250), true);
        let frame = motion.frame_at(Duration::from_millis(250));
        assert_eq!(
            frame
                .cues
                .iter()
                .find(|cue| cue.text == "Second")
                .unwrap()
                .emphasis,
            1.0
        );
        assert_eq!(frame.anchors, vec![(1, 1.0)]);
    }

    #[test]
    fn paused_handoff_freezes_and_resumes_from_playback_position() {
        let cues = [(170.0, "First"), (180.0, "Second")];
        let approach = timed_lyrics(179.75, &cues);
        let mut motion = LyricMotion::new(1, Some(&approach));
        motion.observe_playback(1, Some(179.75), false, Duration::ZERO);
        motion.update(1, Some(&approach), Duration::ZERO, true);
        let frozen = motion.frame_at(Duration::ZERO);
        assert!(frozen.cues[1].emphasis > 0.0 && frozen.cues[1].emphasis < 1.0);
        assert_eq!(frozen.cues, motion.frame_at(Duration::from_secs(5)).cues);
        assert!(!motion.is_active_at(Duration::from_secs(5)));
        motion.update(2, Some(&approach), Duration::from_secs(5), true);
        assert_eq!(frozen.cues, motion.frame_at(Duration::from_secs(5)).cues);
        let resumed = timed_lyrics(179.9, &cues);
        motion.observe_playback(3, Some(179.9), true, Duration::from_millis(5150));
        motion.update(3, Some(&resumed), Duration::from_millis(5150), true);
        assert!(
            motion.frame_at(Duration::from_millis(5150)).cues[1].emphasis > frozen.cues[1].emphasis
        );
    }

    #[test]
    fn close_cues_and_blanks_reach_each_endpoint_on_time() {
        let cues = [
            (170.0, "First"),
            (180.0, "Second"),
            (180.1, "Third"),
            (180.2, ""),
            (182.2, "Fourth"),
        ];
        let mut motion = LyricMotion::new(1, None);
        for (position, anchor) in [(180.0, 1), (180.1, 2), (180.2, 3), (182.2, 4)] {
            let value = timed_lyrics(position, &cues);
            motion.update(1, Some(&value), Duration::ZERO, true);
            let frame = motion.frame_at(Duration::ZERO);
            assert_eq!(frame.anchors, vec![(anchor, 1.0)], "at {position}");
            assert_eq!(
                frame
                    .cues
                    .iter()
                    .find(|cue| cue.index == anchor)
                    .unwrap()
                    .emphasis,
                1.0
            );
        }
        for (position, target) in [(180.05, 2), (180.15, 3)] {
            let value = timed_lyrics(position, &cues);
            motion.update(1, Some(&value), Duration::ZERO, true);
            let frame = motion.frame_at(Duration::ZERO);
            let emphasis = frame
                .cues
                .iter()
                .find(|cue| cue.index == target)
                .unwrap()
                .emphasis;
            assert!((emphasis - 0.5).abs() < 0.001, "at {position}: {emphasis}");
        }
        let exiting_blank = timed_lyrics(181.9582, &cues);
        motion.update(1, Some(&exiting_blank), Duration::ZERO, true);
        let frame = motion.frame_at(Duration::ZERO);
        assert_eq!(frame.cause, LyricMotionCause::BlankCueExit);
        let fourth = frame.cues.iter().find(|cue| cue.index == 4).unwrap();
        assert!((fourth.emphasis - 0.5).abs() < 0.001);
    }

    #[test]
    fn alternating_short_interior_blanks_lift_directly_between_nonblank_cues() {
        let cues = [
            (170.0, "First"),
            (172.85, ""),
            (173.0, "Second"),
            (175.95, ""),
            (176.0, "Third"),
        ];
        let initial = timed_lyrics(170.0, &cues);
        let mut motion = LyricMotion::new(1, Some(&initial));
        for position in [172.75, 172.85, 172.95] {
            let value = timed_lyrics(position, &cues);
            motion.update(1, Some(&value), Duration::ZERO, true);
            let frame = motion.frame_at(Duration::ZERO);
            assert_eq!(
                frame.cause,
                LyricMotionCause::NaturalCueHandoff,
                "at {position}"
            );
            assert!(
                frame.cues.iter().all(|cue| !cue.text.trim().is_empty()),
                "omitted short blank must not create an empty row at {position}"
            );
            assert_eq!(frame.cues.len(), 3);
            assert!(frame.cues[1].emphasis > 0.0 && frame.cues[1].emphasis < 1.0);
        }

        let sought_value = timed_lyrics(172.85, &cues);
        let mut sought = LyricMotion::new(1, Some(&initial));
        sought.observe_playback(1, Some(170.0), true, Duration::ZERO);
        sought.observe_playback(2, Some(172.85), true, Duration::from_secs(1));
        sought.update(2, Some(&sought_value), Duration::from_secs(1), true);
        let sought_frame = sought.frame_at(Duration::from_secs(1));
        assert_eq!(sought_frame.cause, LyricMotionCause::ExternalSeek);
        assert!(
            sought_frame
                .cues
                .iter()
                .all(|cue| !cue.text.trim().is_empty())
        );
        assert!(sought_frame.cue_motion_active);
        assert_eq!(sought_frame.cues[0].text, "First");
        assert_eq!(sought_frame.cues[1].text, "Second");
        assert!(sought_frame.cues[1].emphasis > 0.0 && sought_frame.cues[1].emphasis < 1.0);
    }

    #[test]
    fn consecutive_short_interior_blanks_follow_the_combined_two_second_threshold() {
        let omitted_cues = [
            (170.0, "First"),
            (180.0, ""),
            (180.5, " "),
            (181.99, "Second"),
        ];
        let omitted = timed_lyrics(180.5, &omitted_cues);
        let omitted_frame = LyricMotion::new(1, Some(&omitted)).frame_at(Duration::ZERO);
        assert!(
            omitted_frame
                .cues
                .iter()
                .all(|cue| !cue.text.trim().is_empty())
        );
        assert_eq!(omitted_frame.anchors, vec![(0, 1.0)]);

        let kept_cues = [
            (170.0, "First"),
            (180.0, ""),
            (180.5, " "),
            (182.0, "Second"),
        ];
        let kept = timed_lyrics(180.5, &kept_cues);
        let kept_frame = LyricMotion::new(1, Some(&kept)).frame_at(Duration::ZERO);
        assert_eq!(
            kept_frame
                .cues
                .iter()
                .filter(|cue| cue.text.trim().is_empty())
                .count(),
            1
        );
        assert_eq!(kept_frame.anchors, vec![(1, 1.0)]);
    }

    #[test]
    fn first_cue_and_blank_runs_keep_their_preparation_and_empty_anchors() {
        let cues = [
            (0.0, ""),
            (170.0, "First"),
            (180.0, ""),
            (180.1, " "),
            (190.0, "After"),
        ];
        let mut motion = LyricMotion::new(1, None);
        for (position, expected_anchor) in [(169.0, 0), (170.0, 1), (180.0, 2), (180.1, 2)] {
            let value = timed_lyrics(position, &cues);
            motion.update(1, Some(&value), Duration::ZERO, true);
            let frame = motion.frame_at(Duration::ZERO);
            assert_eq!(frame.anchors, vec![(expected_anchor, 1.0)]);
            assert_eq!(
                frame
                    .cues
                    .iter()
                    .filter(|cue| cue.text.trim().is_empty() && cue.index >= 1)
                    .count(),
                1
            );
        }
        let approaching = timed_lyrics(169.75, &cues);
        motion.update(1, Some(&approaching), Duration::ZERO, true);
        let frame = motion.frame_at(Duration::ZERO);
        assert!(
            frame
                .cues
                .iter()
                .find(|cue| cue.text == "First")
                .unwrap()
                .emphasis
                > 0.0
        );
        let preparation = frame.cues.iter().find(|cue| cue.index == 0).unwrap();
        assert!(preparation.extent > 0.0 && preparation.extent < 1.0);
    }

    #[test]
    fn seeks_and_late_lyrics_install_the_destination_phase_without_replaying_motion() {
        let cues = [(170.0, "First"), (180.0, "Second"), (190.0, "Third")];
        let first = timed_lyrics(170.0, &cues);
        let destination = timed_lyrics(189.75, &cues);
        let mut motion = LyricMotion::new(1, Some(&first));
        motion.observe_playback(1, Some(170.0), true, Duration::ZERO);
        motion.observe_playback(2, Some(189.75), false, Duration::from_secs(1));
        motion.update(2, Some(&destination), Duration::from_secs(1), true);
        let sought = motion.frame_at(Duration::from_secs(1));
        let late = LyricMotion::new(3, Some(&destination)).frame_at(Duration::ZERO);
        assert_eq!(sought.cues, late.cues);
        assert_eq!(sought.anchors, late.anchors);
        assert_eq!(sought.cues, motion.frame_at(Duration::from_secs(10)).cues);
        assert!(sought.cues[2].emphasis > 0.0 && sought.cues[2].emphasis < 1.0);
    }

    #[test]
    fn reduced_animation_keeps_the_current_cue_until_the_timestamp() {
        let cues = [(170.0, "First"), (180.0, "Second")];
        let approaching = timed_lyrics(179.75, &cues);
        let mut motion = LyricMotion::new(1, Some(&approaching));
        motion.update(1, Some(&approaching), Duration::ZERO, false);
        let frame = motion.frame_at(Duration::ZERO);
        assert_eq!(frame.anchors, vec![(0, 1.0)]);
        assert_eq!(frame.cues[0].emphasis, 1.0);
        assert_eq!(frame.cues[1].emphasis, 0.0);
    }

    #[test]
    fn multiline_repeated_cues_transfer_focus_without_fading_the_outgoing_cue() {
        let cues = [
            (170.0, "Again"),
            (180.0, "Again"),
            (190.0, "One\nTwo\nThree"),
        ];
        for position in [179.6, 179.75, 179.9, 189.75] {
            let value = timed_lyrics(position, &cues);
            let frame = LyricMotion::new(1, Some(&value)).frame_at(Duration::ZERO);
            assert_eq!(frame.cues.len(), 3);
            assert!(frame.cues.iter().all(|cue| cue.opacity == 1.0));
            let outgoing = &frame.cues[value.current_index];
            let incoming = &frame.cues[value.current_index + 1];
            assert!((outgoing.emphasis + incoming.emphasis - 1.0).abs() < 0.0001);
        }
    }

    #[test]
    fn opening_cues_use_only_the_time_available_since_track_start() {
        for (position, at, expected) in [(0.0, 0.0, 1.0), (0.05, 0.1, 0.5), (0.1, 0.1, 1.0)] {
            let value = timed_lyrics(position, &[(at, "Opening")]);
            let frame = LyricMotion::new(1, Some(&value)).frame_at(Duration::ZERO);
            let opening = frame.cues.iter().find(|cue| cue.text == "Opening").unwrap();
            assert!((opening.emphasis - expected).abs() < 0.0001);
        }
    }

    #[test]
    fn reel_keeps_context_and_timed_identity_during_a_tall_handoff() {
        let cues = [
            (150.0, "Earlier"),
            (160.0, "Again"),
            (170.0, "Short"),
            (180.0, "One\nTwo\nThree\nFour"),
            (190.0, "Again"),
            (200.0, "Later"),
        ];
        let mut motion = LyricMotion::new(1, None);
        for position in [179.5, 179.6, 179.75, 179.9, 180.0] {
            let value = timed_lyrics(position, &cues);
            motion.update(1, Some(&value), Duration::ZERO, true);
            let frame = motion.frame_at(Duration::ZERO);
            assert!(frame.cues.len() > 3);
            let outgoing = frame.cues.iter().find(|cue| cue.text == "Short").unwrap();
            assert_eq!(outgoing.opacity, 1.0, "outgoing must leave by geometry");
            assert_eq!(
                frame.cues.iter().filter(|cue| cue.text == "Again").count(),
                2
            );
        }
    }

    #[test]
    fn blank_cue_context_keeps_one_row_throughout_handoffs() {
        let mut presentation = LyricPresentation {
            timeline_signature: 1,
            timeline: ["Before", "", " \n ", "After", "", "Later"]
                .map(str::to_owned)
                .into(),
            current_index: 0,
            preparing: false,
            handoff: None,
        };
        let mut motion = LyricMotion::new(1, Some(&presentation));
        for current_index in 0..presentation.timeline.len() {
            presentation.current_index = current_index;
            let now = Duration::from_secs(current_index as u64);
            motion.update(1, Some(&presentation), now, true);
            for offset in [0, 100, 310, 620] {
                let frame = motion.frame_at(now + Duration::from_millis(offset));
                let blanks: Vec<_> = frame
                    .cues
                    .iter()
                    .filter(|cue| cue.text.trim().is_empty())
                    .map(|cue| (cue.index, cue.extent, cue.opacity))
                    .collect();
                assert_eq!(blanks, vec![(1, 1.0, 0.0), (4, 1.0, 0.0)]);
            }
            let direct = LyricMotion::new(2, Some(&presentation)).frame_at(now);
            assert_eq!(
                direct.cues,
                motion.frame_at(now + Duration::from_millis(620)).cues
            );
            assert_eq!(
                direct.anchors,
                vec![(
                    if current_index == 2 {
                        1
                    } else {
                        current_index as i64
                    },
                    1.0
                )]
            );
        }
    }

    #[test]
    fn reduced_animation_settles_inherited_geometry_and_expires_without_motion() {
        let cue = lyrics(0, None, "Outgoing", None);
        let mut source = LyricMotion::new(1, None);
        source.update(1, Some(&cue), Duration::ZERO, true);
        let replaced_at = Duration::from_millis(290);
        let mut incoming = source.inherit_composition(replaced_at, replaced_at);
        incoming.update_with_information(2, None, LyricInformation::Pending, replaced_at, false);
        assert_eq!(incoming.frame_at(replaced_at).composition_progress, 1.0);
        assert!(!incoming.frame_at(replaced_at).composition_motion_active);
        assert!(incoming.frame_at(replaced_at).cues.is_empty());
        let expiry = replaced_at + Duration::from_secs(3);
        incoming.update_with_information(3, None, LyricInformation::Pending, expiry, false);
        assert_eq!(incoming.frame_at(expiry).composition_progress, 0.0);
        assert!(!incoming.frame_at(expiry).composition_motion_active);
    }

    #[test]
    fn discovery_retargets_current_geometry_and_rapid_songs_get_new_deadlines() {
        let outgoing = lyrics(0, None, "Outgoing", None);
        let incoming = lyrics(0, None, "Incoming", None);
        let source = LyricMotion::new(1, Some(&outgoing));
        let mut motion = source.inherit_composition(Duration::ZERO, Duration::ZERO);
        // A known long instrumental opening exits before the grace expires.
        let discovered_at = Duration::from_secs(2);
        motion.update_with_information(2, None, LyricInformation::LongOpening, discovered_at, true);
        let interrupted_at = discovered_at + Duration::from_millis(290);
        assert_eq!(motion.frame_at(interrupted_at).composition_progress, 0.5);
        motion.update_with_information(
            3,
            Some(&incoming),
            LyricInformation::Known,
            interrupted_at,
            true,
        );
        assert_eq!(motion.frame_at(interrupted_at).composition_progress, 0.5);
        assert!(
            motion
                .frame_at(interrupted_at)
                .cues
                .iter()
                .all(|cue| cue.text == "Incoming")
        );
        let replaced_at = interrupted_at + Duration::from_millis(100);
        let before = motion.frame_at(replaced_at).composition_progress;
        let mut next_song = motion.inherit_composition(replaced_at, replaced_at);
        next_song.update_with_information(4, None, LyricInformation::Pending, replaced_at, true);
        assert_eq!(next_song.frame_at(replaced_at).composition_progress, before);
        assert!(next_song.frame_at(replaced_at).cues.is_empty());
        // Pauses and reported timing updates cannot end or refresh discovery.
        for millis in [2_500, 4_999, 5_100, 5_389] {
            let now = Duration::from_millis(millis);
            next_song.observe_playback(5, Some(0.0), false, now);
            next_song.update_with_information(5, None, LyricInformation::Pending, now, true);
            if millis > 4_000 {
                assert_eq!(next_song.frame_at(now).composition_progress, 1.0);
            }
        }
        let expiry = replaced_at + Duration::from_secs(3);
        next_song.update_with_information(6, None, LyricInformation::Pending, expiry, true);
        next_song.update_with_information(
            7,
            None,
            LyricInformation::Pending,
            expiry + Duration::from_millis(290),
            true,
        );
        assert_eq!(
            next_song
                .frame_at(expiry + Duration::from_millis(290))
                .composition_progress,
            0.5
        );
        assert_eq!(
            next_song
                .frame_at(expiry + Duration::from_millis(580))
                .composition_progress,
            0.0
        );
    }

    #[test]
    fn inherited_composition_keeps_moving_without_previous_song_cues() {
        let cue = lyrics(0, None, "Outgoing", None);
        for entering in [false, true] {
            let mut source = LyricMotion::new(1, (!entering).then_some(&cue));
            source.update(1, entering.then_some(&cue), Duration::ZERO, true);
            let replaced_at = Duration::from_millis(290);
            let mut incoming = source.inherit_composition(replaced_at, replaced_at);
            incoming.update_with_information(2, None, LyricInformation::Pending, replaced_at, true);
            assert_eq!(incoming.frame_at(replaced_at).composition_progress, 0.5);
            assert!(incoming.frame_at(replaced_at).cues.is_empty());
            let completed_at = Duration::from_millis(580);
            incoming.update_with_information(
                3,
                None,
                LyricInformation::Pending,
                completed_at,
                true,
            );
            assert_eq!(
                incoming.frame_at(completed_at).composition_progress,
                f64::from(entering)
            );
            let expiry = replaced_at + Duration::from_secs(3);
            incoming.update_with_information(4, None, LyricInformation::Pending, expiry, true);
            assert_eq!(
                incoming.frame_at(expiry).composition_progress,
                f64::from(entering)
            );
            assert_eq!(
                incoming
                    .frame_at(expiry + Duration::from_millis(580))
                    .composition_progress,
                0.0
            );
        }
    }

    #[test]
    fn seek_into_any_opening_gap_clears_the_first_frame_but_keeps_layout_motion() {
        for (first, before, after, advancing) in [
            (4.0, 0.6, 0.4, true),
            (10.0, 1.0, 1.1, false),
            (9.25, 6.0, 0.0, false),
        ] {
            let cues = [(first, "Opening")];
            let preparing = timed_lyrics(first - 2.9, &cues);
            let mut motion = LyricMotion::new(1, Some(&preparing));
            motion.observe_playback(1, Some(before), true, Duration::ZERO);
            assert!(!motion.frame_at(Duration::ZERO).cues.is_empty());

            let now = Duration::from_millis(50);
            let destination = timed_presentation(after, &cues);
            motion.observe_playback(2, Some(after), advancing, now);
            motion.update_with_information(
                2,
                destination.lyrics.as_deref(),
                destination.lyric_information,
                now,
                true,
            );
            let frame = motion.frame_at(now);
            assert!(frame.cues.is_empty(), "first Cue at {first}s");
            assert!(frame.anchors.is_empty());
            assert!(frame.composition_motion_active);
            assert_eq!(frame.composition_progress, 1.0);
        }
    }

    #[test]
    fn reported_restart_clears_the_reel_without_cutting_composition_motion() {
        let current = lyrics(1, Some("Earlier"), "Later passage", Some("Upcoming"));
        let mut motion = LyricMotion::new(1, Some(&current));
        motion.observe_playback(1, Some(30.0), true, Duration::ZERO);
        let reset_at = Duration::from_millis(100);
        motion.observe_playback(2, Some(0.0), true, reset_at);
        motion.update(2, None, reset_at, true);

        for offset in [0, 100, 290, 579, 580] {
            let frame = motion.frame_at(reset_at + Duration::from_millis(offset));
            assert!(
                frame.cues.is_empty(),
                "the entire old reel must clear at reset"
            );
            assert!(frame.anchors.is_empty());
            assert!(!frame.cue_motion_active);
            assert_eq!(frame.composition_motion_active, offset < 580);
        }
        assert_eq!(motion.frame_at(reset_at).composition_progress, 1.0);
        assert_eq!(
            motion
                .frame_at(reset_at + Duration::from_millis(290))
                .composition_progress,
            0.5
        );
        assert_eq!(
            motion
                .frame_at(reset_at + Duration::from_millis(580))
                .composition_progress,
            0.0
        );
    }

    #[test]
    fn relocation_interrupts_handoffs_and_retargets_composition_from_current_geometry() {
        let cues = [(5.0, "Opening"), (10.0, "Later")];
        let first = timed_lyrics(9.75, &cues);
        let later = timed_lyrics(10.0, &cues);
        let mut motion = LyricMotion::new(1, Some(&first));
        motion.observe_playback(1, Some(10.0), true, Duration::ZERO);
        motion.update(1, Some(&first), Duration::ZERO, true);
        let reset_at = Duration::from_millis(100);
        assert!(motion.frame_at(reset_at).cue_motion_active);
        motion.observe_playback(2, Some(0.0), true, reset_at);
        motion.update(2, None, reset_at, true);
        assert!(motion.frame_at(reset_at).cues.is_empty());
        assert!(!motion.frame_at(reset_at).cue_motion_active);

        let reversed_at = reset_at + Duration::from_millis(290);
        motion.observe_playback(3, Some(10.0), true, reversed_at);
        motion.update(3, Some(&later), reversed_at, true);
        let reversed = motion.frame_at(reversed_at);
        assert_eq!(reversed.composition_progress, 0.5);
        assert_eq!(reversed.anchors, vec![(1, 1.0)]);
        assert_eq!(reversed.cues[1].emphasis, 1.0);
        assert!(!reversed.cue_motion_active);

        let interrupted_at = reversed_at + Duration::from_millis(100);
        let before = motion.frame_at(interrupted_at).composition_progress;
        motion.observe_playback(4, Some(0.0), true, interrupted_at);
        motion.update(4, None, interrupted_at, true);
        assert_eq!(motion.frame_at(interrupted_at).composition_progress, before);
        assert!(motion.frame_at(interrupted_at).cues.is_empty());
        // A second relocation while the semantic destination remains absent
        // must neither resurrect lyrics nor restart the geometry clock.
        let absent_seek_at = interrupted_at + Duration::from_millis(100);
        motion.observe_playback(5, Some(50.0), true, absent_seek_at);
        motion.update(5, None, absent_seek_at, true);
        let settled = motion.frame_at(interrupted_at + COMPOSITION_TRANSITION_DURATION);
        assert!(settled.cues.is_empty());
        assert_eq!(settled.composition_progress, 0.0);
        assert!(!settled.composition_motion_active);
    }

    #[test]
    fn continuous_exit_and_unavailable_inputs_preserve_the_normal_reel_fade() {
        let current = lyrics(1, Some("Earlier"), "Final", None);
        for (before, after) in [
            (Some(30.0), Some(30.1)),
            (Some(30.0), None),
            (None, Some(0.0)),
        ] {
            let mut motion = LyricMotion::new(1, Some(&current));
            motion.observe_playback(1, before, true, Duration::ZERO);
            let exit_at = Duration::from_millis(100);
            motion.observe_playback(2, after, true, exit_at);
            motion.update(2, None, exit_at, true);
            let frame = motion.frame_at(exit_at);
            assert_eq!(frame.cues[1].text, "Final");
            assert_eq!(frame.cues[1].emphasis, 1.0);
            assert!(frame.composition_motion_active);
            assert_eq!(frame.composition_progress, 1.0);
            assert_eq!(
                motion
                    .frame_at(exit_at + COMPOSITION_TRANSITION_DURATION)
                    .composition_progress,
                0.0
            );
        }
    }

    #[test]
    fn external_seeks_install_the_destination_without_travel() {
        let current = lyrics(0, None, "First", Some("Second"));
        let destination = lyrics(1, Some("First"), "Second", Some("Third"));
        let mut motion = LyricMotion::new(17, Some(&current));

        motion.observe_playback(17, Some(170.0), true, Duration::ZERO);
        motion.observe_playback(18, Some(180.0), true, Duration::ZERO);
        motion.update(18, Some(&destination), Duration::ZERO, true);
        let frame = motion.frame_at(Duration::ZERO);

        assert_eq!(frame.cause, LyricMotionCause::ExternalSeek);
        assert!(!frame.cue_motion_active);
        assert_eq!(frame.cues[1].text, "Second");
        assert_eq!(frame.cues[1].emphasis, 1.0);
    }

    #[test]
    fn timeline_revisions_that_change_the_selected_cue_are_distinct_from_external_seeks() {
        let current = lyrics_on_timeline(1, 1, Some("First"), "Second", Some("Third"));
        let corrected = lyrics_on_timeline(2, 2, Some("Corrected"), "Third", Some("Fourth"));
        let mut motion = LyricMotion::new(19, Some(&current));

        motion.update(20, Some(&corrected), Duration::ZERO, true);

        let frame = motion.frame_at(Duration::ZERO);
        assert_eq!(frame.cause, LyricMotionCause::TimelineRevision);
        assert!(!frame.cue_motion_active);
        assert_eq!(frame.cues[1].text, "Third");
    }

    #[test]
    fn delayed_local_progression_is_distinct_from_an_external_seek() {
        let first = lyrics(0, None, "First", Some("Second"));
        let third = lyrics(2, Some("Second"), "Third", Some("Fourth"));
        let mut motion = LyricMotion::new(21, Some(&first));

        motion.update(21, Some(&third), Duration::ZERO, true);

        let frame = motion.frame_at(Duration::ZERO);
        assert_eq!(frame.cause, LyricMotionCause::SkippedCueDestination);
        assert!(!frame.cue_motion_active);
        assert_eq!(frame.cues[1].text, "Third");
    }

    #[test]
    fn cue_activation_during_entry_preserves_the_composition_clock() {
        let first = lyrics(0, None, "First", Some("Second"));
        let second = lyrics(1, Some("First"), "Second", Some("Third"));
        let mut motion = LyricMotion::new(23, None);
        motion.update(23, Some(&first), Duration::ZERO, true);
        let activation = Duration::from_millis(180);
        let progress = motion.frame_at(activation).composition_progress;
        motion.update(23, Some(&second), activation, true);
        let frame = motion.frame_at(activation);
        assert_eq!(frame.composition_progress, progress);
        assert_eq!(frame.cause, LyricMotionCause::NaturalCueHandoff);
        assert!(!frame.cue_motion_active);
        assert!(frame.composition_motion_active);
        let frame = motion.frame_at(COMPOSITION_TRANSITION_DURATION);
        assert_eq!(frame.composition_progress, 1.0);
        assert!(!frame.composition_motion_active);
        assert!(frame.cues.iter().any(|cue| cue.text == "Second"));
    }

    #[test]
    fn composition_motion_retargets_from_current_progress_and_reduced_animation_jumps() {
        let cue = lyrics(0, None, "Opening", None);
        let mut motion = LyricMotion::new(29, None);
        motion.update(29, Some(&cue), Duration::ZERO, true);
        let interrupted_at = COMPOSITION_TRANSITION_DURATION / 2;
        let midpoint = motion.frame_at(interrupted_at).composition_progress;
        assert!(midpoint > 0.0 && midpoint < 1.0);

        motion.update(29, None, interrupted_at, true);
        assert_eq!(
            motion.frame_at(interrupted_at).composition_progress,
            midpoint,
            "exit should reverse from the currently rendered geometry"
        );
        assert_eq!(
            motion.frame_at(interrupted_at).cause,
            LyricMotionCause::CompositionExit
        );

        motion.update(30, Some(&cue), interrupted_at, false);
        let reduced = motion.frame_at(interrupted_at);
        assert_eq!(reduced.composition_progress, 1.0);
        assert!(!reduced.composition_motion_active);
        assert_eq!(reduced.cues[0].text, "Opening");
    }

    #[test]
    fn disabling_animation_during_a_natural_cue_handoff_installs_the_current_cue() {
        let cues = [(170.0, "First"), (180.0, "Second"), (190.0, "Third")];
        let second = timed_lyrics(179.75, &cues);
        let mut motion = LyricMotion::new(31, Some(&second));
        motion.update(31, Some(&second), Duration::ZERO, true);
        assert!(motion.frame_at(Duration::ZERO).cue_motion_active);

        let disabled_at = Duration::from_millis(100);
        motion.update(31, Some(&second), disabled_at, false);
        let frame = motion.frame_at(disabled_at);

        assert!(!frame.cue_motion_active);
        assert!(!frame.composition_motion_active);
        assert_eq!(frame.cues[0].text, "First");
        assert_eq!(frame.cues[0].emphasis, 1.0);
    }

    #[test]
    fn reduced_animation_preserves_the_natural_handoff_classification() {
        let first = lyrics(0, None, "First", Some("Second"));
        let second = lyrics(1, Some("First"), "Second", Some("Third"));
        let mut motion = LyricMotion::new(35, Some(&first));

        motion.update(35, Some(&second), Duration::ZERO, false);

        let frame = motion.frame_at(Duration::ZERO);
        assert_eq!(frame.cause, LyricMotionCause::NaturalCueHandoff);
        assert!(!frame.cue_motion_active);
        assert_eq!(frame.cues[1].text, "Second");
        assert_eq!(frame.cues[1].emphasis, 1.0);
    }

    #[test]
    fn short_instrumental_opening_holds_inherited_lyrics_layout_without_dipping() {
        let outgoing = lyrics(0, None, "Outgoing", None);
        let cues = [(3.92, "Incoming first"), (10.0, "Second")];
        let preparing = timed_lyrics(0.92, &cues);

        for animated in [true, false] {
            let source = LyricMotion::new(1, Some(&outgoing));
            let mut motion = source.inherit_composition(Duration::ZERO, Duration::ZERO);
            motion.update_with_information(
                2,
                None,
                LyricInformation::Pending,
                Duration::ZERO,
                animated,
            );
            assert_eq!(motion.discovery_deadline(), Some(Duration::from_secs(3)));

            let arrived_at = Duration::from_millis(154);
            motion.update_with_information(
                3,
                None,
                LyricInformation::ShortOpening,
                arrived_at,
                animated,
            );
            assert_eq!(motion.discovery_deadline(), None);
            for millis in [154, 444, 734, 919] {
                let now = Duration::from_millis(millis);
                motion.update_with_information(
                    3,
                    None,
                    LyricInformation::ShortOpening,
                    now,
                    animated,
                );
                let frame = motion.frame_at(now);
                assert_eq!(frame.composition_progress, 1.0, "at {millis}ms");
                assert!(!frame.composition_motion_active, "at {millis}ms");
                assert!(frame.cues.is_empty(), "at {millis}ms");
            }

            let prep_at = Duration::from_millis(920);
            motion.update_with_information(
                3,
                Some(&preparing),
                LyricInformation::Known,
                prep_at,
                animated,
            );
            let frame = motion.frame_at(prep_at);
            assert_eq!(frame.composition_progress, 1.0);
            assert!(!frame.composition_motion_active);
            assert!(frame.cues.iter().any(|cue| cue.text == "Incoming first"));
        }
    }

    #[test]
    fn mid_range_short_opening_holds_past_discovery_grace_and_enters_preparation() {
        let outgoing = lyrics(0, None, "Outgoing", None);
        let cues = [(7.5, "Opening"), (15.0, "Second")];
        let preparing = timed_lyrics(4.5, &cues);

        for animated in [true, false] {
            let source = LyricMotion::new(1, Some(&outgoing));
            let mut motion = source.inherit_composition(Duration::ZERO, Duration::ZERO);
            motion.update_with_information(
                2,
                None,
                LyricInformation::ShortOpening,
                Duration::from_millis(200),
                animated,
            );
            assert_eq!(motion.discovery_deadline(), None);
            for millis in [3_000, 3_500, 4_400] {
                let now = Duration::from_millis(millis);
                motion.observe_playback(2, Some(millis as f64 / 1_000.0), true, now);
                motion.update_with_information(
                    2,
                    None,
                    LyricInformation::ShortOpening,
                    now,
                    animated,
                );
                let frame = motion.frame_at(now);
                assert_eq!(frame.composition_progress, 1.0, "at {millis}ms");
                assert!(!frame.composition_motion_active, "at {millis}ms");
                assert!(frame.cues.is_empty(), "at {millis}ms");
                assert_eq!(motion.discovery_deadline(), None);
            }

            let prep_at = Duration::from_millis(4_500);
            motion.observe_playback(2, Some(4.5), true, prep_at);
            motion.update_with_information(
                2,
                Some(&preparing),
                LyricInformation::Known,
                prep_at,
                animated,
            );
            let frame = motion.frame_at(prep_at);
            assert_eq!(frame.composition_progress, 1.0);
            assert!(!frame.composition_motion_active);
            assert!(frame.cues.iter().any(|cue| cue.text == "Opening"));
        }
    }

    #[test]
    fn short_opening_never_enters_lyrics_layout_from_ordinary_now_playing_screen() {
        let cues = [(7.5, "Opening"), (15.0, "Second")];
        let preparing = timed_lyrics(4.5, &cues);

        for inherited in [false, true] {
            let mut motion = if inherited {
                LyricMotion::new(1, None).inherit_composition(Duration::ZERO, Duration::ZERO)
            } else {
                LyricMotion::new(1, None)
            };
            for millis in [0, 1_000, 3_500, 4_400] {
                let now = Duration::from_millis(millis);
                motion.update_with_information(2, None, LyricInformation::ShortOpening, now, true);
                let frame = motion.frame_at(now);
                assert_eq!(frame.composition_progress, 0.0, "at {millis}ms");
                assert!(!frame.composition_motion_active, "at {millis}ms");
                assert_eq!(motion.discovery_deadline(), None);
            }

            let prep_at = Duration::from_millis(4_500);
            motion.update_with_information(
                2,
                Some(&preparing),
                LyricInformation::Known,
                prep_at,
                true,
            );
            assert_eq!(motion.frame_at(prep_at).composition_progress, 0.0);
            assert!(motion.frame_at(prep_at).composition_motion_active);
            assert_eq!(
                motion
                    .frame_at(prep_at + Duration::from_millis(290))
                    .composition_progress,
                0.5
            );
            assert_eq!(
                motion
                    .frame_at(prep_at + Duration::from_millis(580))
                    .composition_progress,
                1.0
            );
        }
    }

    #[test]
    fn short_opening_hold_handles_pause_seeks_and_does_not_reverse_a_long_opening_exit() {
        let outgoing = lyrics(0, None, "Outgoing", None);
        let source = LyricMotion::new(1, Some(&outgoing));

        let mut paused = source.inherit_composition(Duration::ZERO, Duration::ZERO);
        paused.observe_playback(2, Some(1.0), false, Duration::from_millis(100));
        paused.update_with_information(
            2,
            None,
            LyricInformation::ShortOpening,
            Duration::from_millis(100),
            true,
        );
        assert_eq!(paused.discovery_deadline(), None);
        assert!(!paused.is_active_at(Duration::from_secs(10)));
        assert_eq!(
            paused
                .frame_at(Duration::from_secs(10))
                .composition_progress,
            1.0
        );

        let sought_at = Duration::from_secs(10);
        paused.observe_playback(3, Some(0.0), false, sought_at);
        paused.update_with_information(3, None, LyricInformation::LongOpening, sought_at, true);
        assert_eq!(
            paused
                .frame_at(sought_at + Duration::from_millis(290))
                .composition_progress,
            0.5
        );
        assert_eq!(
            paused
                .frame_at(sought_at + Duration::from_millis(580))
                .composition_progress,
            0.0
        );

        let mut long_opening = source.inherit_composition(Duration::ZERO, Duration::ZERO);
        long_opening.update_with_information(
            2,
            None,
            LyricInformation::LongOpening,
            Duration::ZERO,
            true,
        );
        let crossed_at = Duration::from_millis(290);
        assert_eq!(long_opening.frame_at(crossed_at).composition_progress, 0.5);
        long_opening.update_with_information(
            3,
            None,
            LyricInformation::ShortOpening,
            crossed_at,
            true,
        );
        assert_eq!(
            long_opening
                .frame_at(Duration::from_millis(580))
                .composition_progress,
            0.0
        );
    }

    #[test]
    fn mid_entry_short_opening_preserves_the_ongoing_entry_clock() {
        let outgoing = lyrics(0, None, "Outgoing", None);
        let incoming = lyrics(0, None, "Incoming", None);
        let mut source = LyricMotion::new(1, None);
        source.update(1, Some(&outgoing), Duration::ZERO, true);

        let replaced_at = Duration::from_millis(290);
        let mut motion = source.inherit_composition(replaced_at, replaced_at);
        motion.update_with_information(2, None, LyricInformation::ShortOpening, replaced_at, true);
        assert_eq!(motion.frame_at(replaced_at).composition_progress, 0.5);
        assert_eq!(motion.discovery_deadline(), None);

        let arrived_at = Duration::from_millis(435);
        motion.update_with_information(
            3,
            Some(&incoming),
            LyricInformation::Known,
            arrived_at,
            true,
        );
        assert_eq!(motion.frame_at(arrived_at).composition_progress, 0.75);
        assert_eq!(
            motion
                .frame_at(COMPOSITION_TRANSITION_DURATION)
                .composition_progress,
            1.0
        );
        assert!(
            !motion
                .frame_at(COMPOSITION_TRANSITION_DURATION)
                .composition_motion_active
        );
    }

    #[test]
    fn late_roon_ticks_keep_lyric_reel_anchor_monotonic_mid_handoff_and_after_cue() {
        use roonscape_renderer::{
            LyricCue, LyricState, Presentation, PresentationState, PresentationTime,
            SynchronizedLyrics, parse_snapshot,
        };
        use std::time::UNIX_EPOCH;

        const BASE_UTC: u64 = 1_786_821_600;
        let time_ms = |ms: u64| {
            PresentationTime::new(
                Duration::from_millis(ms),
                UNIX_EPOCH + Duration::from_secs(BASE_UTC) + Duration::from_millis(ms),
            )
        };
        let snapshot_at = |revision: u64, seconds: f64, sampled_ms: u64, cues: &[(f64, &str)]| {
            let mut snapshot =
                parse_snapshot(include_str!("../../shared/fixtures/playing.json")).unwrap();
            snapshot.revision = revision;
            let timing = snapshot.timing.as_mut().unwrap();
            timing.duration_seconds = Some(100.0);
            let position = timing.position.as_mut().unwrap();
            position.seconds = seconds;
            position.sampled_at = format!(
                "2026-08-15T19:20:{:02}.{:03}Z",
                sampled_ms / 1_000,
                sampled_ms % 1_000
            );
            snapshot.lyrics = Some(LyricState::Timed(SynchronizedLyrics {
                cues: cues
                    .iter()
                    .map(|(at, text)| LyricCue {
                        at_seconds: *at,
                        text: (*text).to_owned(),
                    })
                    .collect(),
            }));
            snapshot
        };
        let weighted_anchor = |frame: &LyricFrame| -> f64 {
            frame
                .anchors
                .iter()
                .map(|(index, weight)| *index as f64 * *weight)
                .sum()
        };
        let run_with_late_tick = |cues: &[(f64, &str)], end_ms: u64| {
            let mut state =
                PresentationState::new(snapshot_at(1, 10.0, 0, cues), time_ms(0)).unwrap();
            let Presentation::NowPlaying(initial) = state.presentation_at(Duration::ZERO).unwrap()
            else {
                panic!("expected Now Playing");
            };
            let mut motion = LyricMotion::new(state.revision(), initial.lyrics.as_deref());
            motion.observe_playback(
                state.revision(),
                initial.playback_position_seconds,
                true,
                Duration::ZERO,
            );

            let mut frames = Vec::new();
            let mut previous_anchor = weighted_anchor(&motion.frame_at(Duration::ZERO));
            for ms in (20..=end_ms).step_by(20) {
                if ms == 1_120 {
                    state
                        .update(snapshot_at(2, 11.0, 1_120, cues), time_ms(1_120))
                        .unwrap();
                }
                let now = Duration::from_millis(ms);
                let Presentation::NowPlaying(now_playing) = state.presentation_at(now).unwrap()
                else {
                    panic!("expected Now Playing");
                };
                motion.observe_playback(
                    state.revision(),
                    now_playing.playback_position_seconds,
                    true,
                    now,
                );
                motion.update(state.revision(), now_playing.lyrics.as_deref(), now, true);
                let frame = motion.frame_at(now);
                let anchor = weighted_anchor(&frame);
                assert!(
                    anchor + 1e-9 >= previous_anchor,
                    "anchor moved backwards at {ms}ms: {anchor} < {previous_anchor}"
                );
                assert_ne!(frame.cause, LyricMotionCause::ExternalSeek);
                previous_anchor = anchor;
                frames.push((ms, anchor, frame));
            }
            frames
        };

        let mid_handoff =
            run_with_late_tick(&[(10.0, "First"), (11.4, "Second"), (15.0, "Third")], 1_700);
        let (_, anchor_before_tick, _) = mid_handoff
            .iter()
            .find(|(ms, _, _)| *ms == 1_100)
            .expect("1100ms sample");
        assert!(*anchor_before_tick > 0.0 && *anchor_before_tick < 1.0);
        assert!(
            mid_handoff
                .iter()
                .any(|(_, _, frame)| frame.anchors == vec![(1, 1.0)])
        );

        let post_cue = run_with_late_tick(
            &[(10.0, "First"), (11.05, "Second"), (15.0, "Third")],
            1_400,
        );
        for (ms, _, frame) in post_cue.iter().filter(|(ms, _, _)| *ms >= 1_060) {
            assert_eq!(
                frame.anchors,
                vec![(1, 1.0)],
                "cue 1 must stay settled without jumping back at {ms}ms"
            );
        }
    }
}
