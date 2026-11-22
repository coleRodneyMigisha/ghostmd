//! Loads the config at start-up and re-applies it whenever the file is saved.
//! A bad config shows a status message and uses the defaults; it never crashes.
//! Also owns the zoom and the persistent state (D-029), because both feed the same
//! style sheet: effective font size = configured size plus the zoom offset.

use crate::config::{self, Config};
use crate::pane::Pane;
use crate::state::{self, State, Writer};
use crate::style;
use crate::theme::Theme;
use crate::watch::FileWatcher;
use crate::zoom::Zoom;
use gtk4::glib;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

/// One per application: every pane of every window is registered here, so a config
/// reload or a zoom step reaches all of them.
pub struct Live {
    panes: RefCell<Vec<Weak<Pane>>>,
    cfg: RefCell<Config>,
    zoom: RefCell<Zoom>,
    state: RefCell<State>,
    state_path: Option<PathBuf>,
    writer: Option<Writer>,
    on_config: RefCell<Option<Rc<dyn Fn(&Config)>>>,
}

impl Live {
    fn new(pane: &Rc<Pane>, cfg: Config, state_path: Option<PathBuf>) -> Rc<Live> {
        let st = state_path.as_deref().map(state::load).unwrap_or_default();
        // A zoom made against another configured size is dropped (same rule as a reload).
        let delta = if (st.zoom_base - cfg.font_size).abs() < f64::EPSILON { st.zoom_delta } else { 0 };
        let writer = state_path.clone().map(|p| Writer::new(p, Duration::from_millis(400)));
        let live = Rc::new(Live {
            panes: RefCell::new(vec![Rc::downgrade(pane)]),
            zoom: RefCell::new(Zoom::new(cfg.font_size, delta)),
            cfg: RefCell::new(cfg),
            state: RefCell::new(st),
            state_path,
            writer,
            on_config: RefCell::new(None),
        });
        live.state.borrow_mut().zoom_delta = delta;
        live.apply();
        live
    }

    /// Panes still alive (dead ones are dropped from the list).
    fn panes(&self) -> Vec<Rc<Pane>> {
        let mut v = self.panes.borrow_mut();
        v.retain(|w| w.strong_count() > 0);
        v.iter().filter_map(Weak::upgrade).collect()
    }

    /// Add a pane (a new split or window) and give it the current look.
    pub fn register(&self, pane: &Rc<Pane>) {
        if self.panes().iter().any(|p| Rc::ptr_eq(p, pane)) {
            return;
        }
        self.panes.borrow_mut().push(Rc::downgrade(pane));
        let mut eff = self.cfg.borrow().clone();
        eff.font_size = self.zoom.borrow().size();
        pane.apply_look(&Theme::from_config(&eff), &eff);
    }

    /// A status-line message in every pane.
    pub fn message(&self, text: &str) {
        for p in self.panes() { p.message(text); }
    }

    pub fn config(&self) -> Config {
        self.cfg.borrow().clone()
    }

    /// Called with the new config after every reload (e.g. for `show_hidden`).
    pub fn on_config(&self, f: impl Fn(&Config) + 'static) {
        *self.on_config.borrow_mut() = Some(Rc::new(f));
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    /// Change the persistent state and schedule a background save.
    pub fn update_state(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.borrow_mut());
        if let Some(w) = &self.writer {
            w.send(self.state());
        }
    }

    /// Write the state now (on quit; a few bytes).
    pub fn flush(&self) {
        if let Some(p) = &self.state_path {
            if let Err(e) = state::save(p, &self.state()) {
                eprintln!("ghostmd: cannot save state: {e}");
            }
        }
    }

    /// Style sheet and theme for the configured size plus the zoom.
    fn apply(&self) {
        let mut eff = self.cfg.borrow().clone();
        eff.font_size = self.zoom.borrow().size();
        style::apply(&eff);
        let th = Theme::from_config(&eff);
        for pane in self.panes() {
            pane.apply_look(&th, &eff);
        }
    }

    #[cfg(test)]
    pub fn font_size(&self) -> f64 {
        self.zoom.borrow().size()
    }

    fn zoomed(&self, changed: bool) {
        let (size, delta, base) = {
            let z = self.zoom.borrow();
            (z.size(), z.delta(), z.base())
        };
        self.update_state(|s| {
            s.zoom_delta = delta;
            s.zoom_base = base;
        });
        let panes = self.panes();
        if changed {
            let lines: Vec<u32> = panes.iter().map(|p| p.top_source_line()).collect();
            self.apply();
            for (p, line) in panes.iter().zip(lines) { p.scroll_to_source_line(line); }
        }
        for p in &panes { p.message_for(&format!("{size} pt"), 2); }
    }

    /// Ctrl+plus / Ctrl+minus: one point, clamped.
    pub fn zoom_step(&self, dir: i32) {
        let changed = self.zoom.borrow_mut().step(dir);
        self.zoomed(changed);
    }

    /// Ctrl+0: back to the configured size.
    pub fn zoom_reset(&self) {
        let changed = self.zoom.borrow_mut().reset();
        self.zoomed(changed);
    }

