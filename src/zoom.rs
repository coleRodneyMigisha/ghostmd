//! Font zoom as a whole-point offset from the configured size (D-029). Pure.

pub const MIN: f64 = 6.0;
pub const MAX: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    base: f64,
    delta: i32,
}

impl Zoom {
    pub fn new(base: f64, delta: i32) -> Zoom {
        Zoom { base, delta }
    }

    pub fn base(&self) -> f64 {
        self.base
    }

    pub fn delta(&self) -> i32 {
        self.delta
    }

    /// The configured size untouched while there is no zoom; otherwise clamped to 6..48.
    pub fn size(&self) -> f64 {
        if self.delta == 0 { self.base } else { (self.base + self.delta as f64).clamp(MIN, MAX) }
    }

    /// One 1 pt step (`dir` > 0 grows, < 0 shrinks). False when already at the limit.
    pub fn step(&mut self, dir: i32) -> bool {
        let cur = self.size();
        let target = (cur + dir.signum() as f64).clamp(MIN, MAX);
        if (target - cur).abs() < f64::EPSILON {
            return false;
        }
        self.delta = (target - self.base).round() as i32;
        true
    }

    /// Back to the configured size. False when there was no zoom.
    pub fn reset(&mut self) -> bool {
        std::mem::replace(&mut self.delta, 0) != 0
    }

    /// The configured size changed (config reload): a different base drops the zoom,
    /// the owner's explicit choice wins. An unchanged base keeps it. True if it dropped.
    pub fn rebase(&mut self, base: f64) -> bool {
        let changed = (base - self.base).abs() > f64::EPSILON;
        self.base = base;
        if changed { self.reset() } else { false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_of_one_point() {
        let mut z = Zoom::new(13.0, 0);
        assert_eq!(z.size(), 13.0);
        assert!(z.step(1) && z.size() == 14.0 && z.delta() == 1);
        assert!(z.step(1) && z.size() == 15.0);
        assert!(z.step(-1) && z.step(-1) && z.step(-1) && z.size() == 12.0 && z.delta() == -1);
        assert!(z.reset() && z.size() == 13.0 && !z.reset());
    }

    #[test]
    fn clamps_to_6_and_48() {
        let mut z = Zoom::new(13.0, 0);
        for _ in 0..100 { z.step(-1); }
        assert_eq!(z.size(), 6.0);
        assert!(!z.step(-1), "at the minimum");
        for _ in 0..100 { z.step(1); }
        assert_eq!(z.size(), 48.0);
        assert!(!z.step(1), "at the maximum");
        assert_eq!(Zoom::new(13.0, 500).size(), 48.0);
        assert_eq!(Zoom::new(13.0, -500).size(), 6.0);
        // a configured size outside the zoom range is left alone until zooming
        assert_eq!(Zoom::new(60.0, 0).size(), 60.0);
        let mut big = Zoom::new(60.0, 0);
        assert!(big.step(-1) && big.size() == 48.0);
    }

    #[test]
    fn fractional_base_keeps_fractions() {
        let mut z = Zoom::new(10.5, 0);
        z.step(1);
        assert_eq!(z.size(), 11.5);
    }

    #[test]
    fn rebase_rule() {
        let mut z = Zoom::new(13.0, 3);
        assert!(!z.rebase(13.0) && z.size() == 16.0, "same base keeps the zoom");
        assert!(z.rebase(15.0) && z.size() == 15.0 && z.delta() == 0, "new base resets it");
    }
}
