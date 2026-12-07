use std::sync::Arc;
use std::time::Duration;

use roonscape_renderer::{
    IdentityNames, IdentityRowVisibility, LayoutFlip, NowPlayingIdentityRow, NowPlayingLayout,
    NowPlayingPresentation, Presentation, PresentationActivity, PresentationBehavior,
    PresentationPalette, ReplacementFade, StatusIndicator, StatusIndicatorSymbol,
};

use crate::lyric_motion::LyricMotion;
use crate::prepared_presentation::{PreparedContent, PreparedPresentation};
use crate::qt_window::{Field, Graphic, Scene};
use crate::scene::{self, Foreground, ForegroundTiming};

#[path = "selective_foreground.rs"]
mod selective_foreground;
use selective_foreground::SelectiveForeground;

#[path = "pigment_currents_motion.rs"]
pub(crate) mod pigment_currents_motion;
use pigment_currents_motion::{PigmentCurrentsMotion, PigmentCurrentsSample};

#[path = "progress_motion.rs"]
mod progress_motion;
use progress_motion::ProgressMotion;

const PHASE: Duration = Duration::from_millis(225);

type Metadata = (Option<String>, Option<String>, Option<String>);

fn metadata(presentation: &Presentation) -> Metadata {
    match presentation {
        Presentation::NowPlaying(value) => (
            value.title.clone(),
            value.artist.clone(),
            value.album.clone(),
        ),
        Presentation::StatusScreen(_) => (None, None, None),
    }
}

fn status(presentation: &Presentation) -> StatusIndicator {
    match presentation {
        Presentation::NowPlaying(value) => value.status,
        Presentation::StatusScreen(value) => value.status,
    }
}

#[derive(Clone, PartialEq)]
enum Timing {
    Progress,
    Activity(Box<PresentationActivity>),
    Quiet,
}

fn timing(presentation: &Presentation) -> Timing {
    match presentation {
        Presentation::NowPlaying(value) if value.progress.is_some() => Timing::Progress,
        Presentation::NowPlaying(value) => value
            .activity
            .clone()
            .map_or(Timing::Quiet, Timing::Activity),
        Presentation::StatusScreen(_) => Timing::Quiet,
    }
}

/// An interrupted artwork fade retains its live blend, including the previous
/// fade's clock. Completed branches disappear as soon as they become occluded.
#[derive(Clone)]
enum Graphics<'window> {
    Single(Box<PreparedPresentation<'window>>),
    Blend {
        previous: Box<Self>,
        incoming: Box<Self>,
        started: Duration,
        duration: Duration,
        previous_composition: Option<f64>,
    },
}

impl<'window> Graphics<'window> {
    fn current(&self) -> &PreparedPresentation<'window> {
        match self {
            Self::Single(value) => value,
            Self::Blend { incoming, .. } => incoming.current(),
        }
    }

    fn palette(&self, now: Duration) -> PresentationPalette {
        match self {
            Self::Single(value) => value.palette,
            Self::Blend {
                previous,
                incoming,
                started,
                duration,
                ..
            } => previous
                .palette(now)
                .mix(incoming.palette(now), phase(now, *started, *duration)),
        }
    }

    fn append(
        &mut self,
        output: &mut Vec<Graphic<'window>>,
        progress: f64,
        weight: f32,
        now: Duration,
        pigment_sample: Option<PigmentCurrentsSample>,
    ) {
        if let Self::Blend {
            incoming,
            started,
            duration,
            ..
        } = self
            && now.saturating_sub(*started) >= *duration
        {
            *self = (**incoming).clone();
        }
        if weight <= 0.0 {
            return;
        }
        match self {
            Self::Single(prepared) => {
                let layout = match &prepared.presentation {
                    Presentation::NowPlaying(value) => {
                        Some(NowPlayingLayout::for_composition_progress(
                            value,
                            prepared.viewport,
                            scene::composition_geometry(progress),
                        ))
                    }
                    Presentation::StatusScreen(_) => None,
                };
                output.push(prepared.graphic(layout.as_ref(), weight, pigment_sample));
            }
            Self::Blend {
                previous,
                incoming,
                started,
                duration,
                previous_composition,
            } => {
                let amount = phase(now, *started, *duration) as f32;
                previous.append(
                    output,
                    previous_composition.unwrap_or(progress),
                    weight * (1.0 - amount),
                    now,
                    pigment_sample,
                );
                incoming.append(output, progress, weight * amount, now, pigment_sample);
            }
        }
    }

    fn active(&self) -> bool {
        matches!(self, Self::Blend { .. })
    }
}

