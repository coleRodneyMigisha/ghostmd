//! Loads the config at start-up and re-applies it whenever the file is saved.
//! A bad config shows a status message and uses the defaults; it never crashes.

use crate::config::{self, Config};
use crate::pane::Pane;
use crate::style;
use crate::theme::Theme;
use crate::watch::FileWatcher;
use gtk4::glib;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

fn apply(pane: &Pane, cfg: &Config) {
    style::apply(cfg);
    pane.apply_theme(&Theme::from_config(cfg));
}

/// Read, apply and watch the config file. Returns the config in effect.
pub fn start(pane: &Rc<Pane>) -> Config {
    match config::config_path() {
        Some(path) => start_at(pane, path),
        None => {
            apply(pane, &Config::default());
            Config::default()
        }
    }
}

pub fn start_at(pane: &Rc<Pane>, path: PathBuf) -> Config {
    let loaded = config::load(&path);
    apply(pane, &loaded.config);
    if let Some(e) = &loaded.error {
        pane.message(&format!("{e} (using defaults)"));
    } else if let Some(n) = &loaded.note {
        pane.message(n);
    } else if loaded.created {
        pane.message(&format!("wrote default config to {}", path.display()));
    }
    watch(pane, path);
    loaded.config
}

fn watch(pane: &Rc<Pane>, path: PathBuf) {
    let (tx, rx) = async_channel::unbounded::<()>();
    let watcher = FileWatcher::new(&path, Duration::from_millis(200), move || {
        let _ = tx.send_blocking(());
    });
    let watcher = match watcher {
        Ok(w) => w,
        Err(e) => {
            eprintln!("ghostmd: cannot watch config: {e}");
            return;
        }
    };
    let weak = Rc::downgrade(pane);
    glib::spawn_future_local(async move {
        let _keep_alive = watcher; // dropped when the pane is gone
        while rx.recv().await.is_ok() {
            let Some(pane) = weak.upgrade() else { break };
            let loaded = config::load(&path);
            apply(&pane, &loaded.config);
            match loaded.error {
                Some(e) => pane.message(&format!("{e} (using defaults)")),
                None => pane.message("config reloaded"),
            }
        }
    });
}
