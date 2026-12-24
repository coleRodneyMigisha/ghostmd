//! User configuration: TOML at `$XDG_CONFIG_HOME/ghostmd/config.toml`.
//! Parsing and validation are pure; `load` also writes the default file once.

use crate::ghostty;
use crate::theme::{Colors, Theme};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    Dark,
    Light,
}

impl ThemeName {
    pub fn is_dark(self) -> bool {
        self == ThemeName::Dark
    }
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub font_family: String,
    /// Points.
    pub font_size: f64,
    pub theme: ThemeName,
    /// Line height as a multiple of the font size.
    pub line_height: f64,
    /// Horizontal padding in pixels around the text; vertical padding is half.
    pub padding: u32,
    pub cursor_blink: bool,
    pub colors: Colors,
    /// Ghostty theme to take the dark colours from: a theme name, or "none" to
    /// ignore Ghostty completely. Unset: use the theme named in Ghostty's own config.
    pub ghostty_theme: Option<String>,
    /// Show hidden files and folders in the side panel.
    pub show_hidden: bool,
    /// Line numbers in the gutter of code blocks in reading mode (never copied).
    pub code_line_numbers: bool,
    /// True when `font_size` came from this file (not the default or the Ghostty hint).
    #[serde(skip)]
    pub font_size_explicit: bool,
    /// Dark theme derived from Ghostty at load time (None: built-in Synthwave).
    #[serde(skip)]
    pub dark_base: Option<Theme>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            font_family: "JetBrains Mono".into(),
            font_size: 13.0,
            theme: ThemeName::Dark,
            line_height: 1.3,
            padding: 16,
            cursor_blink: false,
            colors: Colors::default(),
            ghostty_theme: None,
            show_hidden: false,
            code_line_numbers: false,
            font_size_explicit: false,
            dark_base: None,
        }
    }
}

pub const DEFAULT_TOML: &str = r##"# ghostmd configuration. Saved changes are applied to the open window within a second.
# A mistake in this file never stops the app: it shows a message and uses the defaults.

# Font used everywhere (editor, reader, status line). Falls back to "monospace".
font_family = "JetBrains Mono"

# Size in points, 6 to 72 (default 13). If this line is absent, the font-size of
# your Ghostty config is used when it has one. Ctrl+plus / Ctrl+minus zoom on top of
# this; the zoom is kept in the state file, not here.
# font_size = 13.0

# "dark" (default) or "light".
theme = "dark"

# Line height as a multiple of the font size, 0.8 to 3.0.
line_height = 1.3

# Horizontal padding around the text in pixels (vertical is half), 0 to 200.
padding = 16

# Blinking text cursor. Off by default: a steady cursor needs no idle redraws.
cursor_blink = false

# Take the dark colours from a Ghostty theme: a theme name such as "Synthwave", or
# "none" to ignore Ghostty. Unset: the theme named in ~/.config/ghostty/config*, or
# the built-in Synthwave colours. Light Ghostty themes are ignored.
# ghostty_theme = "Synthwave"

# Show hidden files and folders in the side panel (Ctrl+B).
show_hidden = false

# Line numbers beside code blocks in reading mode. Drawn, not part of the text:
# copying code never includes them.
code_line_numbers = false

# Code colours come from the palette below: keywords = heading, strings = code,
# comments = quote, types = link, functions = accent, numbers = marker,
# built-ins = rule, escapes = warning.

# Colour overrides, "#rgb" or "#rrggbb". Uncomment to change a colour of the chosen theme.
[colors]
# background = "#14161a"
# foreground = "#d4d7dc"
# accent = "#7fb4ca"             # cursor, mode label
# heading = "#7fb4ca"
# link = "#7aa2f7"
# code = "#e0af68"               # inline code text
# code_background = "#1f2329"
# block = "#c8ccd2"              # code block text
# block_background = "#1a1d22"
# quote = "#8a8f98"
# rule = "#3a3f47"
# marker = "#7fb4ca"             # list bullets, task boxes
# status_background = "#101216"
# status_foreground = "#8a8f98"
# selection_background = "#2f3b4a"
# selection_foreground = "#ffffff"
# warning = "#e0af68"            # messages and the reload bar
"##;

