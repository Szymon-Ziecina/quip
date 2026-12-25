//! Animated values that run by time, not by frame count.

/// A cubic Bézier easing curve with its duration. These are Caelestia's own.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    p: [f64; 4],
    ms: f64,
}

pub const FAST_SPATIAL: Curve = Curve { p: [0.42, 1.67, 0.21, 0.90], ms: 350.0 };
pub const DEFAULT_SPATIAL: Curve = Curve { p: [0.38, 1.21, 0.22, 1.00], ms: 500.0 };
pub const FAST_EFFECTS: Curve = Curve { p: [0.31, 0.94, 0.34, 1.00], ms: 150.0 };
pub const DEFAULT_EFFECTS: Curve = Curve { p: [0.34, 0.80, 0.34, 1.00], ms: 200.0 };
pub const LEAVING: Curve = Curve { p: [0.30, 0.00, 0.80, 0.15], ms: 200.0 };

/// Even, for things that keep their own timing: eight rows 20 ms apart, 150 ms each.
pub const LIST: Curve = Curve { p: [0.0, 0.0, 1.0, 1.0], ms: 290.0 };
/// Wallpaper colours change slowly enough to be pleasant.
pub const THEME: Curve = Curve { p: [0.34, 0.80, 0.34, 1.00], ms: 400.0 };

impl Curve {
    pub fn length(&self) -> f64 {
        self.ms
    }

    fn axis(a: f64, b: f64, s: f64) -> f64 {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    }

    /// Progress for the elapsed share of time `t`, both 0..1 (progress may overshoot).
    fn at(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        // x(s) only ever rises, so halving the interval always finds it.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if Self::axis(self.p[0], self.p[2], mid) < t { lo = mid } else { hi = mid }
        }
        Self::axis(self.p[1], self.p[3], (lo + hi) / 2.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Run {
    from: f64,
    start: i64, // frame clock time, microseconds
    curve: Curve,
    /// Extra starting speed (units per second), so a moving value never jerks when it gets a new target.
    push: f64,
}

/// One animated number.
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    to: f64,
    run: Option<Run>,
}

impl Anim {
    pub fn new(value: f64) -> Self {
        Self { to: value, run: None }
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    pub fn moving(&self) -> bool {
        self.run.is_some()
    }

    pub fn jump(&mut self, value: f64) {
        *self = Self::new(value);
    }

    /// Head for a new target from the current value and speed.
    pub fn go(&mut self, to: f64, curve: Curve, now: i64) {
        if to == self.to {
            return;
        }
        let from = self.at(now);
        let speed = self.speed(now);
        let mut run = Run { from, start: now, curve, push: 0.0 };
        if speed != 0.0 {
            let fresh = Self { to, run: Some(run) };
            run.push = speed - fresh.speed(now);
        }
        *self = Self { to, run: Some(run) };
    }

    pub fn at(&self, now: i64) -> f64 {
        let Some(r) = self.run else { return self.to };
        let total = r.curve.ms / 1000.0;
        let t = (now - r.start).max(0) as f64 / 1e6;
        if t >= total {
            return self.to;
        }
        let u = t / total;
        r.from + (self.to - r.from) * r.curve.at(u) + r.push * t * (1.0 - u).powi(3)
    }

    /// Units per second.
    fn speed(&self, now: i64) -> f64 {
        if self.run.is_none() {
            return 0.0;
        }
        const STEP: i64 = 200;
        (self.at(now + STEP) - self.at(now)) / (STEP as f64 / 1e6)
    }

    /// Drop a finished run. Returns true while still moving.
    pub fn settle(&mut self, now: i64) -> bool {
        if let Some(r) = self.run
            && (now - r.start) as f64 / 1000.0 >= r.curve.ms
        {
            self.run = None;
        }
        self.moving()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Curve; 5] = [FAST_SPATIAL, DEFAULT_SPATIAL, FAST_EFFECTS, DEFAULT_EFFECTS, LEAVING];

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for c in ALL {
            assert_eq!(c.at(0.0), 0.0);
            assert_eq!(c.at(1.0), 1.0);
            assert!(c.at(0.0001).abs() < 0.01 && (c.at(0.9999) - 1.0).abs() < 0.01);
        }
    }

    #[test]
    fn only_spatial_curves_overshoot() {
        let peak = |c: Curve| (0..1000).map(|i| c.at(i as f64 / 1000.0)).fold(0.0, f64::max);
        assert!(peak(FAST_SPATIAL) > 1.02 && peak(FAST_SPATIAL) < 1.25);
        assert!(peak(DEFAULT_SPATIAL) > 1.0);
        for c in [FAST_EFFECTS, DEFAULT_EFFECTS, LEAVING] {
            assert!(peak(c) <= 1.0001);
        }
    }

    #[test]
    fn a_new_target_keeps_place_and_speed() {
        let mut a = Anim::new(0.0);
        a.go(100.0, DEFAULT_SPATIAL, 0);
        let (at, speed) = (a.at(80_000), a.speed(80_000));
        a.go(40.0, DEFAULT_SPATIAL, 80_000);
        assert!((a.at(80_000) - at).abs() < 1e-9);
        assert!((a.speed(80_000) - speed).abs() < speed.abs() * 0.02);
        assert_eq!(a.at(10_000_000), 40.0);
    }

    #[test]
    fn settles_at_the_target() {
        let mut a = Anim::new(5.0);
        a.go(6.0, FAST_EFFECTS, 0);
        assert!(a.settle(100_000));
        assert!(!a.settle(150_000));
        assert_eq!(a.at(150_000), 6.0);
    }
}
