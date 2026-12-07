use std::sync::Arc;
use std::time::Duration;

use roonscape_renderer::{
    Presentation, PresentationPalette, StatusIndicator, StatusIndicatorEmphasis,
};

use crate::qt_window::{Color, Field, Rect, Scene, Sprite};

use super::{PHASE, phase};

#[derive(Clone, PartialEq)]
enum FieldValue {
    Text(Option<String>),
    Status(StatusIndicator),
    Furniture,
    Absent,
}

impl FieldValue {
    fn matches(&self, field: Field, presentation: &Presentation) -> bool {
        let Presentation::NowPlaying(value) = presentation else {
            return matches!(self, Self::Absent);
        };
        match (field, self) {
            (Field::Title, Self::Text(text)) => *text == value.title,
            (Field::Artist, Self::Text(text)) => *text == value.artist,
            (Field::Album, Self::Text(text)) => *text == value.album,
            (Field::Status, Self::Status(status)) => *status == value.status,
            (Field::Output, Self::Text(Some(text))) => *text == value.tracked_output,
            (Field::Zone, Self::Text(Some(text))) => *text == value.tracked_zone,
            (Field::OutputLabel | Field::ZoneLabel | Field::Separator, Self::Furniture) => true,
            _ => false,
        }
    }
}

impl Field {
    const ALL: [Self; 9] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Status,
        Self::OutputLabel,
        Self::Output,
        Self::ZoneLabel,
        Self::Zone,
        Self::Separator,
    ];

    fn value(self, presentation: &Presentation) -> FieldValue {
        let Presentation::NowPlaying(value) = presentation else {
            return FieldValue::Absent;
        };
        match self {
            Self::Title => FieldValue::Text(value.title.clone()),
            Self::Artist => FieldValue::Text(value.artist.clone()),
            Self::Album => FieldValue::Text(value.album.clone()),
            Self::Status => FieldValue::Status(value.status),
            Self::Output => FieldValue::Text(Some(value.tracked_output.clone())),
            Self::Zone => FieldValue::Text(Some(value.tracked_zone.clone())),
            Self::OutputLabel | Self::ZoneLabel | Self::Separator => FieldValue::Furniture,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Reflow {
    None,
    Retained,
    Replacement,
}

struct FieldState<'window> {
    field: Field,
    displayed: FieldValue,
    target: FieldValue,
    departure: Option<(Duration, f32)>,
    reveal: Option<(Duration, f32)>,
    opacity: f32,
    visible: Vec<Sprite<'window>>,
    movement: Option<(Duration, Vec<Rect>)>,
    reflow: Reflow,
}

pub(crate) struct SelectiveForeground<'window> {
    fields: Vec<FieldState<'window>>,
}

impl<'window> SelectiveForeground<'window> {
    pub fn new(presentation: &Presentation) -> Self {
        Self {
            fields: Field::ALL
                .into_iter()
                .map(|field| FieldState {
                    field,
                    displayed: field.value(presentation),
                    target: field.value(presentation),
                    departure: None,
                    reveal: None,
                    opacity: 1.0,
                    visible: Vec::new(),
                    movement: None,
                    reflow: Reflow::None,
                })
                .collect(),
        }
    }

    /// Receives actual incoming values even while their graphics are preparing.
    pub fn request(&mut self, presentation: &Presentation, now: Duration, animated: bool) {
        for state in &mut self.fields {
            if !animated {
                if !state.target.matches(state.field, presentation)
                    || !state.displayed.matches(state.field, presentation)
                {
                    let target = state.field.value(presentation);
                    state.displayed.clone_from(&target);
                    state.target = target;
                }
                state.departure = None;
                state.reveal = None;
                state.movement = None;
                state.opacity = 1.0;
            } else if !state.target.matches(state.field, presentation) {
                state.target = state.field.value(presentation);
                if state.target == state.displayed {
                    state.departure = None;
                    state.reveal = Some((now, state.opacity));
                } else if state.departure.is_none() {
                    state.departure = Some((now, state.opacity));
                    state.reveal = None;
                }
            }
        }
    }

    pub fn reveal_prepared(&mut self, presentation: &Presentation, now: Duration) {
        // A prepared destination uses one reveal clock for all changed fields.
        if self.fields.iter().any(|state| {
            state.departure.is_some_and(|(start, _)| {
                now.saturating_sub(start) < PHASE
                    || !state.target.matches(state.field, presentation)
            })
        }) {
            return;
        }
        for state in &mut self.fields {
            if state
                .departure
                .is_some_and(|(start, _)| now.saturating_sub(start) >= PHASE)
                && state.target.matches(state.field, presentation)
            {
                state.displayed.clone_from(&state.target);
                state.departure = None;
                state.reveal = Some((now, 0.0));
                state.opacity = 0.0;
                state.movement = None;
                // Incoming and retained bounds follow the same layout motion,
                // preserving the gaps between them while wrapping changes.
                state.reflow = Reflow::Replacement;
            }
        }
    }