impl Config {
    /// Parse and validate. Any problem is an error message; the caller falls back to defaults.
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut cfg: Config = toml::from_str(text).map_err(|e| e.to_string().trim().replace('\n', " | "))?;
        cfg.font_size_explicit = text.parse::<toml::Table>().is_ok_and(|t| t.contains_key("font_size"));
        cfg.validate()?;
        Ok(cfg)
    }

    fn validate(&self) -> Result<(), String> {
        if self.font_family.trim().is_empty() || self.font_family.chars().any(|c| matches!(c, '"' | '\'' | ';' | '{' | '}' | '\\' | '\n')) {
            return Err("font_family must be a plain font name".into());
        }
        if !(6.0..=72.0).contains(&self.font_size) {
            return Err(format!("font_size {} is outside 6 to 72", self.font_size));
        }
        if !(0.8..=3.0).contains(&self.line_height) {
            return Err(format!("line_height {} is outside 0.8 to 3.0", self.line_height));
        }
        if self.padding > 200 {
            return Err(format!("padding {} is outside 0 to 200", self.padding));
        }
        let bad = self.colors.invalid();
        if !bad.is_empty() {
            return Err(format!("colors.{} must be #rgb or #rrggbb", bad.join(", colors.")));
        }
        Ok(())
    }
}

/// Where the config lives. `override_path` (GHOSTMD_CONFIG) wins, then
/// `$XDG_CONFIG_HOME`, then `$HOME/.config`. Empty values count as unset.
fn nonempty(s: Option<&str>) -> Option<&str> {
    s.filter(|v| !v.is_empty())
}

pub fn config_path_from(override_path: Option<&str>, xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = nonempty(override_path) {
        return Some(PathBuf::from(p));
    }
    if let Some(x) = nonempty(xdg) {
        return Some(Path::new(x).join("ghostmd/config.toml"));
    }
    nonempty(home).map(|h| Path::new(h).join(".config/ghostmd/config.toml"))
}

pub fn config_path() -> Option<PathBuf> {
    let g = |k| std::env::var(k).ok();
    config_path_from(g("GHOSTMD_CONFIG").as_deref(), g("XDG_CONFIG_HOME").as_deref(), g("HOME").as_deref())
}

pub struct Loaded {
    pub config: Config,
    /// Set when the file could not be used; `config` is then the defaults.
    pub error: Option<String>,
    /// True when the default file was written just now.
    pub created: bool,
    /// Something about the Ghostty lookup the owner should hear about.
    pub note: Option<String>,
}

/// Fill in what comes from Ghostty: the dark colours, and the font size
/// when the file does not set one.
fn with_ghostty(mut config: Config, src: &ghostty::Source) -> (Config, Option<String>) {
    let r = ghostty::resolve(src, config.ghostty_theme.as_deref());
    config.dark_base = r.theme;
    if !config.font_size_explicit {
        if let Some(s) = r.font_size {
            config.font_size = s;
        }
    }
    (config, r.note)
}

/// Read the config, writing the commented default first if the file is missing.
pub fn load(path: &Path) -> Loaded {
    load_with(path, &ghostty::Source::from_env())
}