fn phase(now: Duration, start: Duration, duration: Duration) -> f64 {
    scene::motion_phase(
        now.saturating_sub(start).as_secs_f64() / duration.as_secs_f64(),
        0.0,
        1.0,
    )
}

#[derive(Clone, Copy)]
struct LyricReveal {
    started: Duration,
    from: f32,
}

impl LyricReveal {
    fn opacity(self, now: Duration) -> f32 {
        self.from + (1.0 - self.from) * phase(now, self.started, PHASE) as f32
    }
}

struct Departure {
    started: Duration,
    opacity: f32,
    lyric_opacity: f32,
    identity_starts_visible: bool,
    now_playing: bool,
    whole_foreground: bool,
    replaces_discovered_lyrics: bool,
}

struct Reveal<'window> {
    previous: Graphics<'window>,
    previous_composition: f64,
    started: Duration,
    status_screen: bool,
    identity_enters: bool,
    same_art: bool,
    whole_foreground: bool,
}

pub(crate) struct NativeView<'window> {
    prepared: PreparedPresentation<'window>,
    latest: Arc<Presentation>,
    fields: SelectiveForeground<'window>,
    behavior: PresentationBehavior,
    identity_row: NowPlayingIdentityRow,
    identity_visibility: IdentityRowVisibility,
    pending_activity: Option<
        Option<(
            crate::text_preparation::PreparedText<'window>,
            crate::text_preparation::PreparedText<'window>,
        )>,
    >,
    graphics: Graphics<'window>,
    pigment_motion: PigmentCurrentsMotion,
    status: ReplacementFade<StatusIndicator>,
    timing: ReplacementFade<Timing>,
    last_progress: Option<roonscape_renderer::PresentationProgress>,
    progress: ProgressMotion,
    persistent_progress: bool,
    lyrics: LyricMotion,
    lyric_reveal: Option<LyricReveal>,
    departure: Option<Departure>,
    reveal: Option<Reveal<'window>>,
    last_frame: Duration,
    text_opacity: f32,
    lyric_opacity: f32,
    last_visible_lyrics: bool,
    revision: u64,
    layout_flip: LayoutFlip,
}

impl<'window> NativeView<'window> {
    pub fn new(
        prepared: PreparedPresentation<'window>,
        revision: u64,
        behavior: PresentationBehavior,
    ) -> Self {
        Self::with_identity_row(
            prepared,
            revision,
            behavior,
            NowPlayingIdentityRow::new(behavior),
        )
    }

    fn with_identity_row(
        prepared: PreparedPresentation<'window>,
        revision: u64,
        behavior: PresentationBehavior,
        identity_row: NowPlayingIdentityRow,
    ) -> Self {
        let lyrics = match &prepared.presentation {
            Presentation::NowPlaying(value) => value.lyrics.as_deref(),
            _ => None,
        };
        let layout_flip = match &prepared.presentation {
            Presentation::NowPlaying(value) => value.layout_flip,
            Presentation::StatusScreen(_) => LayoutFlip::default(),
        };
        Self {
            latest: Arc::new(prepared.presentation.clone()),
            fields: SelectiveForeground::new(&prepared.presentation),
            behavior,
            identity_row,
            identity_visibility: IdentityRowVisibility::Visible,
            pending_activity: None,
            graphics: Graphics::Single(Box::new(prepared.clone())),
            pigment_motion: PigmentCurrentsMotion::default(),
            status: ReplacementFade::new(status(&prepared.presentation)),
            timing: ReplacementFade::new(timing(&prepared.presentation)),
            last_progress: None,
            progress: ProgressMotion::default(),
            persistent_progress: false,
            lyrics: LyricMotion::new(revision, lyrics),
            lyric_reveal: None,
            prepared,
            departure: None,
            reveal: None,
            last_frame: Duration::ZERO,
            text_opacity: 1.0,
            lyric_opacity: 1.0,
            last_visible_lyrics: false,
            revision,
            layout_flip,
        }
    }

