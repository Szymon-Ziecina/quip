//! Time-based value animation, independent of the frame rate.

/// A cubic Bézier easing curve with a duration. The values match the Caelestia shell.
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

/// Linear timing for the staggered list entrance: eight rows 20 ms apart, 150 ms each.
pub const LIST: Curve = Curve { p: [0.0, 0.0, 1.0, 1.0], ms: 290.0 };
/// Transition between colour schemes.
pub const THEME: Curve = Curve { p: [0.34, 0.80, 0.34, 1.00], ms: 400.0 };

impl Curve {
    pub fn length(&self) -> f64 {
        self.ms
    }

    fn axis(a: f64, b: f64, s: f64) -> f64 {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    }

    /// Progress at the relative time `t` (0 to 1). The result may overshoot 1.
    fn progress(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        // x(s) is monotonic, so it can be inverted by bisection.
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
    start: i64, // frame clock time in microseconds
    curve: Curve,
    /// Additional initial velocity in units per second, for a smooth transition when the target changes mid-animation.
    velocity_correction: f64,
}

/// An animated number.
#[derive(Clone, Copy, Debug)]
pub struct AnimatedValue {
    to: f64,
    run: Option<Run>,
}

impl AnimatedValue {
    pub fn new(value: f64) -> Self {
        Self { to: value, run: None }
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    pub fn is_animating(&self) -> bool {
        self.run.is_some()
    }

    pub fn set(&mut self, value: f64) {
        *self = Self::new(value);
    }

    /// Animates to a new target, keeping the current value and velocity.
    pub fn animate_to(&mut self, to: f64, curve: Curve, now: i64) {
        if to == self.to {
            return;
        }
        let from = self.value_at(now);
        let velocity = self.velocity(now);
        let mut run = Run { from, start: now, curve, velocity_correction: 0.0 };
        if velocity != 0.0 {
            let fresh = Self { to, run: Some(run) };
            run.velocity_correction = velocity - fresh.velocity(now);
        }
        *self = Self { to, run: Some(run) };
    }

    pub fn value_at(&self, now: i64) -> f64 {
        let Some(r) = self.run else { return self.to };
        let total = r.curve.ms / 1000.0;
        let t = (now - r.start).max(0) as f64 / 1e6;
        if t >= total {
            return self.to;
        }
        let u = t / total;
        r.from + (self.to - r.from) * r.curve.progress(u) + r.velocity_correction * t * (1.0 - u).powi(3)
    }

    /// Velocity in units per second.
    fn velocity(&self, now: i64) -> f64 {
        if self.run.is_none() {
            return 0.0;
        }
        const STEP: i64 = 200;
        (self.value_at(now + STEP) - self.value_at(now)) / (STEP as f64 / 1e6)
    }

    /// Clears a finished animation. Returns whether it is still running.
    pub fn finish_if_done(&mut self, now: i64) -> bool {
        if let Some(r) = self.run
            && (now - r.start) as f64 / 1000.0 >= r.curve.ms
        {
            self.run = None;
        }
        self.is_animating()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Curve; 5] = [FAST_SPATIAL, DEFAULT_SPATIAL, FAST_EFFECTS, DEFAULT_EFFECTS, LEAVING];

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for c in ALL {
            assert_eq!(c.progress(0.0), 0.0);
            assert_eq!(c.progress(1.0), 1.0);
            assert!(c.progress(0.0001).abs() < 0.01 && (c.progress(0.9999) - 1.0).abs() < 0.01);
        }
    }

    #[test]
    fn only_spatial_curves_overshoot() {
        let peak = |c: Curve| (0..1000).map(|i| c.progress(i as f64 / 1000.0)).fold(0.0, f64::max);
        assert!(peak(FAST_SPATIAL) > 1.02 && peak(FAST_SPATIAL) < 1.25);
        assert!(peak(DEFAULT_SPATIAL) > 1.0);
        for c in [FAST_EFFECTS, DEFAULT_EFFECTS, LEAVING] {
            assert!(peak(c) <= 1.0001);
        }
    }

    #[test]
    fn a_new_target_keeps_place_and_speed() {
        let mut a = AnimatedValue::new(0.0);
        a.animate_to(100.0, DEFAULT_SPATIAL, 0);
        let (at, velocity) = (a.value_at(80_000), a.velocity(80_000));
        a.animate_to(40.0, DEFAULT_SPATIAL, 80_000);
        assert!((a.value_at(80_000) - at).abs() < 1e-9);
        assert!((a.velocity(80_000) - velocity).abs() < velocity.abs() * 0.02);
        assert_eq!(a.value_at(10_000_000), 40.0);
    }

    #[test]
    fn settles_at_the_target() {
        let mut a = AnimatedValue::new(5.0);
        a.animate_to(6.0, FAST_EFFECTS, 0);
        assert!(a.finish_if_done(100_000));
        assert!(!a.finish_if_done(150_000));
        assert_eq!(a.value_at(150_000), 6.0);
    }
}
