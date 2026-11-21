//! Offscreen renders of the window in both themes, plus live config reload.
//! Runs inside `gtk_suite` (needs a display). Set GHOSTMD_SNAP_DIR to keep the PNGs.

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

const DOC: &str = "# Title\n\nSome **bold**, *italic*, `code` and a [link](x.md).\n\n- one\n  - two\n\n> quote\n\n```\nlet x = 1;\n```\n";

fn spin(ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let ctx = glib::MainContext::default();
    while std::time::Instant::now() < end {
        ctx.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn hex(c: &str) -> [u8; 3] {
    let h = c.trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    [0, 2, 4].map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
}

/// RGB of one pixel of a PNG.
fn pixel(png: &Path, x: u32, y: u32) -> [u8; 3] {
    let tex = gdk::Texture::from_filename(png).unwrap();
    let (w, h) = (tex.width() as usize, tex.height() as usize);
    let stride = w * 4;
    let mut buf = vec![0u8; stride * h];
    tex.download(&mut buf, stride);
    let o = y as usize * stride + x as usize * 4;
    [buf[o + 2], buf[o + 1], buf[o]] // BGRA
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
}

fn shot_of(win: &gtk4::Window, dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    shot::save_png(win.upcast_ref(), p.to_str().unwrap());
    p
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

    let cfg_path = dir.join("config.toml");
    fs::write(&cfg_path, "theme = \"dark\"\n").unwrap();
    live_config::start_at(&pane, cfg_path.clone());
    spin(700);

    let (dark, light) = (Theme::dark(), Theme::light());
    // a point inside the text area but away from text, and one in the status line
    let (px, py) = (600u32, 150u32);
    let p = shot_of(&win, &dir, "dark-read.png");
    let h = gdk::Texture::from_filename(&p).unwrap().height() as u32;
    assert!(close(pixel(&p, px, py), hex(&dark.background)), "dark background {:?}", pixel(&p, px, py));
    assert!(close(pixel(&p, 4, h - 3), hex(&dark.status_background)), "dark status {:?}", pixel(&p, 4, h - 3));

    // edit mode, dark
    pane.toggle_mode();
    spin(400);
    let p = shot_of(&win, &dir, "dark-edit.png");
    assert!(close(pixel(&p, px, py), hex(&dark.background)), "dark edit background {:?}", pixel(&p, px, py));
    pane.toggle_mode();

    // live reload to light, within a second of saving the file
    let t = std::time::Instant::now();
    fs::write(&cfg_path, "theme = \"light\"\n").unwrap();
    let mut ok = false;
    while t.elapsed() < std::time::Duration::from_secs(2) {
        spin(50);
        let p = shot_of(&win, &dir, "light-read.png");
        if close(pixel(&p, px, py), hex(&light.background)) {
            ok = true;
            break;
        }
    }
    eprintln!("snapshot: config change visible after {:?}", t.elapsed());
    assert!(ok, "light theme did not appear within 2 s");
    assert!(t.elapsed() < std::time::Duration::from_secs(1), "took {:?}", t.elapsed());
    assert_eq!(pane.msg_label.text(), "config reloaded");
    let p = shot_of(&win, &dir, "light-read.png");
    assert!(close(pixel(&p, 4, h - 3), hex(&light.status_background)));
    pane.toggle_mode();
    spin(400);
    let p = shot_of(&win, &dir, "light-edit.png");
    assert!(close(pixel(&p, px, py), hex(&light.background)), "light edit background {:?}", pixel(&p, px, py));
    pane.toggle_mode();

    // colour override
    fs::write(&cfg_path, "theme = \"light\"\n[colors]\nbackground = \"#102030\"\n").unwrap();
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_secs(2) {
        spin(50);
        if close(pixel(&shot_of(&win, &dir, "override.png"), px, py), [0x10, 0x20, 0x30]) { break; }
    }
    assert!(close(pixel(&dir.join("override.png"), px, py), [0x10, 0x20, 0x30]), "override not applied");

    // invalid config: message, defaults (dark), still alive
    fs::write(&cfg_path, "theme = \"purple\"\nfont_size = ").unwrap();
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_secs(2) && !pane.msg_label.text().contains("config error") {
        spin(50);
    }
    assert!(pane.msg_label.text().contains("config error"), "message: {}", pane.msg_label.text());
    assert!(pane.msg_label.text().contains("using defaults"));
    spin(200);
    assert!(close(pixel(&shot_of(&win, &dir, "invalid.png"), px, py), hex(&dark.background)), "defaults after invalid config");

    // missing config file is recreated with the commented default
    fs::remove_file(&cfg_path).unwrap();
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_secs(2) && !cfg_path.exists() {
        spin(50);
    }
    assert_eq!(fs::read_to_string(&cfg_path).unwrap(), DEFAULT_TOML);

    // first run: no file at all
    let fresh = dir.join("fresh/ghostmd/config.toml");
    let _ = fs::remove_dir_all(dir.join("fresh"));
    let cfg = live_config::start_at(&pane, fresh.clone());
    assert_eq!(cfg, Config::default());
    assert!(fresh.exists());
    style::apply(&Config::default());
    win.close();
}