    fn fades_whole_foreground(&self, destination: &Presentation) -> bool {
        matches!(destination, Presentation::NowPlaying(value) if value.layout_flip != self.layout_flip)
            || self
                .departure
                .as_ref()
                .is_some_and(|departure| departure.whole_foreground)
            || self
                .reveal
                .as_ref()
                .is_some_and(|reveal| reveal.whole_foreground)
    }

    fn can_keep_lyrics(&self, destination: &Presentation) -> bool {
        let (Presentation::NowPlaying(current), Presentation::NowPlaying(incoming)) =
            (self.latest.as_ref(), destination)
        else {
            return false;
        };
        let Some(timeline_signature) = self.lyrics.timeline_signature() else {
            return false;
        };
        match &incoming.lyrics {
            Some(lyrics) => lyrics.timeline_signature == timeline_signature,
            None => {
                !incoming.lyric_information.is_known() && current.has_compatible_metadata(incoming)
            }
        }
    }

    fn continuing_lyric_reveal(&self, now: Duration) -> LyricReveal {
        if let Some(reveal) = self.lyric_reveal {
            return reveal;
        }
        if self.departure.is_none()
            && let Some(reveal) = &self.reveal
        {
            return LyricReveal {
                started: reveal.started,
                from: 0.0,
            };
        }
        LyricReveal {
            started: now,
            from: self.lyric_opacity,
        }
    }

    pub fn replaces_discovered_lyrics(&self, destination: &Presentation) -> bool {
        if self
            .departure
            .as_ref()
            .is_some_and(|departure| departure.replaces_discovered_lyrics)
        {
            return true;
        }
        let Presentation::NowPlaying(incoming) = destination else {
            return false;
        };
        self.lyrics.retaining_reel()
            && incoming.lyrics.as_ref().is_some_and(|lyrics| {
                Some(lyrics.timeline_signature) != self.lyrics.timeline_signature()
            })
    }

    pub fn begin_departure(&mut self, destination: &Presentation, now: Duration, animated: bool) {
        if let (Presentation::NowPlaying(_), Presentation::NowPlaying(value), true) =
            (self.latest.as_ref(), destination, animated)
        {
            self.identity_row
                .observe_live_names(now, identity_names(value));
        }
        let whole_foreground = self.fades_whole_foreground(destination);
        if whole_foreground && !animated {
            return;
        }
        if !whole_foreground && matches!(self.latest.as_ref(), Presentation::NowPlaying(_)) {
            self.fields.request(destination, now, animated);
        }
        let now_playing = matches!(destination, Presentation::NowPlaying(_));
        let replaces_discovered_lyrics = self.replaces_discovered_lyrics(destination);
        let keep_lyrics_visible = !whole_foreground && self.can_keep_lyrics(destination);
        let lyrics_were_kept = self.lyric_reveal.is_some();
        self.lyric_reveal = keep_lyrics_visible.then(|| self.continuing_lyric_reveal(now));
        if let Some(departure) = &mut self.departure {
            if whole_foreground && !departure.whole_foreground {
                departure.started = now;
                departure.opacity = if !animated {
                    0.0
                } else if matches!(self.latest.as_ref(), Presentation::NowPlaying(_)) {
                    1.0
                } else {
                    self.text_opacity
                };
                departure.lyric_opacity = self.lyric_opacity;
            } else if lyrics_were_kept && !keep_lyrics_visible {
                departure.started = now;
                departure.opacity = self.text_opacity;
                departure.lyric_opacity = self.lyric_opacity;
            }
            departure.now_playing = now_playing;
            departure.whole_foreground = whole_foreground;
            departure.replaces_discovered_lyrics = replaces_discovered_lyrics;
        } else {
            let opacity = if !animated {
                0.0
            } else if whole_foreground
                && matches!(self.latest.as_ref(), Presentation::NowPlaying(_))
                && !self
                    .reveal
                    .as_ref()
                    .is_some_and(|reveal| reveal.whole_foreground)
            {
                1.0
            } else {
                self.text_opacity
            };
            self.departure = Some(Departure {
                started: now,
                opacity,
                lyric_opacity: self.lyric_opacity,
                identity_starts_visible: self
                    .reveal
                    .as_ref()
                    .is_some_and(|reveal| reveal.identity_enters),
                now_playing,
                whole_foreground,
                replaces_discovered_lyrics,
            });
        }
    }

