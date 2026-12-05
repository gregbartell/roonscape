use std::time::Duration;

use crate::PresentationBehavior;

const HOLD: Duration = Duration::from_secs(10);
const FADE_OUT: Duration = Duration::from_millis(500);
const SLIDE: Duration = Duration::from_millis(500);
const FADE_IN: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub enum IdentityRowVisibility {
    Visible,
    Held { until: Duration },
    Fading { opacity: f32 },
    Sliding { progress: f64 },
    Hidden,
}

impl IdentityRowVisibility {
    pub fn opacity(self) -> f32 {
        match self {
            Self::Visible | Self::Held { .. } => 1.0,
            Self::Fading { opacity } => opacity,
            Self::Sliding { .. } | Self::Hidden => 0.0,
        }
    }

    pub fn lowered_fraction(self) -> f32 {
        match self {
            Self::Hidden => 1.0,
            Self::Sliding { progress } => {
                let eased = if progress < 0.5 {
                    4.0 * progress.powi(3)
                } else {
                    1.0 - 4.0 * (1.0 - progress).powi(3)
                };
                eased as f32
            }
            _ => 0.0,
        }
    }

    pub fn is_animating(self) -> bool {
        matches!(self, Self::Fading { .. } | Self::Sliding { .. })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IdentityNames<T> {
    pub tracked_output: T,
    pub tracked_zone: T,
}

impl IdentityNames<String> {
    fn borrowed(&self) -> IdentityNames<&str> {
        IdentityNames {
            tracked_output: &self.tracked_output,
            tracked_zone: &self.tracked_zone,
        }
    }
}

#[derive(Clone, Copy)]
enum Phase {
    AwaitingVisibleNames,
    Held {
        until: Duration,
    },
    Showing {
        raised_at: Duration,
        visible_at: Duration,
    },
    Hidden,
}

#[derive(Clone)]
pub struct NowPlayingIdentityRow {
    behavior: PresentationBehavior,
    names: Option<IdentityNames<String>>,
    entering: bool,
    phase: Phase,
}

impl NowPlayingIdentityRow {
    pub fn new(behavior: PresentationBehavior) -> Self {
        Self {
            behavior,
            names: None,
            entering: true,
            phase: Phase::Hidden,
        }
    }

    pub fn observe_status_screen(&mut self) {
        self.entering = true;
    }

    pub fn entry_pending(&self) -> bool {
        self.entering
    }

    pub fn observe_live_names(&mut self, now: Duration, names: IdentityNames<&str>) {
        if !self.entering && self.behavior != PresentationBehavior::StaticFixture {
            self.retarget(now, true, names);
        }
    }

    pub fn update_visibility(
        &mut self,
        now: Duration,
        animated: bool,
        visible_names: Option<IdentityNames<&str>>,
    ) -> IdentityRowVisibility {
        if self.behavior == PresentationBehavior::StaticFixture {
            return IdentityRowVisibility::Visible;
        }
        if let Some(names) = visible_names {
            self.retarget(now, animated, names);
        }
        let visibility = self.advance_visibility(now, animated);
        if matches!(self.phase, Phase::AwaitingVisibleNames) && visible_names.is_some() {
            let until = now + HOLD;
            self.phase = Phase::Held { until };
            return IdentityRowVisibility::Held { until };
        }
        visibility
    }

    fn retarget(&mut self, now: Duration, animated: bool, names: IdentityNames<&str>) {
        if !self.entering && self.names.as_ref().map(IdentityNames::borrowed) == Some(names) {
            return;
        }
        let visibility = self.advance_visibility(now, animated);
        if self.entering || !animated || visibility.opacity() == 1.0 {
            self.phase = Phase::AwaitingVisibleNames;
        } else if !matches!(self.phase, Phase::Showing { .. }) {
            let (slide, fade) = match visibility {
                IdentityRowVisibility::Hidden => (SLIDE, FADE_IN),
                IdentityRowVisibility::Sliding { progress } => (SLIDE.mul_f64(progress), FADE_IN),
                _ => (Duration::ZERO, FADE_IN.mul_f32(1.0 - visibility.opacity())),
            };
            let raised_at = now + slide;
            self.phase = Phase::Showing {
                raised_at,
                visible_at: raised_at + fade,
            };
        }
        self.names = Some(IdentityNames {
            tracked_output: names.tracked_output.to_owned(),
            tracked_zone: names.tracked_zone.to_owned(),
        });
        self.entering = false;
    }

    fn advance_visibility(&mut self, now: Duration, animated: bool) -> IdentityRowVisibility {
        if let Phase::Showing {
            raised_at,
            visible_at,
        } = self.phase
        {
            if animated && now < raised_at {
                return IdentityRowVisibility::Sliding {
                    progress: (raised_at - now).div_duration_f64(SLIDE),
                };
            }
            if animated && now < visible_at {
                return IdentityRowVisibility::Fading {
                    opacity: 1.0 - (visible_at - now).div_duration_f32(FADE_IN),
                };
            }
            self.phase = Phase::AwaitingVisibleNames;
        }

        if matches!(self.phase, Phase::AwaitingVisibleNames) {
            return IdentityRowVisibility::Visible;
        }
        if let Phase::Held { until } = self.phase {
            if now < until {
                return IdentityRowVisibility::Held { until };
            }
            let elapsed = now - until;
            if animated && elapsed < FADE_OUT {
                return IdentityRowVisibility::Fading {
                    opacity: 1.0 - elapsed.div_duration_f32(FADE_OUT),
                };
            }
            if animated && elapsed < FADE_OUT + SLIDE {
                return IdentityRowVisibility::Sliding {
                    progress: (elapsed - FADE_OUT).div_duration_f64(SLIDE),
                };
            }
        }

        self.phase = Phase::Hidden;
        IdentityRowVisibility::Hidden
    }
}
