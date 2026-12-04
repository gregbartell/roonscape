use std::time::Duration;

use crate::{Availability, PresentationBehavior};

const HOLD: Duration = Duration::from_secs(10);
const FADE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
pub enum IdentityRowVisibility {
    Visible,
    Held { until: Duration },
    Fading { opacity: f32 },
    Hidden,
}

impl IdentityRowVisibility {
    pub fn opacity(self) -> f32 {
        match self {
            Self::Visible | Self::Held { .. } => 1.0,
            Self::Fading { opacity } => opacity,
            Self::Hidden => 0.0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct IdentityNames<T> {
    pub tracked_output: T,
    pub tracked_zone: T,
}

#[derive(Clone)]
pub struct NowPlayingIdentityRow {
    behavior: PresentationBehavior,
    displayed_names: Option<IdentityNames<String>>,
    show_on_recovery: bool,
    hold_until: Option<Duration>,
}

impl NowPlayingIdentityRow {
    pub fn new(behavior: PresentationBehavior) -> Self {
        Self {
            behavior,
            displayed_names: None,
            show_on_recovery: false,
            hold_until: None,
        }
    }

    pub fn observe_availability(&mut self, availability: Availability) {
        self.show_on_recovery |= availability != Availability::Available;
    }

    pub fn visibility_at(
        &mut self,
        now: Duration,
        animated: bool,
        displayed_names: Option<IdentityNames<&str>>,
    ) -> IdentityRowVisibility {
        if self.behavior == PresentationBehavior::StaticFixture {
            return IdentityRowVisibility::Visible;
        }

        if let Some(names) = displayed_names
            && (self.show_on_recovery
                || self.displayed_names.as_ref().is_none_or(|previous| {
                    previous.tracked_output != names.tracked_output
                        || previous.tracked_zone != names.tracked_zone
                }))
        {
            self.displayed_names = Some(IdentityNames {
                tracked_output: names.tracked_output.to_owned(),
                tracked_zone: names.tracked_zone.to_owned(),
            });
            self.show_on_recovery = false;
            self.hold_until = Some(now + HOLD);
        }

        let Some(until) = self.hold_until else {
            return IdentityRowVisibility::Hidden;
        };
        if now < until {
            return IdentityRowVisibility::Held { until };
        }
        let elapsed = now - until;
        if animated && elapsed < FADE {
            return IdentityRowVisibility::Fading {
                opacity: 1.0 - elapsed.as_secs_f32() / FADE.as_secs_f32(),
            };
        }

        self.hold_until = None;
        IdentityRowVisibility::Hidden
    }
}