    pub fn departure_complete(&self, now: Duration, animated: bool) -> bool {
        now >= self.reveal_at(Duration::ZERO, animated)
    }

    pub fn reveal_at(&self, prepared_at: Duration, animated: bool) -> Duration {
        if !animated {
            return prepared_at;
        }
        let Some(departure) = &self.departure else {
            return prepared_at.max(self.fields.departure_deadline().unwrap_or(prepared_at));
        };
        let deadline = prepared_at.max(departure.started + PHASE);
        if departure.whole_foreground {
            return deadline;
        }
        deadline.max(self.fields.departure_deadline().unwrap_or(deadline))
    }

    pub fn replace(
        &mut self,
        mut prepared: PreparedPresentation<'window>,
        presentation: &Presentation,
        revision: u64,
        now: Duration,
        animated: bool,
    ) {
        let whole_foreground = self.fades_whole_foreground(presentation);
        let keep_lyrics_visible = !whole_foreground && self.can_keep_lyrics(presentation);
        if keep_lyrics_visible {
            self.retain_prepared_reel(&mut prepared);
        }
        let previous_composition = self.lyrics.frame_at(self.last_frame).composition_progress;
        let now_playing_replacement = matches!(
            (self.latest.as_ref(), presentation),
            (Presentation::NowPlaying(_), Presentation::NowPlaying(_))
        );
        let same_art = !whole_foreground
            && same_artwork(
                &self.graphics.current().presentation,
                &prepared.presentation,
            );
        let mut incoming =
            Self::with_identity_row(prepared, revision, self.behavior, self.identity_row.clone());
        incoming.pigment_motion = self.pigment_motion;
        incoming.last_frame = self.last_frame;
        if !now_playing_replacement {
            incoming.observe_status_screen();
        }
        let identity_enters = incoming.identity_row.entry_pending()
            && matches!(presentation, Presentation::NowPlaying(_));
        if matches!(presentation, Presentation::StatusScreen(_)) {
            incoming.layout_flip = self.layout_flip;
        }
        if now_playing_replacement {
            incoming.progress = std::mem::take(&mut self.progress);
            incoming.persistent_progress = !whole_foreground;
            if let Presentation::NowPlaying(value) = presentation {
                incoming.progress.replace(value, revision, now, animated);
                if value.progress.is_none()
                    && value.timing_grace_active
                    && matches!(self.timing.displayed(), Timing::Progress)
                    && self.last_progress.is_some()
                {
                    incoming.last_progress = Some(unfractioned_progress(value));
                    incoming.timing = ReplacementFade::new(Timing::Progress);
                }
            }
        }
        if now_playing_replacement && !whole_foreground {
            incoming
                .fields
                .inherit_for_replacement(&mut self.fields, identity_enters);
            incoming.fields.request(presentation, now, animated);
            incoming.fields.reflow();
            incoming.fields.reveal_prepared(presentation, now);
        }
        if animated
            && !whole_foreground
            && !now_playing_replacement
            && matches!(presentation, Presentation::NowPlaying(_))
        {
            incoming.fields.reveal_non_identity(now);
        }
        incoming.latest = Arc::new(presentation.clone());
        if keep_lyrics_visible {
            incoming.lyric_reveal = Some(self.continuing_lyric_reveal(now));
            std::mem::swap(&mut incoming.lyrics, &mut self.lyrics);
            if matches!(presentation, Presentation::NowPlaying(value) if !value.lyric_information.is_known())
            {
                incoming.lyrics.start_discovery(now);
            }
        } else if (!whole_foreground || previous_composition > 0.0)
            && self.behavior == PresentationBehavior::Dynamic
            && matches!(presentation, Presentation::NowPlaying(_))
        {
            incoming.lyrics = self.lyrics.inherit_composition(self.last_frame, now);
        }
        if animated {
            let previous = std::mem::replace(
                &mut self.graphics,
                Graphics::Single(Box::new(incoming.prepared.clone())),
            );
            // A previous reveal can still be visible. Preserve its weighted
            // appearance as a continuing graphics fade before starting this one.
            let previous = if let Some(reveal) = self.reveal.take() {
                Graphics::Blend {
                    previous: Box::new(reveal.previous),
                    incoming: Box::new(previous),
                    started: reveal.started,
                    duration: PHASE,
                    previous_composition: Some(reveal.previous_composition),
                }
            } else {
                previous
            };
            if same_art {
                incoming.graphics = previous.clone();
            }
            incoming.reveal = Some(Reveal {
                previous,
                previous_composition,
                started: now,
                status_screen: matches!(presentation, Presentation::StatusScreen(_)),
                identity_enters,
                same_art,
                whole_foreground,
            });
            incoming.text_opacity = 0.0;
        }
        *self = incoming;
    }

