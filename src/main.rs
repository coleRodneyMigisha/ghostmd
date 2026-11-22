mod document;
#[cfg(test)]
mod gtk_suite;
mod highlight;
mod browse;
mod cli;
mod config;
mod contrast;
mod ghostty;
mod links;
mod live_config;
mod pane;
mod readview;
mod reconcile;
mod render;
mod save;
mod scheme;
mod scrollmap;
mod shot;
mod sidebar;
mod state;
#[cfg(test)]
mod snapshot_tests;
mod style;
mod theme;
mod watch;
mod zoom;
mod window;

use gtk4::prelude::*;
use gtk4::{gio, glib, Application};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> glib::ExitCode {
    let t0 = Instant::now();
    // D-004: software renderer by default (measured: far lower RSS and idle CPU
    // than ngl on this machine). An explicit GSK_RENDERER still wins.
    if std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: single-threaded at this point, before GTK starts.
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }
    let cli = cli::parse(std::env::args().skip(1));
    if cli.version {
        println!("ghostmd {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    if cli.help {
        print!("{}", cli::HELP);
        return glib::ExitCode::SUCCESS;
    }
    let measure = cli.measure;
    let edit = cli.edit;
    let file: Option<PathBuf> = cli.files.first().cloned();
    let ignored = cli.files.len().saturating_sub(1);

    let app = Application::builder()
        .application_id("dev.ghostmd.app")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        style::apply(&config::Config::default());
        let win = window::build(app, file.clone(), edit, ignored);
        if std::env::var_os("GHOSTMD_SHOT").is_some() {
            win.set_default_size(900, 1150);
        }
        if measure {
            let app = app.clone();
            win.connect_map(move |w| {
                let shot = std::env::var("GHOSTMD_SHOT").ok();
                let app = app.clone();
                eprintln!("map_ms={:.1}", t0.elapsed().as_secs_f64() * 1000.0);
                if let Some(clock) = w.frame_clock() {
                    let w2 = w.clone();
                    let n = std::cell::Cell::new(0u32);
                    clock.connect_after_paint(move |_| {
                        n.set(n.get() + 1);
                        if n.get() == 1 {
                            eprintln!("first_paint_ms={:.1}", t0.elapsed().as_secs_f64() * 1000.0);
                        }
                        // With a screenshot requested, wait for a settled frame.
                        let want = if shot.is_some() { 4 } else { 1 };
                        if n.get() < want { return; }
                        if let Some(p) = &shot { shot::save_png(w2.upcast_ref(), p); }
                        app.quit();
                    });
                }
            });
        }
        win.present();
    });
    app.run_with_args::<&str>(&[])
}
