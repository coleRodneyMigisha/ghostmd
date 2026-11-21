//! Colours: the dark and light themes, user overrides, and the CSS they produce.
//! No GTK types, so it can be unit tested.

use crate::config::Config;
use serde::Deserialize;

macro_rules! palette {
    ($($key:ident),* $(,)?) => {
        /// User overrides from the `[colors]` table; every key is optional.
        #[derive(Deserialize, Default, Debug, Clone, PartialEq)]
        #[serde(deny_unknown_fields)]
        pub struct Colors { $(pub $key: Option<String>,)* }

        #[derive(Debug, Clone, PartialEq)]
        pub struct Theme { pub dark: bool, $(pub $key: String,)* }

        impl Colors {
            /// Names of keys whose value is not a `#rgb` or `#rrggbb` colour.
            pub fn invalid(&self) -> Vec<&'static str> {
                let mut bad = Vec::new();
                $(if let Some(v) = &self.$key { if !is_hex_color(v) { bad.push(stringify!($key)); } })*
                bad
            }
        }

        impl Theme {
            fn overlay(&mut self, c: &Colors) {
                $(if let Some(v) = &c.$key { self.$key = v.clone(); })*
            }
        }
    };
}

palette!(
    background, foreground, accent, heading, link, code, code_background, block, block_background,
    quote, rule, marker, status_background, status_foreground, selection_background,
    selection_foreground, warning,
);

pub fn is_hex_color(s: &str) -> bool {
    let Some(h) = s.strip_prefix('#') else { return false };
    matches!(h.len(), 3 | 6) && h.chars().all(|c| c.is_ascii_hexdigit())
}

impl Theme {
    pub fn dark() -> Theme {
        let s = |x: &str| x.to_string();
        Theme {
            dark: true,
            background: s("#14161a"), foreground: s("#d4d7dc"), accent: s("#7fb4ca"),
            heading: s("#7fb4ca"), link: s("#7aa2f7"), code: s("#e0af68"), code_background: s("#1f2329"),
            block: s("#c8ccd2"), block_background: s("#1a1d22"), quote: s("#8a8f98"), rule: s("#3a3f47"),
            marker: s("#7fb4ca"), status_background: s("#101216"), status_foreground: s("#8a8f98"),
            selection_background: s("#2f3b4a"), selection_foreground: s("#ffffff"), warning: s("#e0af68"),
        }
    }

    pub fn light() -> Theme {
        let s = |x: &str| x.to_string();
        Theme {
            dark: false,
            background: s("#fbfbf9"), foreground: s("#24272e"), accent: s("#2a6f8f"),
            heading: s("#1f5f80"), link: s("#2457c5"), code: s("#9a5b00"), code_background: s("#ececea"),
            block: s("#2b2f36"), block_background: s("#f0f0ed"), quote: s("#6a707a"), rule: s("#c5c8cd"),
            marker: s("#2a6f8f"), status_background: s("#ecece8"), status_foreground: s("#5b616b"),
            selection_background: s("#cfe0f0"), selection_foreground: s("#000000"), warning: s("#8a5a00"),
        }
    }

    pub fn from_config(cfg: &Config) -> Theme {
        let mut t = if cfg.theme.is_dark() { Theme::dark() } else { Theme::light() };
        t.overlay(&cfg.colors);
        t
    }

    /// The application style sheet for this theme and the typography settings.
    pub fn css(&self, cfg: &Config) -> String {
        let family = &cfg.font_family;
        let py = cfg.padding / 2;
        format!(
            r#"window.ghostmd, window.ghostmd textview, window.ghostmd textview text {{
  background-color: {bg};
  color: {fg};
  font-family: "{family}", monospace;
  font-size: {size}pt;
  line-height: {lh};
}}
window.ghostmd textview {{ padding: {py}px {px}px; caret-color: {accent}; }}
window.ghostmd textview text selection {{ background-color: {selbg}; color: {selfg}; }}
window.ghostmd headerbar, window.ghostmd headerbar label {{ background: {sbg}; color: {sfg}; box-shadow: none; }}
window.ghostmd headerbar button {{ color: {sfg}; }}
.statusline {{
  background-color: {sbg};
  color: {sfg};
  font-family: "{family}", monospace;
  font-size: {ssize}pt;
  padding: 3px 12px;
}}
.statusline .mode {{ color: {accent}; }}
.statusline .msg {{ color: {warn}; }}
.reloadbar {{
  background-color: {sbg};
  color: {warn};
  font-family: "{family}", monospace;
  font-size: {ssize}pt;
  padding: 4px 12px;
  border-bottom: 1px solid {warn};
}}
"#,
            bg = self.background, fg = self.foreground, accent = self.accent,
            selbg = self.selection_background, selfg = self.selection_foreground,
            sbg = self.status_background, sfg = self.status_foreground, warn = self.warning,
            size = cfg.font_size, ssize = (cfg.font_size * 10.0 / 13.0).max(6.0),
            lh = cfg.line_height, px = cfg.padding,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_validation() {
        assert!(is_hex_color("#fff") && is_hex_color("#1A2b3C"));
        assert!(!is_hex_color("fff") && !is_hex_color("#ffff") && !is_hex_color("#ggg") && !is_hex_color("red"));
        assert!(!is_hex_color("#fff; } body { x: y"));
    }

    #[test]
    fn themes_differ_and_override_applies() {
        let d = Theme::dark();
        let l = Theme::light();
        assert!(d.dark && !l.dark);
        assert_ne!(d.background, l.background);
        let mut cfg = Config::default();
        cfg.colors.background = Some("#000000".into());
        assert_eq!(Theme::from_config(&cfg).background, "#000000");
        assert_eq!(Theme::from_config(&cfg).foreground, d.foreground);
    }

    #[test]
    fn css_carries_settings() {
        let mut cfg = Config::default();
        cfg.font_family = "Fira Code".into();
        cfg.font_size = 15.0;
        cfg.line_height = 1.6;
        cfg.padding = 24;
        let css = Theme::dark().css(&cfg);
        assert!(css.contains(r#"font-family: "Fira Code", monospace"#));
        assert!(css.contains("font-size: 15pt"));
        assert!(css.contains("line-height: 1.6"));
        assert!(css.contains("padding: 12px 24px"));
        assert!(css.contains("#14161a"));
    }
}