    pub fn install(
        &mut self,
        mut prepared: PreparedPresentation<'window>,
        now: Duration,
        animated: bool,
    ) {
        self.prepared.diagnostics = prepared.diagnostics.clone();
        let previous = self.graphics.current();
        let same_art = same_artwork(&previous.presentation, &prepared.presentation);
        if !same_art {
            let previous = std::mem::replace(
                &mut self.graphics,
                Graphics::Single(Box::new(prepared.clone())),
            );
            if animated {
                self.graphics = Graphics::Blend {
                    previous: Box::new(previous),
                    incoming: Box::new(Graphics::Single(Box::new(prepared.clone()))),
                    started: now,
                    duration: PHASE,
                    previous_composition: None,
                };
            }
        } else if previous.viewport != prepared.viewport {
            self.graphics = Graphics::Single(Box::new(prepared.clone()));
        }
        if animated || self.lyrics.retaining_reel() {
            self.retain_prepared_reel(&mut prepared);
        }
        if timing(&prepared.presentation) != *self.timing.displayed()
            && let (PreparedContent::NowPlaying(current), PreparedContent::NowPlaying(incoming)) =
                (&self.prepared.content, &mut prepared.content)
        {
            self.pending_activity = Some(incoming.activity.take());
            incoming.activity = current.activity.clone();
        }
        if displayed_fields_changed(&prepared.presentation, &self.prepared.presentation) {
            self.fields.reflow();
        }
        self.prepared = prepared;
    }

    fn retain_prepared_reel(&self, prepared: &mut PreparedPresentation<'window>) {
        if let (PreparedContent::NowPlaying(current), PreparedContent::NowPlaying(incoming)) =
            (&self.prepared.content, &mut prepared.content)
            && incoming.reel.is_none()
        {
            incoming.reel = current.reel.clone();
        }
    }

    #[allow(dead_code)]
    pub fn update(&mut self, presentation: &Presentation, revision: u64) {
        self.latest = Arc::new(presentation.clone());
        self.revision = revision;
    }

    #[allow(dead_code)]
    pub fn update_shared(&mut self, presentation: &Arc<Presentation>, revision: u64) {
        self.latest = Arc::clone(presentation);
        self.revision = revision;
    }

    pub fn observe_status_screen(&mut self) {
        self.identity_row.observe_status_screen();
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn render(&mut self, now: Duration, animated: bool) -> Scene<'window> {
        let mut scene = Scene::default();
        self.render_into(&mut scene, now, animated);
        scene
    }

