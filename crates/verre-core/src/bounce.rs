use std::f32::consts::PI;

// How often an icon jumps while its app is still starting
const MAX_JUMPS: u32 = 6;
const STRETCH: f32 = 0.06;

#[derive(Debug, Clone, Copy)]
enum Step {
    Ground { secs: f32, squash: f32 },
    Air { secs: f32, height: f32 },
}

impl Step {
    fn secs(self) -> f32 {
        match self {
            Self::Ground { secs, .. } | Self::Air { secs, .. } => secs,
        }
    }
}

const JUMP: [Step; 2] = [
    Step::Ground {
        secs: 0.09,
        squash: 0.12,
    },
    Step::Air {
        secs: 0.4,
        height: 1.0,
    },
];
// Air times follow the square root of the height, so gravity feels the same in every jump
const REBOUND: [Step; 5] = [
    Step::Ground {
        secs: 0.09,
        squash: 0.12,
    },
    Step::Air {
        secs: 0.21,
        height: 0.28,
    },
    Step::Ground {
        secs: 0.07,
        squash: 0.05,
    },
    Step::Air {
        secs: 0.1,
        height: 0.06,
    },
    Step::Ground {
        secs: 0.07,
        squash: 0.02,
    },
];

// Lift is a share of the jump height, squash is positive when flattened and negative when stretched
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub lift: f32,
    pub squash: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Bounce {
    since: f32,
    jumps: u32,
    rebound: bool,
}

impl Bounce {
    fn steps(&self) -> &'static [Step] {
        if self.rebound {
            &REBOUND
        } else {
            &JUMP
        }
    }

    // Jumps again on every landing until the app is open, then rebounds and returns false at rest
    pub fn advance(&mut self, now: f32, open: bool) -> bool {
        loop {
            let end = self.since + self.steps().iter().map(|s| s.secs()).sum::<f32>();
            if now < end {
                return true;
            }
            if self.rebound {
                return false;
            }
            self.since = end;
            self.jumps += 1;
            self.rebound = open || self.jumps >= MAX_JUMPS;
        }
    }

    pub fn pose(&self, now: f32) -> Pose {
        let mut t = now - self.since;
        for step in self.steps() {
            if t >= step.secs() {
                t -= step.secs();
                continue;
            }
            let t = t.max(0.0) / step.secs();
            return match *step {
                Step::Ground { squash, .. } => Pose {
                    lift: 0.0,
                    squash: squash * (PI * t).sin(),
                },
                Step::Air { height, .. } => Pose {
                    lift: height * 4.0 * t * (1.0 - t),
                    squash: -STRETCH * height * (2.0 * PI * t).sin().powi(2),
                },
            };
        }
        Pose::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(open_after: f32) -> (f32, u32) {
        let mut bounce = Bounce::default();
        let mut now = 0.0;
        while bounce.advance(now, now >= open_after) {
            now += 0.004;
        }
        assert_eq!(bounce.pose(now), Pose::default());
        (now, bounce.jumps)
    }

    #[test]
    fn jumps_once_for_an_open_app() {
        let (secs, jumps) = run(0.0);
        assert_eq!(jumps, 1);
        assert!((1.0..1.1).contains(&secs));
    }

    #[test]
    fn keeps_jumping_until_the_window_is_there() {
        assert_eq!(run(1.2).1, 3);
        assert_eq!(run(f32::MAX).1, MAX_JUMPS);
    }

    #[test]
    fn moves_without_steps() {
        let mut bounce = Bounce::default();
        let (mut now, mut last, mut peak) = (0.0, Pose::default(), 0.0f32);
        while bounce.advance(now, true) {
            let pose = bounce.pose(now);
            assert!((pose.lift - last.lift).abs() < 0.02);
            assert!((pose.squash - last.squash).abs() < 0.01);
            peak = peak.max(pose.lift);
            last = pose;
            now += 0.001;
        }
        assert!(last.lift < 0.02 && peak > 0.99);
    }
}