    fn reload(&self, new: Config) {
        let dropped = self.zoom.borrow_mut().rebase(new.font_size);
        *self.cfg.borrow_mut() = new;
        let (delta, base) = {
            let z = self.zoom.borrow();
            (z.delta(), z.base())
        };
        if dropped {
            self.update_state(|s| {
                s.zoom_delta = delta;
                s.zoom_base = base;
            });
        }
        self.apply();
        let hook = self.on_config.borrow().clone();
        if let Some(h) = hook { h(&self.cfg.borrow()); }
    }
}

/// Read, apply and watch the config file. The live handle carries the config in effect.
pub fn start(pane: &Rc<Pane>) -> Rc<Live> {
    match config::config_path() {
        Some(path) => start_at(pane, path, state::path()),
        None => Live::new(pane, Config::default(), state::path()),
    }
}

pub fn start_at(pane: &Rc<Pane>, path: PathBuf, state_path: Option<PathBuf>) -> Rc<Live> {
    let loaded = config::load(&path);
    let live = Live::new(pane, loaded.config, state_path);
    if let Some(e) = &loaded.error {
        pane.message(&format!("{e} (using defaults)"));
    } else if let Some(n) = &loaded.note {
        pane.message(n);
    } else if loaded.created {
        pane.message(&format!("wrote default config to {}", path.display()));
    }
    watch(&live, path);
    live
}

fn watch(live: &Rc<Live>, path: PathBuf) {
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
    let live = live.clone();
    glib::spawn_future_local(async move {
        let _keep_alive = watcher; // dropped once no pane is left
        while rx.recv().await.is_ok() {
            if live.panes().is_empty() { break; }
            let loaded = config::load(&path);
            live.reload(loaded.config);
            match (loaded.error, loaded.note) {
                (Some(e), _) => live.message(&format!("{e} (using defaults)")),
                (None, Some(n)) => live.message(&n),
                (None, None) => live.message("config reloaded"),
            }
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gtk4::prelude::*;
    use std::fs;
    use std::time::Instant;

    fn spin_until(mut done: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        let ctx = glib::MainContext::default();
        while t.elapsed() < Duration::from_secs(3) {
            ctx.iteration(false);
            if done() { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Run from `gtk_suite`: zoom steps, persistence, and the reload rule.
    pub(crate) fn zoom_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-zoom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (cfg, st) = (d.join("config.toml"), d.join("state/state.toml"));
        fs::write(&cfg, "font_size = 13\n").unwrap();
        let pane = Pane::new();
        let win = gtk4::Window::builder().default_width(400).default_height(300).child(&pane.root).build();
        win.add_css_class("ghostmd");
        win.present();
        let live = start_at(&pane, cfg.clone(), Some(st.clone()));
        assert_eq!(live.font_size(), 13.0);
        let at13 = pane.read_font_pt();
        assert!(at13 > 0.0);
        live.zoom_step(1);
        live.zoom_step(1);
        assert_eq!(live.font_size(), 15.0);
        assert_eq!(pane.msg_label.text(), "15 pt");
        // the style sheet really carries the new size (compared as a ratio so the screen dpi does not matter)
        assert!(spin_until(|| (pane.read_font_pt() / at13 - 15.0 / 13.0).abs() < 0.03),
            "computed font did not become 15 pt");
        // saved in the background, off the main thread, not in the config file
        assert!(spin_until(|| state::load(&st).zoom_delta == 2), "state file not written");
        assert_eq!(state::load(&st).zoom_base, 13.0);
        assert_eq!(fs::read_to_string(&cfg).unwrap(), "font_size = 13\n");
        live.zoom_reset();
        assert_eq!((live.font_size(), pane.msg_label.text().as_str()), (13.0, "13 pt"));
        live.zoom_step(-1);
        for _ in 0..40 { live.zoom_step(-1); }
        assert_eq!(live.font_size(), 6.0);
        for _ in 0..60 { live.zoom_step(1); }
        assert_eq!(live.font_size(), 48.0);
        live.zoom_reset();
        live.zoom_step(1); // 14, kept on disk

        // a reload that leaves font_size alone keeps the zoom; changing it resets the zoom
        fs::write(&cfg, "font_size = 13\ntheme = \"dark\"\n").unwrap();
        assert!(spin_until(|| pane.msg_label.text() == "config reloaded"));
        assert_eq!(live.font_size(), 14.0);
        fs::write(&cfg, "font_size = 16\n").unwrap();
        assert!(spin_until(|| live.font_size() == 16.0), "font_size reload did not reset the zoom");
        live.flush();
        assert_eq!((state::load(&st).zoom_delta, state::load(&st).zoom_base), (0, 16.0));

        // a new window starts from the saved zoom only if the configured size is unchanged
        live.zoom_step(1);
        live.flush();
        let pane2 = Pane::new();
        let again = start_at(&pane2, cfg.clone(), Some(st.clone()));
        assert_eq!(again.font_size(), 17.0);
        fs::write(&cfg, "font_size = 12\n").unwrap();
        let other = start_at(&Pane::new(), cfg.clone(), Some(st.clone()));
        assert_eq!(other.font_size(), 12.0, "zoom made against another size is dropped");
        win.close();
        style::apply(&Config::default());
        fs::remove_dir_all(&d).unwrap();
    }
}