    pub fn inherit_for_replacement(&mut self, outgoing: &mut Self, identity_enters: bool) {
        for (incoming, outgoing) in self.fields.iter_mut().zip(&mut outgoing.fields) {
            if !identity_enters || !incoming.field.is_identity() {
                std::mem::swap(incoming, outgoing);
            }
        }
    }

    pub fn reveal_non_identity(&mut self, now: Duration) {
        for state in self
            .fields
            .iter_mut()
            .filter(|state| !state.field.is_identity())
        {
            state.opacity = 0.0;
            state.reveal = Some((now, 0.0));
        }
    }

    pub fn identity_is_visible(&self, now: Duration) -> bool {
        self.fields
            .iter()
            .filter(|state| state.field.is_identity())
            .all(|state| {
                state.departure.is_none()
                    && state.reveal.is_none_or(|(start, _)| now >= start + PHASE)
            })
    }

    pub fn departure_deadline(&self) -> Option<Duration> {
        self.fields
            .iter()
            .filter_map(|state| state.departure.map(|(start, _)| start + PHASE))
            .max()
    }

    pub fn reflow(&mut self) {
        for state in &mut self.fields {
            state.reflow = Reflow::Retained;
        }
    }

    /// The supplied scene contains only prepared content. A departure may finish
    /// before preparation; hold its zero-opacity source until this scene matches
    /// the latest destination. No obsolete destination can pass that gate.
    pub fn apply(
        &mut self,
        scene: &mut Scene<'window>,
        presentation: &Presentation,
        now: Duration,
        animated: bool,
        palette: PresentationPalette,
    ) {
        self.reveal_prepared(presentation, now);
        if self.fields.iter().all(|state| {
            state.departure.is_none()
                && state.reveal.is_none()
                && state.movement.is_none()
                && state.reflow == Reflow::None
                && state.opacity == 1.0
                && state.displayed.matches(state.field, presentation)
        }) {
            // Steady-state fast path: recolor field sprites in place and only
            // refresh retained source snapshots when a field's sprites change.
            let mut counts = [0usize; 9];
            let mut dirty = [false; 9];
            for sprite in &mut scene.sprites {
                let Some(field) = sprite.field else {
                    continue;
                };
                let idx = field_index(field);
                let state = &self.fields[idx];
                let rgb = field_rgb(field, &state.displayed, palette);
                sprite.geometry.color = Color::new(rgb, sprite.geometry.color.alpha);
                let pos = counts[idx];
                counts[idx] += 1;
                if !dirty[idx]
                    && state
                        .visible
                        .get(pos)
                        .is_none_or(|prev| !sprite_snapshot_matches(prev, sprite))
                {
                    dirty[idx] = true;
                }
            }
            for (idx, state) in self.fields.iter_mut().enumerate() {
                if counts[idx] != state.visible.len() {
                    dirty[idx] = true;
                }
                if dirty[idx] {
                    state.visible.clear();
                }
            }
            if dirty.iter().any(|&d| d) {
                for sprite in &scene.sprites {
                    let Some(field) = sprite.field else {
                        continue;
                    };
                    let idx = field_index(field);
                    if dirty[idx] {
                        self.fields[idx].visible.push(sprite.clone());
                    }
                }
            }
            return;
        }
        let departing = self.fields.iter().any(|state| state.departure.is_some());
        for state in &mut self.fields {
            let mut incoming = Vec::new();
            scene.sprites.retain(|sprite| {
                if sprite.field == Some(state.field) {
                    incoming.push(sprite.clone());
                    false
                } else {
                    true
                }
            });
            if let Some((start, from)) = state.departure {
                state.opacity = from * (1.0 - phase(now, start, PHASE) as f32);
            }
            if let Some((start, from)) = state.reveal {
                let amount = phase(now, start, PHASE) as f32;
                state.opacity = from + (1.0 - from) * amount;
                if amount == 1.0 {
                    state.reveal = None;
                }
            }
            let holding = state.departure.is_some()
                || !state.displayed.matches(state.field, presentation)
                || (departing && state.reflow == Reflow::Retained);
            if holding {
                // Retain the shaped source with its intrinsic alpha. Colors
                // still follow the live graphics blend during departure.
                incoming = state.visible.clone();
            } else if state.reflow != Reflow::None {
                if animated && state.visible.len() == incoming.len() {
                    state.movement = Some((
                        now,
                        state
                            .visible
                            .iter()
                            .zip(&incoming)
                            .map(|(source, destination)| {
                                let source = source.geometry.bounds;
                                if state.reflow == Reflow::Replacement {
                                    fit_replacement(source, destination.geometry.bounds)
                                } else {
                                    source
                                }
                            })
                            .collect(),
                    ));
                }
                state.reflow = Reflow::None;
            }
            if !holding && let Some((start, bounds)) = &state.movement {
                let amount = phase(now, *start, PHASE) as f32;
                for (sprite, source) in incoming.iter_mut().zip(bounds) {
                    sprite.geometry.bounds = mix_rect(*source, sprite.geometry.bounds, amount);
                }
                if amount == 1.0 {
                    state.movement = None;
                }
            }
            let rgb = field_rgb(state.field, &state.displayed, palette);
            for sprite in &mut incoming {
                sprite.geometry.color = Color::new(rgb, sprite.geometry.color.alpha);
            }
            state.visible.clone_from(&incoming);
            for sprite in &mut incoming {
                sprite.geometry.color.alpha *= state.opacity;
            }
            scene.sprites.extend(incoming);
        }
    }