pub fn load_with(path: &Path, src: &ghostty::Source) -> Loaded {
    let done = |config: Config, error: Option<String>, created: bool| {
        let (config, note) = with_ghostty(config, src);
        Loaded { config, error, created, note }
    };
    let fallback = |error: String| done(Config::default(), Some(error), false);
    if !path.exists() {
        let made = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|_| fs::write(path, DEFAULT_TOML));
        return match made {
            Ok(()) => done(Config::default(), None, true),
            Err(e) => fallback(format!("cannot write default config {}: {e}", path.display())),
        };
    }
    match crate::document::read_text(path, 1 << 20) {
        Err(e) => fallback(format!("cannot read config: {e}")),
        Ok(text) => match Config::parse(&text) {
            Ok(config) => done(config, None, false),
            Err(e) => fallback(format!("config error: {e}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_parses_to_defaults() {
        assert_eq!(Config::parse(DEFAULT_TOML).unwrap(), Config::default());
    }

    #[test]
    fn empty_and_partial_files_use_defaults_for_the_rest() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        let c = Config::parse("theme = \"light\"\nfont_size = 16\n[colors]\nlink = \"#abc\"\n").unwrap();
        assert_eq!(c.theme, ThemeName::Light);
        assert_eq!(c.font_size, 16.0);
        assert_eq!(c.font_family, "JetBrains Mono");
        assert_eq!(c.colors.link.as_deref(), Some("#abc"));
        assert!(c.font_size_explicit);
        assert!(!Config::parse("theme = \"dark\"").unwrap().font_size_explicit);
        assert!(!Config::parse(DEFAULT_TOML).unwrap().font_size_explicit);
    }

    #[test]
    fn ghostty_theme_and_font_hint_are_applied_only_when_allowed() {
        let d = std::env::temp_dir().join(format!("ghostmd-cfg-gh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("gh")).unwrap();
        fs::write(d.join("gh/config.ghostty"), "theme = Night\nfont-size = 10\n").unwrap();
        fs::write(d.join("gh/Night"), "background = #101018\nforeground = #eeeeee\n").unwrap();
        let src = ghostty::Source { user_dir: Some(d.join("gh")), theme_dirs: vec![d.join("gh")] };
        let p = d.join("config.toml");

        fs::write(&p, "").unwrap();
        let l = load_with(&p, &src);
        assert_eq!(l.config.font_size, 10.0, "hint used when font_size is absent");
        assert_eq!(l.config.dark_base.as_ref().unwrap().background, "#101018");
        assert_eq!(Theme::from_config(&l.config).background, "#101018");

        fs::write(&p, "font_size = 13\ntheme = \"light\"\n").unwrap();
        let l = load_with(&p, &src);
        assert_eq!(l.config.font_size, 13.0, "explicit size wins");
        assert_eq!(Theme::from_config(&l.config), Theme::light(), "light theme untouched");

        fs::write(&p, "ghostty_theme = \"none\"\n").unwrap();
        let l = load_with(&p, &src);
        assert!(l.config.dark_base.is_none() && l.config.font_size == 13.0);
        fs::write(&p, "ghostty_theme = \"Missing\"\n").unwrap();
        let l = load_with(&p, &src);
        assert!(l.note.is_some() && Theme::from_config(&l.config) == Theme::dark());
        fs::write(&p, "theme = [").unwrap();
        let l = load_with(&p, &src);
        assert!(l.error.is_some() && l.config.dark_base.is_some(), "errors still get the Ghostty colours");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn invalid_input_is_an_error_not_a_panic() {
        for bad in [
            "theme = \"blue\"",
            "font_size = \"big\"",
            "font_size = 1",
            "line_height = 9",
            "padding = 5000",
            "cursor_blink = 3",
            "font_famly = \"x\"",
            "font_family = \"a\\\"b\"",
            "[colors]\nlink = \"red\"",
            "[colors]\nnope = \"#fff\"",
            "this is not toml [[[",
        ] {
            assert!(Config::parse(bad).is_err(), "should reject: {bad}");
        }
        let e = Config::parse("[colors]\nlink = \"red\"").unwrap_err();
        assert!(e.contains("colors.link"), "{e}");
    }

    #[test]
    fn path_resolution() {
        assert_eq!(config_path_from(Some("/x/c.toml"), Some("/xdg"), Some("/h")), Some("/x/c.toml".into()));
        assert_eq!(config_path_from(None, Some("/xdg"), Some("/h")), Some("/xdg/ghostmd/config.toml".into()));
        assert_eq!(config_path_from(None, Some(""), Some("/h")), Some("/h/.config/ghostmd/config.toml".into()));
        assert_eq!(config_path_from(None, None, None), None);
    }

    #[test]
    fn a_pipe_or_an_endless_file_does_not_stop_start_up() {
        let d = std::env::temp_dir().join(format!("ghostmd-pipes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for n in ["config.toml", "state.toml", "config.ghostty"] {
            assert!(std::process::Command::new("mkfifo").arg(d.join(n)).status().unwrap().success());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = d.clone();
        std::thread::spawn(move || {
            let src = ghostty::Source { user_dir: Some(dir.clone()), theme_dirs: vec![] };
            let loaded = load_with(&dir.join("config.toml"), &src);
            let state = crate::state::load(&dir.join("state.toml"));
            tx.send((loaded.error.is_some(), state == Default::default()))
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok((true, true)));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn load_creates_default_then_reads_and_survives_garbage() {
        let d = std::env::temp_dir().join(format!("ghostmd-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let p = d.join("sub/config.toml");
        let l = load(&p);
        assert!(l.created && l.error.is_none() && l.config == Config::default());
        assert_eq!(fs::read_to_string(&p).unwrap(), DEFAULT_TOML);
        fs::write(&p, "theme = \"light\"\n").unwrap();
        assert_eq!(load(&p).config.theme, ThemeName::Light);
        fs::write(&p, "theme = [").unwrap();
        let l = load(&p);
        assert!(l.error.as_deref().unwrap().starts_with("config error"));
        assert_eq!(l.config, Config::default());
        fs::write(&p, [0xff, 0xfe, 0x00]).unwrap();
        assert!(load(&p).error.is_some());
        // unwritable location: message, defaults, no panic
        let l = load(Path::new("/proc/ghostmd-nope/config.toml"));
        assert!(l.error.is_some() && l.config == Config::default());
        fs::remove_dir_all(&d).unwrap();
    }
}
