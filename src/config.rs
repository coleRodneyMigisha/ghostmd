//! User configuration: TOML at `$XDG_CONFIG_HOME/ghostmd/config.toml`.
//! Parsing and validation are pure; `load` also writes the default file once.

use crate::theme::Colors;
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
        }
    }
}

pub const DEFAULT_TOML: &str = r##"# ghostmd configuration. Saved changes are applied to the open window within a second.
# A mistake in this file never stops the app: it shows a message and uses the defaults.

# Font used everywhere (editor, reader, status line). Falls back to "monospace".
font_family = "JetBrains Mono"

# Size in points, 6 to 72.
font_size = 13.0

# "dark" (default) or "light".
theme = "dark"

# Line height as a multiple of the font size, 0.8 to 3.0.
line_height = 1.3

# Horizontal padding around the text in pixels (vertical is half), 0 to 200.
padding = 16

# Blinking text cursor. Off by default: a steady cursor needs no idle redraws.
cursor_blink = false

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
        let cfg: Config = toml::from_str(text).map_err(|e| e.to_string().trim().replace('\n', " | "))?;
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
}

/// Read the config, writing the commented default first if the file is missing.
pub fn load(path: &Path) -> Loaded {
    let fallback = |error: String| Loaded { config: Config::default(), error: Some(error), created: false };
    if !path.exists() {
        let made = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|_| fs::write(path, DEFAULT_TOML));
        return match made {
            Ok(()) => Loaded { config: Config::default(), error: None, created: true },
            Err(e) => fallback(format!("cannot write default config {}: {e}", path.display())),
        };
    }
    match fs::read_to_string(path) {
        Err(e) => fallback(format!("cannot read config: {e}")),
        Ok(text) => match Config::parse(&text) {
            Ok(config) => Loaded { config, error: None, created: false },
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