    pub fn active(&self) -> bool {
        self.fields.iter().any(|state| {
            state.departure.is_some() || state.reveal.is_some() || state.movement.is_some()
        })
    }
}

fn field_index(field: Field) -> usize {
    match field {
        Field::Title => 0,
        Field::Artist => 1,
        Field::Album => 2,
        Field::Status => 3,
        Field::OutputLabel => 4,
        Field::Output => 5,
        Field::ZoneLabel => 6,
        Field::Zone => 7,
        Field::Separator => 8,
    }
}

fn field_rgb(
    field: Field,
    displayed: &FieldValue,
    palette: PresentationPalette,
) -> roonscape_renderer::Rgb {
    match field {
        Field::Title => palette.primary_text,
        Field::Artist | Field::Album => palette.secondary_text,
        Field::Output | Field::Zone => palette.identity_name_text(),
        Field::OutputLabel | Field::ZoneLabel | Field::Separator => palette.muted_text,
        Field::Status => match displayed {
            FieldValue::Status(status)
                if status.emphasis == StatusIndicatorEmphasis::MutedAccent =>
            {
                palette.status_muted_accent
            }
            _ => palette.accent,
        },
    }
}

fn sprite_snapshot_matches(a: &Sprite<'_>, b: &Sprite<'_>) -> bool {
    let rect_eq = |r1: Rect, r2: Rect| {
        r1.x == r2.x && r1.y == r2.y && r1.width == r2.width && r1.height == r2.height
    };
    let color_eq = |c1: Color, c2: Color| {
        c1.red == c2.red && c1.green == c2.green && c1.blue == c2.blue && c1.alpha == c2.alpha
    };
    let tex_eq = |t1: &Option<crate::qt_window::Texture<'_>>,
                  t2: &Option<crate::qt_window::Texture<'_>>| {
        t1.as_ref().map(|t| t.identity()) == t2.as_ref().map(|t| t.identity())
    };
    let tiles_eq = match (&a.tiles, &b.tiles) {
        (None, None) => true,
        (Some(ta), Some(tb)) => Arc::ptr_eq(ta, tb),
        _ => false,
    };
    let (ga, gb) = (&a.geometry, &b.geometry);
    rect_eq(ga.bounds, gb.bounds)
        && rect_eq(ga.uv, gb.uv)
        && rect_eq(ga.clip, gb.clip)
        && color_eq(ga.color, gb.color)
        && color_eq(ga.secondary, gb.secondary)
        && ga.radius == gb.radius
        && ga.angle == gb.angle
        && ga.fade_top == gb.fade_top
        && ga.fade_top_origin == gb.fade_top_origin
        && ga.fade_bottom == gb.fade_bottom
        && ga.dimming == gb.dimming
        && ga.kind == gb.kind
        && tex_eq(&a.texture, &b.texture)
        && tex_eq(&a.foreground, &b.foreground)
        && tiles_eq
}

fn mix_rect(a: Rect, b: Rect, amount: f32) -> Rect {
    let mix = |a, b| a + (b - a) * amount;
    Rect::new(
        mix(a.x, b.x),
        mix(a.y, b.y),
        mix(a.width, b.width),
        mix(a.height, b.height),
    )
}

// Fit a replacement into its source slot without stretching its letterforms.
// Keeping the lower edge preserves clearance from the next retained field.
fn fit_replacement(source: Rect, destination: Rect) -> Rect {
    let scale = (source.width / destination.width.max(1.0))
        .min(source.height / destination.height.max(1.0));
    Rect::new(
        source.x,
        source.y + source.height - destination.height * scale,
        destination.width * scale,
        destination.height * scale,
    )
}
