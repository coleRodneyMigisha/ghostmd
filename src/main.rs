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
use std::cell::RefCell;
use std::rc::Rc;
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
    // One running ghostmd (D-036): a second launch sends its command line to the first
    // and exits. --measure and --new-window always run on their own.
    let separate = cli.measure || cli.new_window;
    let mut flags = gio::ApplicationFlags::HANDLES_COMMAND_LINE;
    if separate { flags |= gio::ApplicationFlags::NON_UNIQUE; }
    let app = Application::builder().application_id("dev.ghostmd.app").flags(flags).build();
    let ctx: Rc<RefCell<Option<Rc<window::App>>>> = Rc::new(RefCell::new(None));
    {
        let ctx = ctx.clone();
        // Runs in the first ghostmd, for its own command line and for later ones.
        app.connect_command_line(move |app, cl| {
            let args = cl.arguments().into_iter().skip(1).map(|a| a.to_string_lossy().into_owned());
            let mut cli = cli::parse(args);
            // Relative names are relative to the folder of the launch that named them.
            if let Some(cwd) = cl.cwd() {
                cli.files = cli.files.into_iter().map(|f| if f.is_absolute() { f } else { cwd.join(f) }).collect();
            }
            let existing = ctx.borrow().clone();
            match existing {
                Some(c) if cli.files.is_empty() => c.present_last(),
                Some(c) => c.open_files(&cli.files, cli.edit),
                None => {
                    style::apply(&config::Config::default());
                    let c = window::App::new(app, None);
                    *ctx.borrow_mut() = Some(c.clone());
                    let w = c.new_window(&cli.files, cli.edit);
                    first_window(app, &w.win, cli.measure, t0);
                }
            }
            glib::ExitCode::SUCCESS
        });
    }
    app.connect_activate(move |app| {
        // Activation without a command line (e.g. from the session): show a window.
        match ctx.borrow().clone() {
            Some(c) => c.present_last(),
            None => {
                style::apply(&config::Config::default());
                let c = window::App::new(app, None);
                *ctx.borrow_mut() = Some(c.clone());
                c.new_window(&[], false);
            }
        }
    });
    app.run_with_args(&std::env::args().collect::<Vec<_>>())
}

/// Start-up timing and the screenshot aid (`--measure`, `GHOSTMD_SHOT`).
fn first_window(app: &Application, win: &gtk4::ApplicationWindow, measure: bool, t0: Instant) {
    if std::env::var_os("GHOSTMD_SHOT").is_some() {
        win.set_default_size(900, 1150);
    }
    if measure {
        let app = app.clone();
        // new_window may already have shown the window (it presents as files open).
        let hook = move |w: &gtk4::ApplicationWindow| {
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
        };
        if win.is_mapped() { hook(win) } else { win.connect_map(hook); }
    }
    win.present();
}
