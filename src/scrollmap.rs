//! Maps between source lines and read-view buffer lines (no GTK).
//! The renderer records anchor points (source line, buffer line) at block
//! starts and ends; positions between anchors are interpolated. This is
//! approximate by design (R3 in BUILD_PLAN).

#[derive(Default, Clone, Debug)]
pub struct ScrollMap {
    pts: Vec<(u32, u32)>,
}

impl ScrollMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an anchor. Ignored unless both coordinates are non-decreasing and
    /// at least one advances, so the map stays monotonic.
    pub fn push(&mut self, src: u32, buf: u32) {
        if let Some(&(s, b)) = self.pts.last() {
            if src < s || buf < b || (src == s && buf == b) {
                return;
            }
            if src == s {
                return; // keep the first buffer line for a source line
            }
        }
        self.pts.push((src, buf));
    }

    fn interp(pts: &[(u32, u32)], x: u32, key: impl Fn(&(u32, u32)) -> (u32, u32)) -> u32 {
        // key returns (from, to) for a point.
        if pts.is_empty() {
            return x;
        }
        let first = key(&pts[0]);
        if x <= first.0 {
            return first.1.saturating_sub(first.0 - x);
        }
        // last index with from <= x
        let i = pts.partition_point(|p| key(p).0 <= x) - 1;
        let (f0, t0) = key(&pts[i]);
        match pts.get(i + 1).map(&key) {
            Some((f1, t1)) if f1 > f0 => {
                let num = (x - f0) as u64 * (t1.saturating_sub(t0)) as u64;
                t0 + (num / (f1 - f0) as u64) as u32
            }
            _ => t0 + (x - f0),
        }
    }

    pub fn to_buf(&self, src_line: u32) -> u32 {
        Self::interp(&self.pts, src_line, |p| (p.0, p.1))
    }

    pub fn to_src(&self, buf_line: u32) -> u32 {
        // buffer coordinate may repeat; use a monotonic copy keyed on buffer.
        if self.pts.is_empty() {
            return buf_line;
        }
        let first = self.pts[0];
        if buf_line <= first.1 {
            return first.0;
        }
        let i = self.pts.partition_point(|p| p.1 <= buf_line) - 1;
        let (s0, b0) = self.pts[i];
        match self.pts.get(i + 1) {
            Some(&(s1, b1)) if b1 > b0 => s0 + (((buf_line - b0) as u64 * (s1 - s0) as u64) / (b1 - b0) as u64) as u32,
            _ => s0 + (buf_line - b0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> ScrollMap {
        let mut m = ScrollMap::new();
        // heading at src 0 -> buf 0; paragraph src 2..4 -> buf 2..3; code src 6..16 -> buf 5..15
        for (s, b) in [(0, 0), (2, 2), (4, 3), (6, 5), (16, 15), (18, 17)] {
            m.push(s, b);
        }
        m
    }

    #[test]
    fn exact_anchors() {
        let m = map();
        assert_eq!(m.to_buf(0), 0);
        assert_eq!(m.to_buf(6), 5);
        assert_eq!(m.to_src(5), 6);
        assert_eq!(m.to_src(15), 16);
    }

    #[test]
    fn interpolates_inside_blocks() {
        let m = map();
        assert_eq!(m.to_buf(11), 10); // middle of the code block
        assert_eq!(m.to_src(10), 11);
        assert_eq!(m.to_buf(3), 2); // 1 of 2 source lines into a 1-line paragraph
    }

    #[test]
    fn beyond_last_anchor_is_offset() {
        let m = map();
        assert_eq!(m.to_buf(25), 24);
        assert_eq!(m.to_src(24), 25);
    }

    #[test]
    fn round_trip_is_close() {
        let m = map();
        for s in 0..30 {
            let back = m.to_src(m.to_buf(s));
            assert!(back.abs_diff(s) <= 2, "src {s} came back as {back}");
        }
    }

    #[test]
    fn empty_map_is_identity_and_non_monotonic_ignored() {
        let e = ScrollMap::new();
        assert_eq!(e.to_buf(7), 7);
        assert_eq!(e.to_src(7), 7);
        let mut m = ScrollMap::new();
        m.push(5, 5);
        m.push(3, 9); // goes backwards in src: ignored
        m.push(8, 2); // goes backwards in buf: ignored
        assert_eq!(m.to_buf(8), 8);
    }
}
