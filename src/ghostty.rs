//! Ghostty colours for the dark theme (D-028). Pure parsing and mapping; the only
//! I/O is reading small text files in `resolve`. A missing or odd file is never
//! an error for the caller: it falls back to the built-in Synthwave values.

use crate::contrast::{self, Rgb};
use crate::theme::Theme;
use std::fs;
use std::path::{Path, PathBuf};

/// The owner's theme, as Ghostty writes it. The built-in dark theme is this text mapped.
pub const SYNTHWAVE: &str = "\
palette = 0=#000000
palette = 1=#f6188f
palette = 2=#1ebb2b
palette = 3=#fdf834
palette = 4=#2186ec
palette = 5=#f85a21
palette = 6=#12c3e2
palette = 7=#ffffff
palette = 8=#7f7094
palette = 9=#f841a0
palette = 10=#25c141
palette = 11=#fdf454
palette = 12=#2f9ded
palette = 13=#f97137
palette = 14=#19cde6
palette = 15=#ffffff
background = #000000
foreground = #dad9c7
cursor-color = #19cde6
cursor-text = #ffffed
selection-background = #19cde6
selection-foreground = #000000
";

const MAX_FILE: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GhosttyTheme {
    pub background: Option<Rgb>,
    pub foreground: Option<Rgb>,
    pub cursor: Option<Rgb>,
    pub selection_background: Option<Rgb>,
    pub selection_foreground: Option<Rgb>,
    pub palette: [Option<Rgb>; 16],
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches('"')
}

/// `key = value` lines; `#` starts a comment line; unknown keys and bad values are skipped.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|l| {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            return None;
        }
        let (k, v) = l.split_once('=')?;
        Some((k.trim(), v.trim()))
    })
}

