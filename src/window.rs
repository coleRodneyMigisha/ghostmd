//! Main window: one pane, app actions, key bindings, dialogs.

use crate::links::Link;
use crate::browse;
use crate::pane::{Pane, SaveOutcome};
use crate::sidebar::{Callbacks, Sidebar};
use gtk4::prelude::*;
use gtk4::{gio, glib, AlertDialog, Application, ApplicationWindow, FileDialog};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn build(app: &Application, file: Option<PathBuf>, edit: bool, ignored: usize) -> ApplicationWindow {
    build_with(app, file, edit, ignored, None)
}

/// `paths` = (config file, state file) overrides, for tests.
pub fn build_with(
    app: &Application,
    file: Option<PathBuf>,
    edit: bool,
    ignored: usize,
    paths: Option<(PathBuf, PathBuf)>,
) -> ApplicationWindow {
    let win = ApplicationWindow::builder()
        .application(app)
        .default_width(900)
        .default_height(640)
        .title("ghostmd")
        .build();
    win.add_css_class("ghostmd");
    let pane = Pane::new();
    let live = match paths {
        Some((c, s)) => crate::live_config::start_at(&pane, c, Some(s)),
        None => crate::live_config::start(&pane),
    };
    // (start-up note shown below, after the config message)

    let has_file = file.is_some();
    let file_dir = file.as_deref().and_then(|f| std::path::absolute(f).ok()).and_then(|f| f.parent().map(Path::to_path_buf));
    let mut note = None;
    if let Some(f) = file {
        if let Err(e) = pane.load(&f) {
            eprintln!("ghostmd: cannot open {}: {e}", f.display());
            note = Some(format!("cannot open {}: {e}", f.display()));
        }
    }
    if edit { pane.toggle_mode(); }
    update_title(&win, &pane);
    if ignored > 0 {
        let what = if ignored == 1 { "file" } else { "files" };
        note = Some(format!("opened the first file; ignored {ignored} other {what} (one document per window for now)"));
    }

    if let Some(n) = note { pane.message(&n); }

    // Re-check the file when the window regains focus (D-012).
    {
        let p = pane.clone();
        win.connect_is_active_notify(move |w| if w.is_active() { p.check_disk() });
    }

    action(&win, app, "toggle", "<Control>e", {
        let (p, w) = (pane.clone(), win.clone());
        move || { p.toggle_mode(); update_title(&w, &p); }
    });
    action(&win, app, "save", "<Control>s", {
        let (p, w) = (pane.clone(), win.clone());
        move || save(&w, &p, false, |_| {})
    });
    action(&win, app, "open", "<Control>o", {
        let (p, w) = (pane.clone(), win.clone());
        move || guard_unsaved(&w, &p, {
            let (p, w) = (p.clone(), w.clone());
            move || open_dialog(&w, &p)
        })
    });
    // Markdown opens here from links and from the side panel (Alt+Left goes back);
    // other links go to the default handler. One path for both, behind the unsaved guard.
    let history: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
    let open_md: Rc<dyn Fn(PathBuf)> = Rc::new({
        let (p, w, h) = (pane.clone(), win.clone(), history.clone());
        move |path: PathBuf| {
            if p.doc.borrow().path.as_deref() == Some(path.as_path()) {
                p.focus_view();
                return;
            }
            let (p2, w2, h2) = (p.clone(), w.clone(), h.clone());
            guard_unsaved(&w, &p, move || {
                let prev = p2.doc.borrow().path.clone();
                open_path(&w2, &p2, &path);
                if p2.doc.borrow().path.as_deref() == Some(path.as_path()) {
                    if let Some(prev) = prev { h2.borrow_mut().push(prev); }
                }
            });
        }
    });
    let sidebar = build_sidebar(&win, &pane, &live, &open_md, file_dir, has_file);
    pane.set_link_handler({
        let (w, open_md) = (win.clone(), open_md.clone());
        move |link| match link {
            Link::Markdown(path) => open_md(path),
            Link::File(path) => launch(&w, &gio::File::for_path(path).uri()),
            Link::External(uri) => launch(&w, &uri),
            Link::Anchor(_) | Link::Nothing => {}
        }
    });
    action(&win, app, "back", "<Alt>Left", {
        let (p, w, h) = (pane.clone(), win.clone(), history.clone());
        move || {
            let Some(prev) = h.borrow_mut().pop() else { return };
            let (p2, w2) = (p.clone(), w.clone());
            guard_unsaved(&w, &p, move || open_path(&w2, &p2, &prev));
        }
    });
    // Zoom (D-029). Several accelerators each: the shifted and unshifted keys differ by layout.
    action_keys(&win, app, "zoom-in", &["<Control>plus", "<Control>equal", "<Control><Shift>equal", "<Control>KP_Add"], {
        let l = live.clone();
        move || l.zoom_step(1)
    });
    action_keys(&win, app, "zoom-out", &["<Control>minus", "<Control>KP_Subtract", "<Control>underscore"], {
        let l = live.clone();
        move || l.zoom_step(-1)
    });
    action_keys(&win, app, "zoom-reset", &["<Control>0", "<Control>KP_0"], {
        let l = live.clone();
        move || l.zoom_reset()
    });
    // Ctrl + wheel. Capture phase so the scrolled window never sees it.
    {
        let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let (l, acc) = (live.clone(), std::cell::Cell::new(0.0f64));
        wheel.connect_scroll(move |c, _, dy| {
            if !c.current_event_state().contains(gtk4::gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            acc.set(acc.get() + dy); // smooth (touchpad) deltas add up to whole steps
            while acc.get() <= -1.0 { acc.set(acc.get() + 1.0); l.zoom_step(1); }
            while acc.get() >= 1.0 { acc.set(acc.get() - 1.0); l.zoom_step(-1); }
            glib::Propagation::Stop
        });
        win.add_controller(wheel);
    }
    action(&win, app, "sidebar", "<Control>b", {
        let (sb, p, l, paned) = (sidebar.clone(), pane.clone(), live.clone(), paned_of(&sidebar));
        move || {
            let show = !sb.widget.get_visible();
            set_sidebar_visible(&sb, &paned, &l, show);
            if show { sb.focus_list() } else { p.focus_view() }
        }
    });
    action(&win, app, "filter", "<Control>p", {
        let (sb, l, paned) = (sidebar.clone(), live.clone(), paned_of(&sidebar));
        move || {
            if !sb.widget.get_visible() { set_sidebar_visible(&sb, &paned, &l, true); }
            sb.focus_filter();
        }
    });
    action(&win, app, "quit", "<Control>q", {
        let w = win.clone();
        move || w.close()
    });

    // Closing (Ctrl+Q or window button) goes through the unsaved guard.
    let allow = Rc::new(std::cell::Cell::new(false));
    {
        let p = pane.clone();
        let allow = allow.clone();
        let live = live.clone();
        win.connect_close_request(move |w| {
            if allow.get() || !p.is_dirty() {
                live.flush();
                return glib::Propagation::Proceed;
            }
            let (w, allow) = (w.clone(), allow.clone());
            let w2 = w.clone();
            let pc = p.clone();
            ask(&w, "Unsaved changes", "Save before quitting?", &["Cancel", "Discard", "Save"], move |i| match i {
                1 => { allow.set(true); w2.close(); }
                2 => {
                    let (w3, allow) = (w2.clone(), allow.clone());
                    save(&w2, &pc, false, move |ok| if ok { allow.set(true); w3.close(); });
                }
                _ => {}
            });
            glib::Propagation::Stop
        });
    }
    win
}

fn action(win: &ApplicationWindow, app: &Application, name: &str, accel: &str, f: impl Fn() + 'static) {
    action_keys(win, app, name, &[accel], f);
}

fn action_keys(win: &ApplicationWindow, app: &Application, name: &str, accels: &[&str], f: impl Fn() + 'static) {
    let a = gio::SimpleAction::new(name, None);
    a.connect_activate(move |_, _| f());
    win.add_action(&a);
    app.set_accels_for_action(&format!("win.{name}"), accels);
}

fn update_title(win: &ApplicationWindow, pane: &Pane) {
    let name = pane.doc.borrow().path.as_ref().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    win.set_title(Some(&format!("{} - ghostmd", name.unwrap_or_else(|| "untitled".into()))));
}

/// Show a modal choice. `buttons[0]` is the cancel button; callback gets the index.
fn ask(win: &ApplicationWindow, msg: &str, detail: &str, buttons: &[&str], f: impl FnOnce(i32) + 'static) {
    let d = AlertDialog::builder()
        .message(msg).detail(detail).buttons(buttons.to_vec())
        .cancel_button(0).default_button(0).modal(true).build();
    d.choose(Some(win), gio::Cancellable::NONE, move |r| f(r.unwrap_or(0)));
}

fn guard_unsaved(win: &ApplicationWindow, pane: &Rc<Pane>, then: impl FnOnce() + 'static) {
    if !pane.is_dirty() { return then(); }
    let (w, p) = (win.clone(), pane.clone());
    ask(win, "Unsaved changes", "Discard them and open another file?", &["Cancel", "Discard", "Save first"], move |i| match i {
        1 => then(),
        2 => save(&w, &p, false, move |ok| if ok { then() }),
        _ => {}
    });
}

fn open_path(win: &ApplicationWindow, pane: &Rc<Pane>, path: &Path) {
    if let Err(e) = pane.load(path) {
        ask(win, "Cannot open file", &format!("{}: {e}", path.display()), &["OK"], |_| {});
    }
    update_title(win, pane);
}

/// Open a URI with the default handler (browser, mail client, image viewer...).
fn launch(win: &ApplicationWindow, uri: &str) {
    let w = win.clone();
    let u = uri.to_string();
    gtk4::UriLauncher::new(uri).launch(Some(win), gio::Cancellable::NONE, move |r| {
        if let Err(e) = r {
            ask(&w, "Cannot open link", &format!("{u}: {e}"), &["OK"], |_| {});
        }
    });
}

fn open_dialog(win: &ApplicationWindow, pane: &Rc<Pane>) {
    let (w, p) = (win.clone(), pane.clone());
    FileDialog::new().open(Some(win), gio::Cancellable::NONE, move |r| {
        if let Some(path) = r.ok().and_then(|f| f.path()) {
            if let Err(e) = p.load(&path) {
                ask(&w, "Cannot open file", &e.to_string(), &["OK"], |_| {});
            }
            update_title(&w, &p);
        }
    });
}

/// Save with conflict handling. `done(true)` is called only if the file was written.
fn save(win: &ApplicationWindow, pane: &Rc<Pane>, force: bool, done: impl FnOnce(bool) + 'static) {
    match pane.save(force) {
        SaveOutcome::Saved => { update_title(win, pane); done(true) }
        SaveOutcome::NeedPath => {
            let (w, p) = (win.clone(), pane.clone());
            FileDialog::new().save(Some(win), gio::Cancellable::NONE, move |r| {
                let Some(path) = r.ok().and_then(|f| f.path()) else { return done(false) };
                match p.save_as(&path) {
                    SaveOutcome::Saved => { update_title(&w, &p); done(true) }
                    _ => { ask(&w, "Save failed", "Could not write the file.", &["OK"], |_| {}); done(false) }
                }
            });
        }
        SaveOutcome::Missing => {
            let (w, p) = (win.clone(), pane.clone());
            ask(win, "File no longer exists",
                "It was deleted or moved. Recreate it at the old path with the current text?",
                &["Cancel", "Recreate"], move |i| if i == 1 { save(&w, &p, true, done) } else { done(false) });
        }
        SaveOutcome::Conflict => {
            let (w, p) = (win.clone(), pane.clone());
            ask(win, "File changed on disk",
                "It was modified outside ghostmd after you opened it. Nothing was written.",
                &["Cancel", "Overwrite", "Reload from disk"], move |i| match i {
                    1 => save(&w, &p, true, done),
                    2 => {
                        let path = p.doc.borrow().path.clone();
                        if let Some(path) = path { let _ = p.load(&path); }
                        update_title(&w, &p);
                        done(false)
                    }
                    _ => done(false),
                });
        }
        SaveOutcome::Failed(e) => {
            ask(win, "Save failed", &e, &["OK"], |_| {});
            done(false)
        }
    }
}

fn paned_of(sb: &Rc<Sidebar>) -> gtk4::Paned {
    sb.widget.parent().and_downcast::<gtk4::Paned>().expect("the side panel sits in a Paned")
}

fn set_sidebar_visible(sb: &Rc<Sidebar>, paned: &gtk4::Paned, live: &Rc<crate::live_config::Live>, show: bool) {
    sb.widget.set_visible(show);
    if show {
        paned.set_position(live.state().sidebar_width);
    }
    live.update_state(|s| s.sidebar_visible = Some(show));
}

/// The window's content: side panel and pane in a Paned. The panel starts shown when
/// ghostmd is started without a file, otherwise as last left (hidden the first time).
fn build_sidebar(
    win: &ApplicationWindow,
    pane: &Rc<Pane>,
    live: &Rc<crate::live_config::Live>,
    open_md: &Rc<dyn Fn(PathBuf)>,
    file_dir: Option<PathBuf>,
    has_file: bool,
) -> Rc<Sidebar> {
    let st = live.state();
    let sb = Sidebar::new(live.config().show_hidden, Callbacks {
        open: open_md.clone(),
        root_changed: Rc::new({
            let l = live.clone();
            move |dir: &Path| { let d = dir.display().to_string(); l.update_state(|s| s.last_root = Some(d)); }
        }),
        leave: Rc::new({
            let p = pane.clone();
            move || p.focus_view()
        }),
    });
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let saved = st.last_root.as_deref().map(Path::new);
    // The open file's folder wins; with no file, the last folder, else $HOME.
    let root = match file_dir.filter(|d| d.is_dir()) {
        Some(d) => d,
        None => browse::usable_root(saved, home.as_deref()),
    };
    sb.set_root(root);
    sb.set_current(pane.doc.borrow().path.clone());
    let visible = if has_file { st.sidebar_visible.unwrap_or(false) } else { true };
    sb.widget.set_visible(visible);

    let paned = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    paned.add_css_class("ghostmd-paned");
    paned.set_start_child(Some(&sb.widget));
    paned.set_end_child(Some(&pane.root));
    paned.set_resize_start_child(false);
    paned.set_shrink_start_child(false);
    paned.set_resize_end_child(true);
    paned.set_shrink_end_child(false);
    paned.set_position(st.sidebar_width);
    win.set_child(Some(&paned));
    {
        let (l, sb) = (live.clone(), Rc::downgrade(&sb));
        paned.connect_position_notify(move |p| {
            let shown = sb.upgrade().is_some_and(|s| s.widget.get_visible());
            if shown && p.position() > 0 {
                let w = p.position().clamp(crate::state::MIN_WIDTH, crate::state::MAX_WIDTH);
                l.update_state(|s| s.sidebar_width = w);
            }
        });
    }
    {
        let (sb, p) = (Rc::downgrade(&sb), Rc::downgrade(pane));
        pane.set_path_handler(move || {
            if let (Some(sb), Some(p)) = (sb.upgrade(), p.upgrade()) {
                sb.set_current(p.doc.borrow().path.clone());
            }
        });
    }
    {
        let sb = Rc::downgrade(&sb);
        live.on_config(move |c| if let Some(s) = sb.upgrade() { s.set_show_hidden(c.show_hidden) });
    }
    if visible && !has_file {
        let sb = sb.clone();
        glib::idle_add_local_once(move || sb.focus_list());
    }
    sb
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    fn spin(ms: u64) {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end {
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Run from `gtk_suite`: key bindings are registered, and the panel toggles and persists.
    pub(crate) fn window_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-window-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("notes")).unwrap();
        fs::write(d.join("notes/a.md"), "# a\n").unwrap();
        fs::write(d.join("config.toml"), "").unwrap();
        let state_path = d.join("state.toml");
        let app = Application::builder().application_id("dev.ghostmd.test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
        if app.register(gio::Cancellable::NONE).is_err() {
            eprintln!("window_flow: cannot register the application, skipped");
            return;
        }
        let paths = Some((d.join("config.toml"), state_path.clone()));

        // started with a file: panel hidden the first time, rooted at the file's folder
        let win = build_with(&app, Some(d.join("notes/a.md")), false, 0, paths.clone());
        win.present();
        let paned = win.child().and_downcast::<gtk4::Paned>().expect("paned");
        let sb = paned.start_child().expect("side panel");
        assert!(!sb.get_visible());
        let accels = |name: &str| app.accels_for_action(&format!("win.{name}")).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (name, key) in [
            ("sidebar", "<Control>b"), ("filter", "<Control>p"), ("zoom-in", "<Control>plus"), ("zoom-in", "<Control>equal"),
            ("zoom-in", "<Control>KP_Add"), ("zoom-out", "<Control>minus"), ("zoom-out", "<Control>KP_Subtract"),
            ("zoom-reset", "<Control>0"),
        ] {
            assert!(accels(name).iter().any(|a| a == key), "win.{name} lacks {key}: {:?}", accels(name));
        }
        assert!(gio::prelude::ActionGroupExt::has_action(&win, "sidebar"), "{:?}", gio::prelude::ActionGroupExt::list_actions(&win));
        gio::prelude::ActionGroupExt::activate_action(&win, "sidebar", None);
        assert!(sb.get_visible());
        spin(100);
        gio::prelude::ActionGroupExt::activate_action(&win, "zoom-in", None);
        gio::prelude::ActionGroupExt::activate_action(&win, "sidebar", None);
        assert!(!sb.get_visible());
        gio::prelude::ActionGroupExt::activate_action(&win, "filter", None);
        assert!(sb.get_visible(), "Ctrl+P shows the panel");
        win.close();
        let st = crate::state::load(&state_path);
        assert_eq!(st.sidebar_visible, Some(true), "visibility remembered");
        assert_eq!(st.zoom_delta, 1);
        assert_eq!(st.last_root.as_deref(), Some(d.join("notes").to_str().unwrap()));

        // started without a file: panel shown, last root restored from the state
        let win = build_with(&app, None, false, 0, paths);
        win.present();
        let paned = win.child().and_downcast::<gtk4::Paned>().unwrap();
        assert!(paned.start_child().unwrap().get_visible());
        win.close();
        crate::style::apply(&crate::config::Config::default());
        fs::remove_dir_all(&d).unwrap();
    }
}
