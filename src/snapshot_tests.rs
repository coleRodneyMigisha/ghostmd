//! Themes and live config reload, checked two ways:
//! 1. the computed text colour of the read view (always available);
//! 2. offscreen pixels of the real window (`shot::save_png`). These need the
//!    compositor to deliver frames; a hidden or occluded window gets none, so the
//!    pixel check is skipped (and says so) when the window cannot be rendered.
//! Runs inside `gtk_suite`. Set GHOSTMD_SNAP_DIR to keep the PNGs.

use crate::config::{Config, DEFAULT_TOML};
use crate::live_config;
use crate::pane::Pane;
use crate::shot;
use crate::style;
use crate::theme::Theme;
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const DOC: &str = "# Title\n\nSome **bold**, *italic*, `code` and a [link](x.md).\n\n- one\n  - two\n\n> quote\n\n```\nlet x = 1;\n```\n";

fn spin(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let ctx = glib::MainContext::default();
    while Instant::now() < end {
        ctx.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn hex(c: &str) -> [u8; 3] {
    let h = c.trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    [0, 2, 4].map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
}

/// RGB of one pixel of a PNG, and the image height.
fn pixel(png: &Path, x: u32, y: u32) -> ([u8; 3], u32) {
    let tex = gdk::Texture::from_filename(png).unwrap();
    let (w, h) = (tex.width() as usize, tex.height() as usize);
    let stride = w * 4;
    let mut buf = vec![0u8; stride * h];
    tex.download(&mut buf, stride);
    let o = y as usize * stride + x as usize * 4;
    ([buf[o + 2], buf[o + 1], buf[o]], h as u32) // BGRA
}

struct Env {
    win: gtk4::Window,
    pane: Rc<Pane>,
    dir: PathBuf,
    pixel_checks: u32,
    skipped: u32,
}

impl Env {
    /// Render the window; None when no frame can be produced right now.
    fn shot(&self, name: &str) -> Option<PathBuf> {
        let p = self.dir.join(name);
        for _ in 0..10 {
            let _ = fs::remove_file(&p);
            shot::save_png(self.win.upcast_ref(), p.to_str().unwrap());
            if p.exists() {
                return Some(p);
            }
            spin(50);
        }
        None
    }

    fn colour_is(&self, t: &Theme) -> bool {
        let c = self.pane.read_color();
        close([(c.red() * 255.0).round() as u8, (c.green() * 255.0).round() as u8, (c.blue() * 255.0).round() as u8], hex(&t.foreground))
    }

    /// Wait (max 2 s) until the read view uses theme `t`'s text colour; returns the wait.
    fn wait_theme(&self, t: &Theme) -> Duration {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) && !self.colour_is(t) {
            spin(20);
        }
        assert!(self.colour_is(t), "theme did not switch within 2 s");
        start.elapsed()
    }

    /// Pixel check of text background and status line against `t`, if frames are available.
    fn pixels(&mut self, name: &str, bg: &str, status_bg: &str) {
        let Some(p) = self.shot(name) else {
            self.skipped += 1;
            eprintln!("snapshot: {name}: no frame available, pixel check skipped");
            return;
        };
        let (px, h) = pixel(&p, 600, 150);
        assert!(close(px, hex(bg)), "{name}: background {px:?} expected {bg}");
        let (st, _) = pixel(&p, 4, h - 3);
        assert!(close(st, hex(status_bg)), "{name}: status {st:?} expected {status_bg}");
        self.pixel_checks += 1;
    }
}

pub(crate) fn theme_snapshots() {
    let dir = std::env::var_os("GHOSTMD_SNAP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("ghostmd-snap-{}", std::process::id())));
    fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.md");
    fs::write(&doc, DOC).unwrap();

    let pane = Pane::new();
    pane.load(&doc).unwrap();
    let win = gtk4::Window::builder().default_width(640).default_height(420).child(&pane.root).build();
    win.add_css_class("ghostmd");
    win.present();
    let mut e = Env { win, pane, dir: dir.clone(), pixel_checks: 0, skipped: 0 };

    let cfg_path = dir.join("config.toml");
    fs::write(&cfg_path, "theme = \"dark\"\n").unwrap();
    live_config::start_at(&e.pane, cfg_path.clone(), None);
    let (dark, light) = (Theme::dark(), Theme::light());
    e.wait_theme(&dark);
    {
        use sourceview5::prelude::*;
        let id = e.pane.buffer.style_scheme().map(|s| s.id().to_string());
        assert_eq!(id.as_deref(), Some("ghostmd-dark"), "editor uses the generated dark scheme");
    }
    spin(500);
    e.pixels("dark-read.png", &dark.background, &dark.status_background);
    e.pane.toggle_mode();
    spin(400);
    e.pixels("dark-edit.png", &dark.background, &dark.status_background);
    e.pane.toggle_mode();

    // live reload to light, timed from the file write
    let t = Instant::now();
    fs::write(&cfg_path, "theme = \"light\"\n").unwrap();
    e.wait_theme(&light);
    let took = t.elapsed();
    {
        use sourceview5::prelude::*;
        let id = e.pane.buffer.style_scheme().map(|s| s.id().to_string());
        assert_eq!(id.as_deref(), Some("ghostmd-light"), "editor uses the generated light scheme");
    }
    eprintln!("snapshot: config change applied after {took:?}");
    assert!(took < Duration::from_secs(1), "took {took:?}");
    assert_eq!(e.pane.msg_label.text(), "config reloaded");
    spin(300);
    e.pixels("light-read.png", &light.background, &light.status_background);
    e.pane.toggle_mode();
    spin(400);
    e.pixels("light-edit.png", &light.background, &light.status_background);
    e.pane.toggle_mode();

    // a colour override changes the generated CSS (foreground here)
    fs::write(&cfg_path, "theme = \"light\"\n[colors]\nforeground = \"#102030\"\n").unwrap();
    let mut custom = Theme::light();
    custom.foreground = "#102030".into();
    e.wait_theme(&custom);

    // invalid config: message, defaults (dark), still alive
    fs::write(&cfg_path, "theme = \"purple\"\nfont_size = ").unwrap();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) && !e.pane.msg_label.text().contains("config error") {
        spin(20);
    }
    let msg = e.pane.msg_label.text();
    assert!(msg.contains("config error") && msg.contains("using defaults"), "message: {msg}");
    e.wait_theme(&dark);

    // missing config file is recreated with the commented default
    fs::remove_file(&cfg_path).unwrap();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) && !cfg_path.exists() {
        spin(20);
    }
    assert_eq!(fs::read_to_string(&cfg_path).unwrap(), DEFAULT_TOML);

    // first run: no file at all
    let fresh = dir.join("fresh/ghostmd/config.toml");
    let _ = fs::remove_dir_all(dir.join("fresh"));
    assert_eq!(live_config::start_at(&e.pane, fresh.clone(), None).config(), Config::default());
    assert!(fresh.exists());
    style::apply(&Config::default());
    eprintln!("snapshot: {} pixel checks done, {} skipped (no frames)", e.pixel_checks, e.skipped);
    e.win.close();
}