pub fn parse_theme(text: &str) -> GhosttyTheme {
    let mut t = GhosttyTheme::default();
    for (k, v) in pairs(text) {
        let v = unquote(v);
        match k {
            "background" => t.background = contrast::parse(v).or(t.background),
            "foreground" => t.foreground = contrast::parse(v).or(t.foreground),
            "cursor-color" => t.cursor = contrast::parse(v).or(t.cursor),
            "selection-background" => t.selection_background = contrast::parse(v).or(t.selection_background),
            "selection-foreground" => t.selection_foreground = contrast::parse(v).or(t.selection_foreground),
            "palette" => {
                if let Some((n, c)) = v.split_once('=') {
                    if let (Ok(n), Some(c)) = (n.trim().parse::<usize>(), contrast::parse(unquote(c))) {
                        if n < 16 {
                            t.palette[n] = Some(c);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    t
}

/// What we read from the owner's main Ghostty config.
#[derive(Debug, Default, PartialEq)]
pub struct MainConfig {
    pub theme: Option<String>,
    pub font_size: Option<f64>,
}

/// `theme = Name`, `theme = "Name"` or `theme = light:A,dark:B` (the dark part is used).
pub fn parse_main(text: &str) -> MainConfig {
    let mut m = MainConfig::default();
    for (k, v) in pairs(text) {
        let v = unquote(v);
        match k {
            "theme" => {
                m.theme = if v.contains("dark:") || v.contains("light:") {
                    v.split(',').find_map(|p| p.trim().strip_prefix("dark:")).map(|s| unquote(s).to_string())
                } else {
                    Some(v.to_string())
                }
                .filter(|s| !s.is_empty());
            }
            "font-size" => m.font_size = v.parse::<f64>().ok().filter(|s| (6.0..=72.0).contains(s)),
            _ => {}
        }
    }
    m
}

fn lift(bg: Rgb, fg: Rgb, t: f64) -> Rgb {
    contrast::mix(bg, fg, t)
}

impl GhosttyTheme {
    pub fn synthwave() -> GhosttyTheme {
        parse_theme(SYNTHWAVE)
    }

    /// Map to a ghostmd dark theme. Missing palette entries come from Synthwave.
    /// Small-text colours that fall under 4.5:1 on their background are nudged
    /// towards white; the second value lists what was adjusted.
    pub fn to_theme(&self) -> Result<(Theme, Vec<&'static str>), String> {
        let bg = self.background.ok_or("theme has no background")?;
        let fg = self.foreground.ok_or("theme has no foreground")?;
        if contrast::luminance(bg) >= 0.4 {
            return Err("theme background is light; the dark theme needs a dark one".into());
        }
        let base = GhosttyTheme::synthwave();
        let p = |i: usize| self.palette[i].or(base.palette[i]).unwrap_or(fg);
        let mut adjusted = Vec::new();
        let code_bg = lift(bg, fg, 0.06);
        let block_bg = lift(bg, fg, 0.04);
        let status_bg = bg;
        let sel_bg = self.selection_background.unwrap_or(p(14));
        let mut small = |name: &'static str, c: Rgb, on: Rgb, min: f64| {
            let r = contrast::ensure(c, on, min);
            if r != c {
                adjusted.push(name);
            }
            contrast::to_hex(r)
        };
        let accent = self.cursor.unwrap_or(p(14));
        let t = Theme {
            dark: true,
            foreground: small("foreground", fg, bg, 7.0),
            accent: small("accent", accent, bg, 4.5),
            heading: small("heading", p(9), bg, 4.5),
            link: small("link", p(14), bg, 4.5),
            code: small("code", p(11), code_bg, 4.5),
            block: small("block", fg, block_bg, 7.0),
            quote: small("quote", p(8), bg, 4.5),
            marker: small("marker", p(13), bg, 4.5),
            status_foreground: small("status_foreground", p(8), status_bg, 4.5),
            warning: small("warning", p(3), bg, 4.5),
            selection_foreground: small("selection_foreground", self.selection_foreground.unwrap_or(bg), sel_bg, 4.5),
            background: contrast::to_hex(bg),
            code_background: contrast::to_hex(code_bg),
            block_background: contrast::to_hex(block_bg),
            rule: contrast::to_hex(p(4)),
            status_background: contrast::to_hex(status_bg),
            selection_background: contrast::to_hex(sel_bg),
        };
        Ok((t, adjusted))
    }
}

/// Where Ghostty files live. Empty in tests unless built explicitly.
#[derive(Debug, Default, Clone)]
pub struct Source {
    /// Normally `~/.config/ghostty`.
    pub user_dir: Option<PathBuf>,
    /// Normally `/usr/share/ghostty/themes` (searched after `user_dir/themes`).
    pub theme_dirs: Vec<PathBuf>,
}

impl Source {
    pub fn from_env() -> Source {
        if cfg!(test) {
            return Source::default(); // tests must not depend on the machine's Ghostty
        }
        let xdg = std::env::var("XDG_CONFIG_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
        let home = std::env::var("HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from);
        let user_dir = xdg.or_else(|| home.map(|h| h.join(".config"))).map(|d| d.join("ghostty"));
        Source { user_dir, theme_dirs: vec!["/usr/share/ghostty/themes".into(), "/usr/local/share/ghostty/themes".into()] }
    }

    fn theme_file(&self, name: &str) -> Option<PathBuf> {
        let p = Path::new(name);
        if p.is_absolute() {
            return p.is_file().then(|| p.to_path_buf());
        }
        if name.contains('/') || name.starts_with('.') || name.is_empty() {
            return None;
        }
        let user = self.user_dir.iter().map(|d| d.join("themes").join(name));
        user.chain(self.theme_dirs.iter().map(|d| d.join(name))).find(|p| p.is_file())
    }
}

fn read_small(p: &Path) -> Result<String, String> {
    let meta = fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE {
        return Err("file is too large".into());
    }
    fs::read_to_string(p).map_err(|e| e.to_string())
}

#[derive(Debug, Default)]
pub struct Resolved {
    /// Dark theme derived from the Ghostty theme; None means "use built-in Synthwave".
    pub theme: Option<Theme>,
    pub font_size: Option<f64>,
    /// Worth showing to the owner (only set when they named the theme in config.toml).
    pub note: Option<String>,
}

/// `wanted` is `ghostty_theme` from config.toml: None reads Ghostty's own config,
/// `"none"` turns all of this off, anything else names the theme to use.
pub fn resolve(src: &Source, wanted: Option<&str>) -> Resolved {
    if wanted.is_some_and(|w| w.eq_ignore_ascii_case("none")) {
        return Resolved::default();
    }
    let main = src.user_dir.as_ref().and_then(|d| {
        ["config.ghostty", "config"].iter().find_map(|n| read_small(&d.join(n)).ok())
    });
    let main = main.map(|t| parse_main(&t)).unwrap_or_default();
    let explicit = wanted.is_some();
    let name = wanted.map(str::to_string).or(main.theme);
    let mut out = Resolved { font_size: main.font_size, ..Resolved::default() };
    let Some(name) = name else { return out };
    let result = src
        .theme_file(&name)
        .ok_or_else(|| "theme file not found".to_string())
        .and_then(|f| read_small(&f))
        .and_then(|text| parse_theme(&text).to_theme());
    match result {
        Ok((t, _)) => out.theme = Some(t),
        Err(e) if explicit => out.note = Some(format!("ghostty_theme \"{name}\": {e}; using the built-in colours")),
        Err(_) => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ghostmd-ghostty-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn c(h: &str) -> Rgb {
        contrast::parse(h).unwrap()
    }

    #[test]
    fn parses_the_synthwave_file() {
        let t = GhosttyTheme::synthwave();
        assert_eq!(t.background, Some(c("#000000")));
        assert_eq!(t.foreground, Some(c("#dad9c7")));
        assert_eq!(t.cursor, Some(c("#19cde6")));
        assert_eq!(t.selection_background, Some(c("#19cde6")));
        assert_eq!(t.palette[9], Some(c("#f841a0")));
        assert_eq!(t.palette[8], Some(c("#7f7094")));
        assert!(t.palette.iter().all(|p| p.is_some()));
    }

    #[test]
    fn real_system_file_matches_when_present() {
        if let Ok(text) = fs::read_to_string("/usr/share/ghostty/themes/Synthwave") {
            assert_eq!(parse_theme(&text), GhosttyTheme::synthwave());
        }
    }

    #[test]
    fn parser_ignores_junk() {
        let t = parse_theme("# c\nbackground = nonsense\nforeground=#fff\npalette = 99=#fff\npalette = x=#fff\npalette = 1=zzz\n\u{0}garbage\n=\nfoo\n");
        assert_eq!(t.background, None);
        assert_eq!(t.foreground, Some([255, 255, 255]));
        assert!(t.palette.iter().all(|p| p.is_none()));
        assert_eq!(parse_theme(""), GhosttyTheme::default());
        assert_eq!(parse_theme("background = \"#101010\"").background, Some([16, 16, 16]));
    }

    #[test]
    fn main_config_forms() {
        assert_eq!(parse_main("theme = Synthwave\nfont-size = 10\n").theme.as_deref(), Some("Synthwave"));
        assert_eq!(parse_main("theme = \"3024 Day\"").theme.as_deref(), Some("3024 Day"));
        assert_eq!(parse_main("theme = light:Dawn,dark:Night").theme.as_deref(), Some("Night"));
        assert_eq!(parse_main("theme = light:Dawn").theme, None);
        assert_eq!(parse_main("theme =").theme, None);
        assert_eq!(parse_main("font-size = 10").font_size, Some(10.0));
        assert_eq!(parse_main("font-size = 500").font_size, None);
        assert_eq!(parse_main("font-size = big").font_size, None);
        assert_eq!(parse_main("# theme = X").theme, None);
    }

    #[test]
    fn synthwave_maps_as_specified_and_needs_no_contrast_fix() {
        let (t, adjusted) = GhosttyTheme::synthwave().to_theme().unwrap();
        assert!(adjusted.is_empty(), "adjusted: {adjusted:?}");
        assert_eq!((t.background.as_str(), t.foreground.as_str()), ("#000000", "#dad9c7"));
        assert_eq!(t.heading, "#f841a0");
        assert_eq!(t.link, "#19cde6");
        assert_eq!(t.quote, "#7f7094");
        assert_eq!(t.selection_background, "#19cde6");
        assert_eq!(t.selection_foreground, "#000000");
        assert_eq!(t, Theme::dark());
    }

    #[test]
    fn synthwave_contrast_targets() {
        let t = Theme::dark();
        let r = |a: &str, b: &str| contrast::ratio(contrast::parse(a).unwrap(), contrast::parse(b).unwrap());
        assert!(r(&t.foreground, &t.background) >= 7.0);
        assert!(r(&t.block, &t.block_background) >= 7.0);
        for (name, fg, bg) in [
            ("accent", &t.accent, &t.background), ("heading", &t.heading, &t.background),
            ("link", &t.link, &t.background), ("code", &t.code, &t.code_background),
            ("quote", &t.quote, &t.background), ("marker", &t.marker, &t.background),
            ("status", &t.status_foreground, &t.status_background), ("warning", &t.warning, &t.background),
            ("warning on status", &t.warning, &t.status_background),
            ("selection", &t.selection_foreground, &t.selection_background),
        ] {
            assert!(r(fg, bg) >= 4.5, "{name}: {:.2}", r(fg, bg));
        }
    }

    #[test]
    fn low_contrast_theme_is_adjusted_and_light_is_rejected() {
        let mut g = GhosttyTheme::synthwave();
        g.palette[9] = Some(c("#201030"));
        let (t, adjusted) = g.to_theme().unwrap();
        assert_eq!(adjusted, vec!["heading"]);
        assert!(contrast::ratio(contrast::parse(&t.heading).unwrap(), c("#000000")) >= 4.5);
        let mut light = GhosttyTheme::synthwave();
        light.background = Some(c("#ffffff"));
        assert!(light.to_theme().is_err());
        assert!(GhosttyTheme::default().to_theme().is_err());
    }

    #[test]
    fn missing_palette_entries_fall_back() {
        let g = parse_theme("background = #101018\nforeground = #eeeeee\n");
        let (t, _) = g.to_theme().unwrap();
        assert_eq!(t.background, "#101018");
        assert_eq!(t.heading, "#f841a0");
    }

    #[test]
    fn resolve_reads_config_and_theme_files() {
        let root = tmp("resolve");
        let user = root.join("user");
        let sys = root.join("sys");
        fs::create_dir_all(user.join("themes")).unwrap();
        fs::create_dir_all(&sys).unwrap();
        fs::write(sys.join("Night"), "background = #101018\nforeground = #eeeeee\n").unwrap();
        fs::write(user.join("config.ghostty"), "theme = Night\nfont-size = 11\n").unwrap();
        let src = Source { user_dir: Some(user.clone()), theme_dirs: vec![sys.clone()] };

        let r = resolve(&src, None);
        assert_eq!(r.theme.as_ref().unwrap().background, "#101018");
        assert_eq!(r.font_size, Some(11.0));
        assert!(r.note.is_none());

        // user themes win over system themes; an explicit name beats the Ghostty config
        fs::write(user.join("themes/Night"), "background = #202028\nforeground = #eeeeee\n").unwrap();
        assert_eq!(resolve(&src, Some("Night")).theme.unwrap().background, "#202028");

        // "none" turns it all off
        let off = resolve(&src, Some("none"));
        assert!(off.theme.is_none() && off.font_size.is_none());

        // missing, odd, oversized, binary, path-escaping: fallback, note only when explicit
        assert!(resolve(&src, Some("Nope")).theme.is_none());
        assert!(resolve(&src, Some("Nope")).note.unwrap().contains("not found"));
        assert!(resolve(&src, Some("../x")).theme.is_none());
        fs::write(sys.join("Bad"), [0xff, 0xfe, 0x00]).unwrap();
        fs::write(sys.join("Big"), vec![b'a'; 100_000]).unwrap();
        fs::write(sys.join("Light"), "background = #ffffff\nforeground = #000000\n").unwrap();
        for n in ["Bad", "Big", "Light"] {
            let r = resolve(&src, Some(n));
            assert!(r.theme.is_none() && r.note.is_some(), "{n}");
        }
        fs::write(user.join("config.ghostty"), "theme = Bad\n").unwrap();
        let r = resolve(&src, None);
        assert!(r.theme.is_none() && r.note.is_none());

        // no Ghostty at all
        let r = resolve(&Source::default(), None);
        assert!(r.theme.is_none() && r.font_size.is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
