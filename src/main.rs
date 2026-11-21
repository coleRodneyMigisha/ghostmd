mod style;

use gtk4::prelude::*;
use gtk4::{gio, glib, Application, ApplicationWindow};
use std::time::Instant;

fn main() -> glib::ExitCode {
    let t0 = Instant::now();
    let measure = std::env::args().any(|a| a == "--measure");
    let app = Application::builder()
        .application_id("dev.ghostmd.app")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        style::install();
        let win = ApplicationWindow::builder()
            .application(app)
            .default_width(900)
            .default_height(640)
            .title("ghostmd")
            .build();
        win.add_css_class("ghostmd");
        if measure {
            let app = app.clone();
            win.connect_map(move |w| {
                let app = app.clone();
                eprintln!("map_ms={:.1}", t0.elapsed().as_secs_f64() * 1000.0);
                if let Some(clock) = w.frame_clock() {
                    clock.connect_after_paint(move |_| {
                        eprintln!("first_paint_ms={:.1}", t0.elapsed().as_secs_f64() * 1000.0);
                        app.quit();
                    });
                }
            });
        }
        win.present();
    });
    app.run_with_args::<&str>(&[])
}
