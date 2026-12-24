//! Small persistent state, kept out of the owner's config file:
//! `$GHOSTMD_STATE`, else `$XDG_STATE_HOME/ghostmd/state.toml`, else
//! `~/.local/state/ghostmd/state.toml`. Saves run on a worker thread.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

pub const DEFAULT_WIDTH: i32 = 280;
pub const MIN_WIDTH: i32 = 160;
pub const MAX_WIDTH: i32 = 900;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct State {
    /// Zoom in whole points, relative to `zoom_base`.
    pub zoom_delta: i32,
    /// The configured font size the zoom was made against.
    pub zoom_base: f64,
    /// None: never toggled, so the panel follows the default (shown only without a file).
    pub sidebar_visible: Option<bool>,
    pub sidebar_width: i32,
    pub last_root: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        State { zoom_delta: 0, zoom_base: 0.0, sidebar_visible: None, sidebar_width: DEFAULT_WIDTH, last_root: None }
    }
}

impl State {
    fn sanitized(mut self) -> State {
        self.zoom_delta = self.zoom_delta.clamp(-42, 42);
        if !self.zoom_base.is_finite() {
            self.zoom_base = 0.0;
        }
        self.sidebar_width = self.sidebar_width.clamp(MIN_WIDTH, MAX_WIDTH);
        self
    }

    pub fn parse(text: &str) -> Option<State> {
        toml::from_str::<State>(text).ok().map(State::sanitized)
    }
}

pub fn path_from(override_path: Option<&str>, xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    fn ne(s: Option<&str>) -> Option<&str> {
        s.filter(|v| !v.is_empty())
    }
    if let Some(p) = ne(override_path) {
        return Some(PathBuf::from(p));
    }
    if let Some(x) = ne(xdg) {
        return Some(Path::new(x).join("ghostmd/state.toml"));
    }
    ne(home).map(|h| Path::new(h).join(".local/state/ghostmd/state.toml"))
}

pub fn path() -> Option<PathBuf> {
    let g = |k| std::env::var(k).ok();
    path_from(g("GHOSTMD_STATE").as_deref(), g("XDG_STATE_HOME").as_deref(), g("HOME").as_deref())
}

/// Missing, unreadable or invalid files give the defaults; state is never worth an error.
pub fn load(path: &Path) -> State {
    crate::document::read_text(path, 64 << 10).ok().and_then(|t| State::parse(&t)).unwrap_or_default()
}

/// Write through a temp file and rename, so a crash never leaves half a file.
pub fn save(path: &Path, s: &State) -> io::Result<()> {
    let text = toml::to_string(s).map_err(io::Error::other)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// Debounced background saver: only the latest state of a burst is written.
pub struct Writer {
    tx: mpsc::Sender<State>,
}

impl Writer {
    pub fn new(path: PathBuf, quiet: Duration) -> Writer {
        let (tx, rx) = mpsc::channel::<State>();
        let spawned = std::thread::Builder::new().name("ghostmd-state".into()).spawn(move || {
            while let Ok(mut latest) = rx.recv() {
                let alive = loop {
                    match rx.recv_timeout(quiet) {
                        Ok(newer) => latest = newer,
                        Err(RecvTimeoutError::Timeout) => break true,
                        Err(RecvTimeoutError::Disconnected) => break false,
                    }
                };
                if let Err(e) = save(&path, &latest) {
                    eprintln!("ghostmd: cannot save state: {e}");
                }
                if !alive {
                    break;
                }
            }
        });
        if let Err(e) = spawned {
            eprintln!("ghostmd: cannot start the state writer: {e}");
        }
        Writer { tx }
    }

    pub fn send(&self, s: State) {
        let _ = self.tx.send(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ghostmd-state-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn round_trip() {
        let d = tmp("rt");
        let p = d.join("sub/state.toml");
        let s = State { zoom_delta: 3, zoom_base: 13.0, sidebar_visible: Some(true), sidebar_width: 321, last_root: Some("/tmp/a b".into()) };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), s);
        assert!(!p.with_extension("toml.tmp").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn missing_partial_and_garbage_files() {
        let d = tmp("bad");
        fs::create_dir_all(&d).unwrap();
        let p = d.join("state.toml");
        assert_eq!(load(&p), State::default());
        fs::write(&p, "zoom_delta = 2\n").unwrap();
        let s = load(&p);
        assert_eq!((s.zoom_delta, s.sidebar_width, s.sidebar_visible), (2, DEFAULT_WIDTH, None));
        fs::write(&p, "zoom_delta = \"x\"").unwrap();
        assert_eq!(load(&p), State::default());
        fs::write(&p, [0xff, 0xfe]).unwrap();
        assert_eq!(load(&p), State::default());
        fs::write(&p, "zoom_delta = 9999\nsidebar_width = 5\nfuture_key = 1\n").unwrap();
        let s = load(&p);
        assert_eq!((s.zoom_delta, s.sidebar_width), (42, MIN_WIDTH), "values are clamped, unknown keys ignored");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn path_resolution() {
        assert_eq!(path_from(Some("/x/s.toml"), Some("/xdg"), Some("/h")), Some("/x/s.toml".into()));
        assert_eq!(path_from(None, Some("/xdg"), Some("/h")), Some("/xdg/ghostmd/state.toml".into()));
        assert_eq!(path_from(None, Some(""), Some("/h")), Some("/h/.local/state/ghostmd/state.toml".into()));
        assert_eq!(path_from(None, None, None), None);
    }

    #[test]
    fn writer_keeps_only_the_latest_of_a_burst() {
        let d = tmp("writer");
        let p = d.join("state.toml");
        let w = Writer::new(p.clone(), Duration::from_millis(60));
        for i in 0..5 {
            w.send(State { zoom_delta: i, ..State::default() });
        }
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(load(&p).zoom_delta, 4);
        drop(w);
        fs::remove_dir_all(&d).unwrap();
    }
}
