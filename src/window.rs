//! Main window: one pane, app actions, key bindings, dialogs.

use crate::links::Link;
use crate::pane::{Pane, SaveOutcome};
use gtk4::prelude::*;
use gtk4::{gio, glib, AlertDialog, Application, ApplicationWindow, FileDialog};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn build(app: &Application, file: Option<PathBuf>, edit: bool, ignored: usize) -> ApplicationWindow {
    let win = ApplicationWindow::builder()
        .application(app)
        .default_width(900)
        .default_height(640)
        .title("ghostmd")
        .build();
    win.add_css_class("ghostmd");
    let pane = Pane::new();
    win.set_child(Some(&pane.root));
    let live = crate::live_config::start(&pane);
    // (start-up note shown below, after the config message)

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
    // Links: Markdown opens here (Alt+Left goes back), the rest goes to the default handler.
    let history: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
    pane.set_link_handler({
        let (p, w, h) = (pane.clone(), win.clone(), history.clone());
        move |link| match link {
            Link::Markdown(path) => {
                let (p2, w2, h2) = (p.clone(), w.clone(), h.clone());
                guard_unsaved(&w, &p, move || {
                    let prev = p2.doc.borrow().path.clone();
                    open_path(&w2, &p2, &path);
                    if p2.doc.borrow().path.as_deref() == Some(path.as_path()) {
                        if let Some(prev) = prev { h2.borrow_mut().push(prev); }
                    }
                });
            }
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
