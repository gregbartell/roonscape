use std::time::Duration;

const ACTIVITY_TIME_CONSTANT_SECONDS: f64 = 0.30;
const SETTLED_ACTIVITY: f64 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PigmentCurrentsSample {
    pub animated_time: Duration,
    pub live: f32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PigmentCurrentsMotion {
    seconds: f64,
    live: f64,
    playback_active_at_last_sample: bool,
}

impl PigmentCurrentsMotion {
    pub(super) fn sample(
        &mut self,
        elapsed: Duration,
        playback_active_now: bool,
        animated: bool,
    ) -> Option<PigmentCurrentsSample> {
        if !animated {
            self.live = 0.0;
            self.playback_active_at_last_sample = false;
            return None;
        }

        let elapsed = elapsed.as_secs_f64();
        let target = if self.playback_active_at_last_sample {
            1.0
        } else {
            0.0
        };
        let distance = self.live - target;
        let ease = -(-elapsed / ACTIVITY_TIME_CONSTANT_SECONDS).exp_m1();
        self.seconds += target * elapsed + distance * ACTIVITY_TIME_CONSTANT_SECONDS * ease;
        self.live -= distance * ease;
        if (self.live - target).abs() < SETTLED_ACTIVITY {
            self.live = target;
        }
        self.playback_active_at_last_sample = playback_active_now;
        Some(PigmentCurrentsSample {
            animated_time: Duration::from_secs_f64(self.seconds),
            live: self.live as f32,
        })
    }

    pub(super) fn active(self) -> bool {
        self.playback_active_at_last_sample || self.live > 0.0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn deceleration_covers_the_same_animated_time_after_a_delayed_frame() {
        use super::{Duration, PigmentCurrentsMotion};

        let mut motion = PigmentCurrentsMotion::default();
        motion.sample(Duration::ZERO, true, true);
        motion.sample(Duration::from_secs(3), false, true);
        let mut delayed = motion;
        let expected = delayed.sample(Duration::from_secs(1), false, true).unwrap();
        let mut actual = None;
        for _ in 0..100 {
            actual = motion.sample(Duration::from_millis(10), false, true);
        }
        assert_eq!(actual, Some(expected));
    }
}