    pub fn render_into(&mut self, scene: &mut Scene<'window>, now: Duration, animated: bool) {
        scene.graphics.clear();
        scene.sprites.clear();
        let animated = self.behavior.animations_enabled(animated);
        if !animated {
            if matches!(self.graphics, Graphics::Blend { .. }) {
                self.graphics = Graphics::Single(Box::new(self.graphics.current().clone()));
            }
            self.reveal = None;
            if let Some(departure) = &mut self.departure {
                departure.opacity = 0.0;
                departure.lyric_opacity = 0.0;
            }
        }
        self.status.retarget(status(&self.latest), now, animated);
        if self.departure.is_none() {
            self.fields.request(&self.latest, now, animated);
        }
        let target_timing = match self.latest.as_ref() {
            Presentation::NowPlaying(value)
                if value.progress.is_none()
                    && value.timing_grace_active
                    && self.last_progress.is_some() =>
            {
                Timing::Progress
            }
            _ => timing(&self.latest),
        };
        if self.timing.update(
            target_timing.clone(),
            now,
            animated && !matches!(target_timing, Timing::Progress),
        ) && let Some(activity) = self.pending_activity.take()
            && let PreparedContent::NowPlaying(current) = &mut self.prepared.content
        {
            current.activity = activity;
        }
        if let Presentation::NowPlaying(value) = self.latest.as_ref() {
            self.progress.update(value, self.revision, now, animated);
            if let Some(progress) = &value.progress {
                match &mut self.last_progress {
                    Some(last) => {
                        last.fraction = progress.fraction;
                        if last.elapsed != progress.elapsed {
                            last.elapsed.clone_from(&progress.elapsed);
                        }
                        if last.remaining != progress.remaining {
                            last.remaining.clone_from(&progress.remaining);
                        }
                    }
                    None => self.last_progress = Some(progress.clone()),
                }
            } else if value.timing_grace_active && self.last_progress.is_some() {
                self.last_progress = Some(unfractioned_progress(value));
            }
            if !value.lyric_information.is_known()
                && self.departure.is_some()
                && self.lyric_reveal.is_some()
            {
                self.lyrics.await_discovery(now);
            }
            self.lyrics.observe_playback(
                self.revision,
                value.playback_position_seconds,
                value.status.symbol == StatusIndicatorSymbol::Playing,
                now,
            );
            self.lyrics.update_with_information(
                self.revision,
                value.lyrics.as_deref(),
                value.lyric_information,
                now,
                animated,
            );
        }
        let composition_progress = self.lyrics.prepare_frame(now);
        let pigment_playing = self.has_pigment_currents()
            && matches!(
                status(&self.latest).symbol,
                StatusIndicatorSymbol::Playing | StatusIndicatorSymbol::Starting
            );
        let pigment_sample = self.pigment_motion.sample(
            now.saturating_sub(self.last_frame),
            pigment_playing,
            animated,
        );
        let mut weight = 1.0;
        let mut opacity = 1.0;
        let mut whole_foreground = false;
        let mut identity_enters = false;
        if let Some(reveal) = &mut self.reveal {
            weight = phase(now, reveal.started, PHASE) as f32;
            if !reveal.same_art {
                reveal.previous.append(
                    &mut scene.graphics,
                    reveal.previous_composition,
                    1.0 - weight,
                    now,
                    pigment_sample,
                );
                if reveal.whole_foreground {
                    for graphic in &mut scene.graphics {
                        graphic.clear_artwork();
                    }
                }
            }
            opacity = if reveal.status_screen {
                phase(now, reveal.started + PHASE, PHASE) as f32
            } else {
                weight
            };
            if reveal.same_art {
                weight = 1.0;
            }
            whole_foreground = reveal.whole_foreground;
            identity_enters = reveal.identity_enters;
            if now.saturating_sub(reveal.started)
                >= if reveal.status_screen {
                    PHASE * 2
                } else {
                    PHASE
                }
            {
                self.reveal = None;
            }
        }
        self.graphics.append(
            &mut scene.graphics,
            composition_progress,
            weight,
            now,
            pigment_sample,
        );
        let artwork_reveal_weight = if whole_foreground { weight } else { 1.0 };
        let mut identity_opacity = if identity_enters { 1.0 } else { opacity };
        let mut lyric_opacity = opacity;
        if let Some(departure) = &self.departure {
            identity_enters = false;
            let remaining = 1.0 - phase(now, departure.started, PHASE) as f32;
            opacity = departure.opacity * remaining;
            identity_opacity = if animated && departure.identity_starts_visible {
                remaining
            } else {
                opacity
            };
            whole_foreground = departure.whole_foreground;
            lyric_opacity = departure.lyric_opacity * remaining;
            if whole_foreground
                && matches!(self.latest.as_ref(), Presentation::NowPlaying(_))
                && artwork_reveal_weight > 0.0
            {
                scene.fade_artwork((opacity / artwork_reveal_weight).min(1.0));
            }
        }
        if let Some(reveal) = self.lyric_reveal {
            lyric_opacity = if animated { reveal.opacity(now) } else { 1.0 };
            if lyric_opacity == 1.0 && self.departure.is_none() && self.reveal.is_none() {
                self.lyric_reveal = None;
            }
        }
        self.text_opacity = opacity;
        self.lyric_opacity = lyric_opacity;
        self.last_visible_lyrics = self.lyric_opacity > 0.0
            && composition_progress > 0.35
            && self.lyrics.cached_has_visible_cue();
        self.identity_visibility = match self.latest.as_ref() {
            Presentation::NowPlaying(value) => {
                let names = (self.departure.is_none()
                    && self.fields.identity_is_visible(now)
                    && (identity_enters || !whole_foreground || opacity == 1.0))
                    .then(|| identity_names(value));
                self.identity_row.update_visibility(now, animated, names)
            }
            Presentation::StatusScreen(_) => {
                self.observe_status_screen();
                IdentityRowVisibility::Visible
            }
        };
        let palette = self.palette(now);
        let timing_override = if matches!(self.latest.as_ref(), Presentation::NowPlaying(_)) {
            Some(match self.timing.displayed() {
                Timing::Progress => match &self.last_progress {
                    Some(progress) => ForegroundTiming::Progress {
                        fraction: self.progress.fraction(now),
                        elapsed: &progress.elapsed,
                        remaining: &progress.remaining,
                    },
                    None => ForegroundTiming::Quiet,
                },
                Timing::Activity(activity) => ForegroundTiming::Activity(activity),
                Timing::Quiet => ForegroundTiming::Quiet,
            })
        } else {
            None
        };
        scene::foreground(
            scene,
            &self.prepared,
            &Foreground {
                presentation: &self.latest,
                palette,
                now,
                animated,
                opacity: if whole_foreground { 1.0 } else { opacity },
                lyric_opacity: if whole_foreground && opacity > 0.0 {
                    lyric_opacity / opacity
                } else {
                    lyric_opacity
                },
                status: if matches!(self.latest.as_ref(), Presentation::NowPlaying(_)) {
                    status(&self.latest)
                } else {
                    *self.status.displayed()
                },
                status_opacity: self.status.opacity() as f32,
                timing_opacity: self.timing.opacity() as f32,
                persistent_progress: self
                    .departure
                    .as_ref()
                    .map_or(self.persistent_progress, |departure| departure.now_playing),
                lyrics: Some(self.lyrics.cached_frame()),
                timing_lowering: self.identity_visibility.lowered_fraction(),
                timing_override,
            },
        );
        if matches!(self.latest.as_ref(), Presentation::NowPlaying(_)) {
            self.fields
                .apply(scene, &self.latest, now, animated, palette);
            let opacity = self.identity_visibility.opacity();
            if opacity < 1.0 {
                for sprite in &mut scene.sprites {
                    if sprite.field.is_some_and(Field::is_identity) {
                        sprite.geometry.color.alpha *= opacity;
                    }
                }
            }
        }
        if whole_foreground && opacity < 1.0 {
            for sprite in &mut scene.sprites {
                sprite.geometry.color.alpha *= if sprite.field.is_some_and(Field::is_identity) {
                    identity_opacity
                } else {
                    opacity
                };
            }
        }
        if let Some(text) = &self.prepared.diagnostics {
            scene::diagnostics(scene, text, palette, self.prepared.viewport);
        }
        self.last_frame = now;
    }

