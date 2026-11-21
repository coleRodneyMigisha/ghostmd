//! Colour maths for the themes: hex parsing, WCAG contrast, mixing. No GTK.

pub type Rgb = [u8; 3];

/// `#rgb`, `#rrggbb`, or the same without the `#` (Ghostty writes both).
pub fn parse(s: &str) -> Option<Rgb> {
    let h = s.trim().trim_start_matches('#');
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        3 => {
            let v: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|d| (d * 17) as u8)).collect::<Option<_>>()?;
            Some([v[0], v[1], v[2]])
        }
        6 => Some([0, 2, 4].map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0))),
        _ => None,
    }
}

pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// WCAG relative luminance, 0 (black) to 1 (white).
pub fn luminance(c: Rgb) -> f64 {
    let lin = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// WCAG contrast ratio, 1 to 21.
pub fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `a` moved `t` (0..1) of the way towards `b`.
pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [0, 1, 2].map(|i| (a[i] as f64 + (b[i] as f64 - a[i] as f64) * t).round().clamp(0.0, 255.0) as u8)
}

/// `fg` unchanged if it already reaches `min` on `bg`; otherwise moved towards
/// white (dark backgrounds) or black (light ones) in small steps until it does.
pub fn ensure(fg: Rgb, bg: Rgb, min: f64) -> Rgb {
    if ratio(fg, bg) >= min {
        return fg;
    }
    let target = if luminance(bg) < 0.5 { [255, 255, 255] } else { [0, 0, 0] };
    for step in 1..=20 {
        let c = mix(fg, target, step as f64 * 0.05);
        if ratio(c, bg) >= min {
            return c;
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_forms() {
        assert_eq!(parse("#dad9c7"), Some([0xda, 0xd9, 0xc7]));
        assert_eq!(parse("DAD9C7"), Some([0xda, 0xd9, 0xc7]));
        assert_eq!(parse("#fff"), Some([255, 255, 255]));
        for bad in ["", "#", "#ffff", "red", "#gggggg", "#12345"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(to_hex([0, 15, 255]), "#000fff");
    }

    #[test]
    fn known_ratios() {
        assert!((ratio([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-9);
        assert!((ratio([255, 255, 255], [255, 255, 255]) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn ensure_only_changes_failures() {
        let black = [0, 0, 0];
        let ok = parse("#dad9c7").unwrap();
        assert_eq!(ensure(ok, black, 4.5), ok);
        let dim = parse("#222233").unwrap();
        let fixed = ensure(dim, black, 4.5);
        assert!(ratio(fixed, black) >= 4.5 && fixed != dim);
        let on_white = ensure(parse("#dddddd").unwrap(), [255, 255, 255], 4.5);
        assert!(ratio(on_white, [255, 255, 255]) >= 4.5);
    }
}
