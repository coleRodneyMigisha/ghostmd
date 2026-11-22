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
    /// The built-in dark theme: the owner's Ghostty theme "Synthwave" (D-028).
    pub fn dark() -> Theme {
        match crate::ghostty::GhosttyTheme::synthwave().to_theme() {
            Ok((t, _)) => t,
            Err(_) => unreachable!("the built-in Synthwave text always maps"),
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
        let mut t = if cfg.theme.is_dark() { cfg.dark_base.clone().unwrap_or_else(Theme::dark) } else { Theme::light() };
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
  border-top: 1px solid {rule};
}}
.statusline .mode {{ color: {accent}; }}
.statusline .msg {{ color: {warn}; }}
.sidebar {{
  background-color: {sbg};
  color: {fg};
  font-family: "{family}", monospace;
  font-size: {ssize}pt;
}}
.sidebar button.sidebar-button {{
  background: none; box-shadow: none; border: none; border-radius: 0;
  color: {sfg}; padding: 3px 8px; min-height: 0; min-width: 0;
}}
.sidebar button.sidebar-button:hover {{ color: {accent}; }}
.sidebar-path {{ color: {sfg}; padding: 2px 10px 6px 10px; }}
.sidebar-status {{ color: {warn}; padding: 2px 10px; }}
.sidebar entry.sidebar-filter {{
  background: {cbg}; color: {fg}; caret-color: {accent};
  border: none; border-bottom: 1px solid {accent}; border-radius: 0; box-shadow: none;
  margin: 0 8px 4px 8px; padding: 2px 4px; min-height: 0;
}}
.sidebar-list {{ background: transparent; color: {fg}; }}
.sidebar-list > row {{ padding: 2px 10px; min-height: 0; background: transparent; border-radius: 0; }}
.sidebar-list > row label.dir {{ color: {accent}; }}
.sidebar-list > row label.current {{ color: {heading}; font-weight: bold; border-left: 2px solid {heading}; padding-left: 6px; }}
.sidebar-list > row label.more {{ color: {sfg}; font-style: italic; }}
.sidebar-list > row:selected {{ background-color: {selbg}; }}
.sidebar-list > row:selected label {{ color: {selfg}; border-left-color: {selfg}; }}
window.ghostmd textview .md-table-scroll, window.ghostmd textview .md-table-scroll > viewport {{ background: none; border: none; box-shadow: none; }}
window.ghostmd textview .md-table-scroll undershoot {{ background: none; box-shadow: none; }}
window.ghostmd textview .md-table-scroll scrollbar {{ background: none; border: none; }}
window.ghostmd textview .md-table-scroll scrollbar slider {{ background-color: {quote}; min-height: 3px; border: none; }}
window.ghostmd textview label.md-table {{
  color: {fg}; font-family: "{family}", monospace; font-size: {size}pt; line-height: {lh};
  padding: 0 0 6px 0;
}}
window.ghostmd textview label.md-table selection {{ background-color: {selbg}; color: {selfg}; }}
window.ghostmd textview label.md-table link {{ color: {link}; }}
.ghostmd-paned > separator {{ min-width: 1px; background: {rule}; }}
.ghostmd-split > separator {{ min-width: 1px; min-height: 1px; background: {rule}; }}
window.ghostmd.split .pane .statusline .mode {{ color: {sfg}; }}
window.ghostmd.split .pane.focused .statusline {{ color: {fg}; border-top-color: {accent}; }}
window.ghostmd.split .pane.focused .statusline .mode {{ color: {accent}; }}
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
            rule = self.rule, quote = self.quote, heading = self.heading, link = self.link, cbg = self.code_background, sbg = self.status_background, sfg = self.status_foreground, warn = self.warning,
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
        assert!(css.contains(&Theme::dark().background));
    }
}