    fn palette(&self, now: Duration) -> PresentationPalette {
        let current = self.graphics.palette(now);
        self.reveal.as_ref().map_or(current, |reveal| {
            reveal
                .previous
                .palette(now)
                .mix(current, phase(now, reveal.started, PHASE))
        })
    }

    pub fn active(&self, now: Duration) -> bool {
        (self.has_pigment_currents() && self.pigment_motion.active())
            || self.identity_visibility.is_animating()
            || self.departure.is_some()
            || self.reveal.is_some()
            || self
                .lyric_reveal
                .is_some_and(|reveal| reveal.opacity(now) < 1.0)
            || self.graphics.active()
            || self.fields.active()
            || self.status.is_active()
            || self.timing.is_active()
            || self.progress.active(now)
            || self.lyrics.is_active_at(now)
    }

    fn has_pigment_currents(&self) -> bool {
        self.prepared.pigment_currents.is_some()
            && matches!(self.latest.as_ref(), Presentation::NowPlaying(_))
    }

    pub fn wakeup(&self) -> Option<Duration> {
        let identity_wakeup = match self.identity_visibility {
            IdentityRowVisibility::Held { until } => Some(until),
            _ => None,
        };
        [identity_wakeup, self.lyrics.discovery_deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    #[allow(dead_code)]
    pub fn observe_lyric_preparation(
        &mut self,
        destination: &Presentation,
        replacement_pending: bool,
    ) {
        let destination_lyrics_known = matches!(
            destination,
            Presentation::NowPlaying(incoming) if incoming.lyric_information.is_known()
        );
        self.observe_lyric_preparation_known(destination_lyrics_known, replacement_pending);
    }

    #[allow(dead_code)]
    pub fn observe_lyric_preparation_known(
        &mut self,
        destination_lyrics_known: bool,
        replacement_pending: bool,
    ) {
        self.lyrics.discovery_expiry_deferred = replacement_pending
            || (destination_lyrics_known
                && matches!(
                    self.latest.as_ref(),
                    Presentation::NowPlaying(displayed) if !displayed.lyric_information.is_known()
                ));
    }

    pub fn lyrics_ready(&self, presentation: &Presentation) -> bool {
        let Presentation::NowPlaying(value) = presentation else {
            return true;
        };
        let Some(lyrics) = &value.lyrics else {
            return true;
        };
        let PreparedContent::NowPlaying(content) = &self.prepared.content else {
            return false;
        };
        let Some(reel) = &content.reel else {
            return false;
        };
        reel.timeline_signature == lyrics.timeline_signature
            && [
                Some(lyrics.current_index),
                lyrics.previous_index(),
                lyrics.next_index(),
            ]
            .into_iter()
            .flatten()
            .all(|index| lyrics.timeline[index].trim().is_empty() || reel.cues.contains_key(&index))
    }

    pub fn visible_lyrics(&self) -> bool {
        self.last_visible_lyrics
    }
}

fn identity_names(value: &NowPlayingPresentation) -> IdentityNames<&str> {
    IdentityNames {
        tracked_output: &value.tracked_output,
        tracked_zone: &value.tracked_zone,
    }
}

fn same_artwork(a: &Presentation, b: &Presentation) -> bool {
    match (a, b) {
        (Presentation::NowPlaying(a), Presentation::NowPlaying(b)) => {
            a.artwork_path == b.artwork_path && a.artwork_revision == b.artwork_revision
        }
        (Presentation::StatusScreen(_), Presentation::StatusScreen(_)) => true,
        _ => false,
    }
}

fn displayed_fields_changed(a: &Presentation, b: &Presentation) -> bool {
    metadata(a) != metadata(b)
        || matches!((a,b), (Presentation::NowPlaying(a), Presentation::NowPlaying(b)) if a.tracked_output != b.tracked_output || a.tracked_zone != b.tracked_zone)
}

fn unfractioned_progress(
    value: &roonscape_renderer::NowPlayingPresentation,
) -> roonscape_renderer::PresentationProgress {
    roonscape_renderer::PresentationProgress {
        fraction: 0.0,
        elapsed: value.elapsed_time().unwrap_or_default(),
        remaining: String::new(),
    }
}
