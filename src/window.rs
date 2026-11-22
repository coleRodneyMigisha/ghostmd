//! Windows: a side panel and a tree of split panes (M4), app actions, key bindings,
//! dialogs. `App` is the one running ghostmd: files opened from the desktop, or by a
//! second `ghostmd file.md`, arrive here and open as splits (D-036).

use crate::browse;
use crate::document::normal_path;
use crate::links::Link;
use crate::live_config::Live;
use crate::pane::{Pane, SaveOutcome};
use crate::sidebar::{Callbacks, Sidebar};
use gtk4::prelude::*;
use gtk4::{gio, glib, AlertDialog, Application, ApplicationWindow, Box as GBox, FileDialog, Orientation, Paned};
use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

/// Most panes in one window; a file opened from outside beyond this gets a new window.
pub const MAX_PANES: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir { Left, Right, Up, Down }

/// The running application: its windows, the shared config/zoom, where new files go.
pub struct App {
    pub app: Application,
    live: RefCell<Option<Rc<Live>>>,
    /// (config file, state file) overrides, for tests.
    paths: Option<(PathBuf, PathBuf)>,
    windows: RefCell<Vec<Rc<Win>>>,
    /// The window used last (focused, or opened into).
    last: RefCell<Weak<Win>>,
}

impl App {
    pub fn new(app: &Application, paths: Option<(PathBuf, PathBuf)>) -> Rc<App> {
        Rc::new(App { app: app.clone(), live: RefCell::new(None), paths, windows: RefCell::new(Vec::new()), last: RefCell::new(Weak::new()) })
    }

    /// The config/zoom handle, created with the first pane; later panes are registered.
    fn live_for(&self, pane: &Rc<Pane>) -> Rc<Live> {
        if let Some(l) = self.live.borrow().as_ref() {
            l.register(pane);
            return l.clone();
        }
        let l = match self.paths.clone() {
            Some((c, s)) => crate::live_config::start_at(pane, c, Some(s)),
            None => crate::live_config::start(pane),
        };
        *self.live.borrow_mut() = Some(l.clone());
        l
    }

    pub fn windows(&self) -> Vec<Rc<Win>> {
        self.windows.borrow().clone()
    }

    /// A new window showing `files` (each in its own split, as `open_files` does).
    pub fn new_window(self: &Rc<Self>, files: &[PathBuf], edit: bool) -> Rc<Win> {
        let w = Win::build(self, files.first().map(PathBuf::as_path));
        self.windows.borrow_mut().push(w.clone());
        *self.last.borrow_mut() = Rc::downgrade(&w);
        self.open_files(files, edit);
        w
    }

    /// Open files from outside (command line, file manager, a second `ghostmd`). A file
    /// already open gets the focus; otherwise it opens as a split to the right of the
    /// focused pane of the window used last, or in a new window once that one is full.
    pub fn open_files(self: &Rc<Self>, files: &[PathBuf], edit: bool) {
        for f in files {
            let path = normal_path(f);
            if let Some((w, p)) = self.find_open(&path) {
                w.set_current(&p);
                p.focus_view();
                w.win.present();
                continue;
            }
            let last = self.last.borrow().upgrade();
            let target = last.filter(|w| w.has_room())
                .or_else(|| self.windows().into_iter().find(|w| w.has_room()))
                .unwrap_or_else(|| self.new_window(&[], false));
            *self.last.borrow_mut() = Rc::downgrade(&target);
            target.open_external(&path, edit);
            target.win.present();
        }
    }

    fn find_open(&self, path: &Path) -> Option<(Rc<Win>, Rc<Pane>)> {
        self.windows().into_iter().find_map(|w| {
            let p = w.panes().into_iter().find(|p| p.path().as_deref() == Some(path))?;
            Some((w, p))
        })
    }

    /// `ghostmd` with no file while it is already running: bring a window forward.
    pub fn present_last(self: &Rc<Self>) {
        match self.last.borrow().upgrade().or_else(|| self.windows().into_iter().next()) {
            Some(w) => w.win.present(),
            None => { self.new_window(&[], false); }
        }
    }
}

pub struct Win {
    pub win: ApplicationWindow,
    app: Weak<App>,
    live: Rc<Live>,
    sidebar: OnceCell<Rc<Sidebar>>,
    /// Holds the root of the split tree (a pane, or a Paned of panes).
    holder: GBox,
    panes: RefCell<Vec<Rc<Pane>>>,
    current: RefCell<Rc<Pane>>,
}

impl Win {
    fn build(app: &Rc<App>, first: Option<&Path>) -> Rc<Win> {
        let win = ApplicationWindow::builder()
            .application(&app.app)
            .default_width(900)
            .default_height(640)
            .title("ghostmd")
            .build();
        win.add_css_class("ghostmd");
        win.set_titlebar(Some(&header()));
        let pane = Pane::new();
        let live = app.live_for(&pane);
        let holder = GBox::new(Orientation::Horizontal, 0);
        holder.set_hexpand(true);
        holder.set_vexpand(true);
        pane.root.set_hexpand(true);
        holder.append(&pane.root);
        pane.root.add_css_class("focused");
        let w = Rc::new(Win {
            win: win.clone(), app: Rc::downgrade(app), live, sidebar: OnceCell::new(), holder,
            panes: RefCell::new(Vec::new()), current: RefCell::new(pane.clone()),
        });
        w.adopt(&pane);
        let has_file = first.is_some();
        let file_dir = first.map(normal_path).and_then(|f| f.parent().map(Path::to_path_buf));
        let sb = w.build_sidebar(file_dir, has_file);
        let _ = w.sidebar.set(sb);
        w.update_title();
        w.wire_actions();
        w.wire_close();
        {
            let (wk, a) = (Rc::downgrade(&w), Rc::downgrade(app));
            win.connect_is_active_notify(move |win| {
                let (Some(w), Some(a)) = (wk.upgrade(), a.upgrade()) else { return };
                if !win.is_active() { return; }
                *a.last.borrow_mut() = Rc::downgrade(&w);
                // Re-check the files when the window regains focus (D-012), once per document.
                let mut seen: Vec<Rc<crate::pane::Shared>> = Vec::new();
                for p in w.panes() {
                    let sh = p.sh();
                    if seen.iter().any(|s| Rc::ptr_eq(s, &sh)) { continue; }
                    seen.push(sh);
                    p.check_disk();
                }
            });
        }
        {
            let (wk, a) = (Rc::downgrade(&w), Rc::downgrade(app));
            win.connect_destroy(move |_| {
                let (Some(w), Some(a)) = (wk.upgrade(), a.upgrade()) else { return };
                a.windows.borrow_mut().retain(|x| !Rc::ptr_eq(x, &w));
                for p in w.panes.take() { p.detach(); }
            });
        }
        w
    }

    pub fn panes(&self) -> Vec<Rc<Pane>> {
        self.panes.borrow().clone()
    }

    pub fn current(&self) -> Rc<Pane> {
        self.current.borrow().clone()
    }

    pub fn sidebar(&self) -> Rc<Sidebar> {
        self.sidebar.get().expect("side panel built").clone()
    }

    fn has_room(&self) -> bool {
        self.panes.borrow().len() < MAX_PANES
    }

    /// Wire a new pane into this window: links, path changes, focus.
    fn adopt(self: &Rc<Self>, pane: &Rc<Pane>) {
        let w = Rc::downgrade(self);
        pane.set_link_handler(move |link, ctrl| {
            let Some(w) = w.upgrade() else { return };
            match link {
                Link::Markdown(path) if ctrl => w.open_in_new_split(&path),
                Link::Markdown(path) => w.open_md(path),
                Link::File(path) => launch(&w.win, &gio::File::for_path(path).uri()),
                Link::External(uri) => launch(&w.win, &uri),
                Link::Anchor(_) | Link::Nothing => {}
            }
        });
        let (w, p) = (Rc::downgrade(self), Rc::downgrade(pane));
        pane.set_path_handler(move || {
            let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) else { return };
            if Rc::ptr_eq(&w.current(), &p) {
                if let Some(sb) = w.sidebar.get() { sb.set_current(p.path()); }
                w.update_title();
            }
        });
        let (w, p) = (Rc::downgrade(self), Rc::downgrade(pane));
        pane.set_focus_handler(move || {
            if let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) { w.set_current(&p); }
        });
        self.panes.borrow_mut().push(pane.clone());
        self.update_classes();
    }

    /// Make `pane` the one that keys, the side panel and Ctrl+O act on.
    pub fn set_current(&self, pane: &Rc<Pane>) {
        let old = self.current.replace(pane.clone());
        if !Rc::ptr_eq(&old, pane) {
            old.root.remove_css_class("focused");
        }
        pane.root.add_css_class("focused");
        if let Some(sb) = self.sidebar.get() { sb.set_current(pane.path()); }
        self.update_title();
    }

    fn update_classes(&self) {
        if self.panes.borrow().len() > 1 { self.win.add_css_class("split") } else { self.win.remove_css_class("split") }
    }

    fn update_title(&self) {
        let name = self.current().path().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        self.win.set_title(Some(&format!("{} - ghostmd", name.unwrap_or_else(|| "untitled".into()))));
    }

    /// Split the focused pane: the new pane shows the same document and gets the focus.
    /// The new pane goes right (Horizontal) or below (Vertical).
    pub fn split(self: &Rc<Self>, orient: Orientation) -> Option<Rc<Pane>> {
        self.split_at(orient, false)
    }

    /// As `split`, with `before` putting the new pane left or above instead.
    pub fn split_at(self: &Rc<Self>, orient: Orientation, before: bool) -> Option<Rc<Pane>> {
        let cur = self.current();
        if !self.has_room() {
            cur.message(&format!("{MAX_PANES} panes is the most in one window"));
            return None;
        }
        let line = cur.top_source_line();
        let np = cur.split_off();
        np.root.set_hexpand(true);
        self.live.register(&np);
        self.adopt(&np);
        let paned = Paned::new(orient);
        paned.add_css_class("ghostmd-split");
        paned.set_resize_start_child(true);
        paned.set_resize_end_child(true);
        paned.set_shrink_start_child(false);
        paned.set_shrink_end_child(false);
        swap_in(cur.root.upcast_ref(), paned.upcast_ref());
        let (first, second) = if before { (&np.root, &cur.root) } else { (&cur.root, &np.root) };
        paned.set_start_child(Some(first));
        paned.set_end_child(Some(second));
        // Halve once the Paned has a size.
        paned.add_tick_callback(move |p, _| {
            let size = if p.orientation() == Orientation::Horizontal { p.width() } else { p.height() };
            if size <= 0 { return glib::ControlFlow::Continue; }
            p.set_position(size / 2);
            glib::ControlFlow::Break
        });
        np.scroll_to_source_line(line);
        self.set_current(&np);
        np.focus_view();
        Some(np)
    }

    /// Close a pane (asking first if it holds the only copy of unsaved edits). The last
    /// pane closes the window, through the window's own guard.
    pub fn close_pane(self: &Rc<Self>, pane: &Rc<Pane>) {
        if self.panes.borrow().len() <= 1 {
            self.win.close();
            return;
        }
        let (w, p) = (self.clone(), pane.clone());
        let remove = move || w.remove_pane(&p);
        if pane.is_dirty() && pane.is_last_view() {
            let (w, p) = (self.clone(), pane.clone());
            ask(&self.win, "Unsaved changes", "Save before closing this pane?", &["Cancel", "Discard", "Save"], move |i| match i {
                1 => remove(),
                2 => save(&w.win, &p, false, move |ok| if ok { remove() }),
                _ => {}
            });
        } else {
            remove();
        }
    }

    fn remove_pane(self: &Rc<Self>, pane: &Rc<Pane>) {
        let Some(paned) = pane.root.parent().and_downcast::<Paned>() else { return };
        let me: &gtk4::Widget = pane.root.upcast_ref();
        let other = if paned.start_child().as_ref() == Some(me) { paned.end_child() } else { paned.start_child() };
        let Some(other) = other else { return };
        // Drop the focus first: GTK warns when a Paned loses its focused child.
        gtk4::prelude::GtkWindowExt::set_focus(&self.win, gtk4::Widget::NONE);
        paned.set_start_child(gtk4::Widget::NONE);
        paned.set_end_child(gtk4::Widget::NONE);
        swap_in(paned.upcast_ref(), &other);
        pane.detach();
        self.panes.borrow_mut().retain(|p| !Rc::ptr_eq(p, pane));
        self.update_classes();
        let next = self.panes().into_iter()
            .find(|p| p.root.upcast_ref::<gtk4::Widget>() == &other || p.root.is_ancestor(&other))
            .unwrap_or_else(|| self.panes()[0].clone());
        self.set_current(&next);
        next.focus_view();
    }

    /// Move the focus to the nearest pane in `dir` (by position on screen).
    pub fn focus_dir(&self, dir: Dir) {
        let cur = self.current();
        let Some(c) = cur.root.compute_bounds(&self.win) else { return };
        let mut best: Option<(f32, f32, Rc<Pane>)> = None;
        for p in self.panes() {
            if Rc::ptr_eq(&p, &cur) { continue; }
            let Some(b) = p.root.compute_bounds(&self.win) else { continue };
            let ov = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0);
            let (gap, overlap) = match dir {
                Dir::Right => (b.x() - (c.x() + c.width()), ov(c.y(), c.y() + c.height(), b.y(), b.y() + b.height())),
                Dir::Left => (c.x() - (b.x() + b.width()), ov(c.y(), c.y() + c.height(), b.y(), b.y() + b.height())),
                Dir::Down => (b.y() - (c.y() + c.height()), ov(c.x(), c.x() + c.width(), b.x(), b.x() + b.width())),
                Dir::Up => (c.y() - (b.y() + b.height()), ov(c.x(), c.x() + c.width(), b.x(), b.x() + b.width())),
            };
            if gap < -2.0 || overlap <= 0.0 { continue; }
            let better = match &best { None => true, Some((g, o, _)) => gap < *g - 0.5 || ((gap - *g).abs() <= 0.5 && overlap > *o) };
            if better { best = Some((gap, overlap, p)); }
        }
        if let Some((_, _, p)) = best {
            self.set_current(&p);
            p.focus_view();
        }
    }

    /// Open a Markdown file in the focused pane (links, side panel); Alt+Left goes back.
    fn open_md(self: &Rc<Self>, path: PathBuf) {
        let p = self.current();
        let path = normal_path(&path);
        if p.path().as_deref() == Some(path.as_path()) {
            p.focus_view();
            return;
        }
        let w = self.clone();
        guard_unsaved(&self.win, &p.clone(), move || {
            let prev = p.path();
            open_path(&w.win, &p, &path);
            if p.path().as_deref() == Some(path.as_path()) {
                if let Some(prev) = prev { p.history.borrow_mut().push(prev); }
            }
            w.update_title();
        });
    }

    /// Ctrl+click on a link: open it in a new split to the right.
    fn open_in_new_split(self: &Rc<Self>, path: &Path) {
        let Some(np) = self.split(Orientation::Horizontal) else { return };
        if let Err(e) = np.load(path) {
            self.remove_pane(&np);
            ask(&self.win, "Cannot open file", &format!("{}: {e}", path.display()), &["OK"], |_| {});
        }
        self.update_title();
    }

    /// A file from outside: into the focused pane if it is empty, else a new split.
    fn open_external(self: &Rc<Self>, path: &Path, edit: bool) {
        let cur = self.current();
        let empty = cur.path().is_none() && !cur.is_dirty();
        let target = if empty { cur.clone() } else {
            match self.split(Orientation::Horizontal) { Some(p) => p, None => return }
        };
        match target.load(path) {
            Ok(()) => {
                if edit { target.toggle_mode(); }
                self.set_current(&target);
                target.focus_view();
            }
            Err(e) => {
                eprintln!("ghostmd: cannot open {}: {e}", path.display());
                if !empty { self.remove_pane(&target); }
                self.current().message(&format!("cannot open {}: {e}", path.display()));
            }
        }
        self.update_title();
    }

    fn wire_actions(self: &Rc<Self>) {
        let app = self.app.upgrade().expect("app alive").app.clone();
        let w = Rc::downgrade(self);
        let on = move |f: fn(&Rc<Win>)| {
            let w = w.clone();
            move || if let Some(w) = w.upgrade() { f(&w) }
        };
        let win = &self.win;
        action(win, &app, "toggle", "<Control>e", on(|w| { w.current().toggle_mode(); w.update_title(); }));
        action(win, &app, "save", "<Control>s", on(|w| { let w2 = w.clone(); save(&w.win, &w.current(), false, move |_| w2.update_title()) }));
        action(win, &app, "open", "<Control>o", on(|w| {
            let (w2, p) = (w.clone(), w.current());
            guard_unsaved(&w.win, &p, move || open_dialog(&w2));
        }));
        action(win, &app, "back", "<Alt>Left", on(|w| {
            let p = w.current();
            let Some(prev) = p.history.borrow_mut().pop() else { return };
            let w2 = w.clone();
            guard_unsaved(&w.win, &p.clone(), move || { open_path(&w2.win, &p, &prev); w2.update_title(); });
        }));
        // Splits (Ghostty's keys, D-035).
        action(win, &app, "split-right", "<Control><Shift>o", on(|w| { w.split(Orientation::Horizontal); }));
        action(win, &app, "split-down", "<Control><Shift>e", on(|w| { w.split(Orientation::Vertical); }));
        action(win, &app, "close-pane", "<Control><Shift>w", on(|w| w.close_pane(&w.current())));
        // No keys of their own (Ghostty has none either); in the titlebar menu.
        action_keys(win, &app, "split-left", &[], on(|w| { w.split_at(Orientation::Horizontal, true); }));
        action_keys(win, &app, "split-up", &[], on(|w| { w.split_at(Orientation::Vertical, true); }));
        action(win, &app, "focus-left", "<Control><Alt>Left", on(|w| w.focus_dir(Dir::Left)));
        action(win, &app, "focus-right", "<Control><Alt>Right", on(|w| w.focus_dir(Dir::Right)));
        action(win, &app, "focus-up", "<Control><Alt>Up", on(|w| w.focus_dir(Dir::Up)));
        action(win, &app, "focus-down", "<Control><Alt>Down", on(|w| w.focus_dir(Dir::Down)));
        // Zoom (D-029). Several accelerators each: the shifted and unshifted keys differ by layout.
        action_keys(win, &app, "zoom-in", &["<Control>plus", "<Control>equal", "<Control><Shift>equal", "<Control>KP_Add"], on(|w| w.live.zoom_step(1)));
        action_keys(win, &app, "zoom-out", &["<Control>minus", "<Control>KP_Subtract", "<Control>underscore"], on(|w| w.live.zoom_step(-1)));
        action_keys(win, &app, "zoom-reset", &["<Control>0", "<Control>KP_0"], on(|w| w.live.zoom_reset()));
        // Ctrl + wheel. Capture phase so the scrolled window never sees it.
        {
            let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            wheel.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let (l, acc) = (self.live.clone(), std::cell::Cell::new(0.0f64));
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
        action(win, &app, "sidebar", "<Control>b", on(|w| {
            let sb = w.sidebar();
            let show = !sb.widget.get_visible();
            set_sidebar_visible(&sb, &paned_of(&sb), &w.live, show);
            if show { sb.focus_list() } else { w.current().focus_view() }
        }));
        action(win, &app, "filter", "<Control>p", on(|w| {
            let sb = w.sidebar();
            if !sb.widget.get_visible() { set_sidebar_visible(&sb, &paned_of(&sb), &w.live, true); }
            sb.focus_filter();
        }));
        action(win, &app, "quit", "<Control>q", on(|w| w.win.close()));
    }

    /// Closing the window asks once for every document whose only views are here.
    fn wire_close(self: &Rc<Self>) {
        let allow = Rc::new(std::cell::Cell::new(false));
        let w = Rc::downgrade(self);
        self.win.connect_close_request(move |win| {
            let Some(w) = w.upgrade() else { return glib::Propagation::Proceed };
            let unsaved = w.unsaved_here();
            if allow.get() || unsaved.is_empty() {
                w.live.flush();
                return glib::Propagation::Proceed;
            }
            let (win, allow) = (win.clone(), allow.clone());
            let n = unsaved.len();
            let detail = if n == 1 { "Save before closing?".to_string() } else { format!("{n} documents have unsaved changes. Save them before closing?") };
            let win2 = win.clone();
            ask(&win, "Unsaved changes", &detail, &["Cancel", "Discard", if n == 1 { "Save" } else { "Save all" }], move |i| match i {
                1 => { allow.set(true); win2.close(); }
                2 => {
                    let (w3, allow) = (win2.clone(), allow.clone());
                    save_all(&win2, unsaved, move || { allow.set(true); w3.close(); });
                }
                _ => {}
            });
            glib::Propagation::Stop
        });
    }

    /// One pane per dirty document that no other window shows.
    fn unsaved_here(&self) -> Vec<Rc<Pane>> {
        let mine = self.panes();
        let mut out: Vec<Rc<Pane>> = Vec::new();
        for p in &mine {
            if !p.is_dirty() || out.iter().any(|q| Rc::ptr_eq(&q.sh(), &p.sh())) { continue; }
            let elsewhere = p.sh().panes().iter().any(|q| !mine.iter().any(|m| Rc::ptr_eq(m, q)));
            if !elsewhere { out.push(p.clone()); }
        }
        out
    }

    /// The window's content: side panel and the split tree in a Paned. The panel starts
    /// shown when ghostmd is started without a file, otherwise as last left.
    fn build_sidebar(self: &Rc<Self>, file_dir: Option<PathBuf>, has_file: bool) -> Rc<Sidebar> {
        let live = &self.live;
        let st = live.state();
        let (w1, w2) = (Rc::downgrade(self), Rc::downgrade(self));
        let sb = Sidebar::new(live.config().show_hidden, Callbacks {
            open: Rc::new(move |path: PathBuf| if let Some(w) = w1.upgrade() { w.open_md(path) }),
            root_changed: Rc::new({
                let l = live.clone();
                move |dir: &Path| { let d = dir.display().to_string(); l.update_state(|s| s.last_root = Some(d)); }
            }),
            leave: Rc::new(move || if let Some(w) = w2.upgrade() { w.current().focus_view() }),
        });
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let saved = st.last_root.as_deref().map(Path::new);
        // The open file's folder wins; with no file, the last folder, else $HOME.
        let root = match file_dir.filter(|d| d.is_dir()) {
            Some(d) => d,
            None => browse::usable_root(saved, home.as_deref()),
        };
        sb.set_root(root);
        sb.set_current(self.current().path());
        let visible = if has_file { st.sidebar_visible.unwrap_or(false) } else { true };
        sb.widget.set_visible(visible);

        let paned = Paned::new(Orientation::Horizontal);
        paned.add_css_class("ghostmd-paned");
        paned.set_start_child(Some(&sb.widget));
        paned.set_end_child(Some(&self.holder));
        paned.set_resize_start_child(false);
        paned.set_shrink_start_child(false);
        paned.set_resize_end_child(true);
        paned.set_shrink_end_child(false);
        paned.set_position(st.sidebar_width);
        self.win.set_child(Some(&paned));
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
            let sb = Rc::downgrade(&sb);
            live.on_config(move |c| if let Some(s) = sb.upgrade() { s.set_show_hidden(c.show_hidden) });
        }
        if visible && !has_file {
            let sb = sb.clone();
            glib::idle_add_local_once(move || sb.focus_list());
        }
        sb
    }
}

/// Title bar with a split button next to the window buttons; its menu lists the
/// split actions with their keys (GTK shows the accelerators itself).
fn header() -> gtk4::HeaderBar {
    let menu = gio::Menu::new();
    let splits = gio::Menu::new();
    splits.append(Some("Split right"), Some("win.split-right"));
    splits.append(Some("Split down"), Some("win.split-down"));
    splits.append(Some("Split left"), Some("win.split-left"));
    splits.append(Some("Split up"), Some("win.split-up"));
    menu.append_section(None, &splits);
    let close = gio::Menu::new();
    close.append(Some("Close pane"), Some("win.close-pane"));
    menu.append_section(None, &close);
    // The icon is drawn (a pane with a divider) in the titlebar's text colour, so it
    // follows the theme and needs no icon file.
    let icon = gtk4::DrawingArea::builder().content_width(16).content_height(16).build();
    icon.set_draw_func(|da, cr, w, h| {
        let c = da.color();
        cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
        cr.set_line_width(1.5);
        let (x, y, ww, hh) = (1.5, 2.5, w as f64 - 3.0, h as f64 - 5.0);
        cr.rectangle(x, y, ww, hh);
        cr.move_to(x + ww / 2.0, y);
        cr.line_to(x + ww / 2.0, y + hh);
        let _ = cr.stroke();
    });
    let button = gtk4::MenuButton::builder()
        .child(&icon)
        .tooltip_text("Split")
        .menu_model(&menu)
        .has_frame(false)
        .build();
    button.add_css_class("split-button");
    let bar = gtk4::HeaderBar::new();
    bar.pack_end(&button);
    bar
}

/// Put `new` where `old` is (in a Paned slot or in the holder box); `old` is unparented.
fn swap_in(old: &gtk4::Widget, new: &gtk4::Widget) {
    let Some(parent) = old.parent() else { return };
    if let Some(p) = parent.downcast_ref::<Paned>() {
        if p.start_child().as_ref() == Some(old) { p.set_start_child(Some(new)) } else { p.set_end_child(Some(new)) }
    } else if let Some(b) = parent.downcast_ref::<GBox>() {
        b.remove(old);
        b.append(new);
    }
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

/// Show a modal choice. `buttons[0]` is the cancel button; callback gets the index.
fn ask(win: &ApplicationWindow, msg: &str, detail: &str, buttons: &[&str], f: impl FnOnce(i32) + 'static) {
    let d = AlertDialog::builder()
        .message(msg).detail(detail).buttons(buttons.to_vec())
        .cancel_button(0).default_button(0).modal(true).build();
    d.choose(Some(win), gio::Cancellable::NONE, move |r| f(r.unwrap_or(0)));
}

/// Run `then` once the pane may drop its document: clean, or shown by another pane too.
fn guard_unsaved(win: &ApplicationWindow, pane: &Rc<Pane>, then: impl FnOnce() + 'static) {
    if !pane.is_dirty() || !pane.is_last_view() { return then(); }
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

fn open_dialog(w: &Rc<Win>) {
    let (w2, p) = (w.clone(), w.current());
    FileDialog::new().open(Some(&w.win), gio::Cancellable::NONE, move |r| {
        if let Some(path) = r.ok().and_then(|f| f.path()) {
            open_path(&w2.win, &p, &path);
            w2.update_title();
        }
    });
}

/// Save each pane's document in turn; `done` only if all were written.
fn save_all(win: &ApplicationWindow, mut panes: Vec<Rc<Pane>>, done: impl FnOnce() + 'static) {
    if panes.is_empty() { return done(); }
    let p = panes.remove(0);
    let w = win.clone();
    save(win, &p, false, move |ok| if ok { save_all(&w, panes, done) });
}

/// Save with conflict handling. `done(true)` is called only if the file was written.
fn save(win: &ApplicationWindow, pane: &Rc<Pane>, force: bool, done: impl FnOnce(bool) + 'static) {
    match pane.save(force) {
        SaveOutcome::Saved => done(true),
        SaveOutcome::NeedPath => {
            let (w, p) = (win.clone(), pane.clone());
            FileDialog::new().save(Some(win), gio::Cancellable::NONE, move |r| {
                let Some(path) = r.ok().and_then(|f| f.path()) else { return done(false) };
                match p.save_as(&path) {
                    SaveOutcome::Saved => done(true),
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
                        if let Err(e) = p.reload() { p.message(&format!("reload failed: {e}")); }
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

fn paned_of(sb: &Rc<Sidebar>) -> Paned {
    sb.widget.parent().and_downcast::<Paned>().expect("the side panel sits in a Paned")
}

fn set_sidebar_visible(sb: &Rc<Sidebar>, paned: &Paned, live: &Rc<Live>, show: bool) {
    sb.widget.set_visible(show);
    if show {
        paned.set_position(live.state().sidebar_width);
    }
    live.update_state(|s| s.sidebar_visible = Some(show));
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

    thread_local! {
        /// One registered GApplication for all window tests (an id registers once per process).
        static TEST_APP: std::cell::OnceCell<Option<Application>> = const { std::cell::OnceCell::new() };
    }

    fn test_app(d: &Path) -> Option<Rc<App>> {
        let app = TEST_APP.with(|c| c.get_or_init(|| {
            let app = Application::builder().application_id("dev.ghostmd.test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
            app.register(gio::Cancellable::NONE).ok().map(|_| app)
        }).clone());
        let Some(app) = app else {
            eprintln!("window tests: cannot register the application, skipped");
            return None;
        };
        Some(App::new(&app, Some((d.join("config.toml"), d.join("state.toml")))))
    }

    /// Run from `gtk_suite`: key bindings are registered, and the panel toggles and persists.
    pub(crate) fn window_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-window-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("notes")).unwrap();
        fs::write(d.join("notes/a.md"), "# a\n").unwrap();
        fs::write(d.join("config.toml"), "").unwrap();
        let state_path = d.join("state.toml");
        let Some(ctx) = test_app(&d) else { return };
        let app = ctx.app.clone();

        // started with a file: panel hidden the first time, rooted at the file's folder
        let w = ctx.new_window(&[d.join("notes/a.md")], false);
        let win = w.win.clone();
        win.present();
        let paned = win.child().and_downcast::<gtk4::Paned>().expect("paned");
        let sb = paned.start_child().expect("side panel");
        assert!(!sb.get_visible());
        let accels = |name: &str| app.accels_for_action(&format!("win.{name}")).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (name, key) in [
            ("sidebar", "<Control>b"), ("filter", "<Control>p"), ("zoom-in", "<Control>plus"), ("zoom-in", "<Control>equal"),
            ("zoom-in", "<Control>KP_Add"), ("zoom-out", "<Control>minus"), ("zoom-out", "<Control>KP_Subtract"),
            ("zoom-reset", "<Control>0"), ("split-right", "<Control><Shift>o"), ("split-down", "<Control><Shift>e"),
            ("close-pane", "<Control><Shift>w"), ("focus-left", "<Control><Alt>Left"), ("focus-right", "<Control><Alt>Right"),
            ("focus-up", "<Control><Alt>Up"), ("focus-down", "<Control><Alt>Down"),
        ] {
            let parsed = |a: &str| gtk4::accelerator_parse(a);
            assert!(accels(name).iter().any(|a| parsed(a) == parsed(key)), "win.{name} lacks {key}: {:?}", accels(name));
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
        spin(50);
        let st = crate::state::load(&state_path);
        assert_eq!(st.sidebar_visible, Some(true), "visibility remembered");
        assert_eq!(st.zoom_delta, 1);
        assert_eq!(st.last_root.as_deref(), Some(d.join("notes").to_str().unwrap()));

        // started without a file: panel shown, last root restored from the state
        let w = ctx.new_window(&[], false);
        w.win.present();
        let paned = w.win.child().and_downcast::<gtk4::Paned>().unwrap();
        assert!(paned.start_child().unwrap().get_visible());
        w.win.close();
        crate::style::apply(&crate::config::Config::default());
        fs::remove_dir_all(&d).unwrap();
    }

    fn text(p: &Pane) -> String {
        let b = p.buf();
        b.text(&b.start_iter(), &b.end_iter(), false).to_string()
    }

    /// Run from `gtk_suite`: splits share the document, focus moves by direction, closing
    /// keeps the rest, and files from outside open as splits, then in a new window.
    pub(crate) fn split_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-split-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("config.toml"), "").unwrap();
        for i in 0..12 { fs::write(d.join(format!("f{i}.md")), format!("# file {i}\n")).unwrap(); }
        let Some(ctx) = test_app(&d) else { return };
        let w = ctx.new_window(&[d.join("f0.md")], false);
        w.win.set_default_size(1000, 700);
        w.win.present();
        spin(150);
        let a = w.current();

        // split right: same document, one buffer, edits show in both
        let b = w.split(Orientation::Horizontal).expect("split");
        assert_eq!(w.panes().len(), 2);
        assert!(Rc::ptr_eq(&w.current(), &b));
        assert_eq!(b.path(), a.path());
        assert_eq!(a.buf(), b.buf(), "one buffer");
        a.buf().insert(&mut a.buf().end_iter(), "shared edit\n");
        assert!(text(&b).ends_with("shared edit\n") && b.is_dirty());
        assert!(!a.is_last_view());
        // own mode per pane
        b.toggle_mode();
        assert_ne!(a.mode(), b.mode());
        assert!(matches!(a.save(false), SaveOutcome::Saved));
        assert!(!b.is_dirty(), "saved once for both");

        // split down from b, then move the focus around by direction
        let c = w.split(Orientation::Vertical).expect("split down");
        spin(200);
        w.focus_dir(Dir::Left);
        assert!(Rc::ptr_eq(&w.current(), &a), "left of c is a");
        w.focus_dir(Dir::Right);
        assert!(Rc::ptr_eq(&w.current(), &b) || Rc::ptr_eq(&w.current(), &c), "right of a is b or c");
        w.set_current(&c);
        w.focus_dir(Dir::Up);
        assert!(Rc::ptr_eq(&w.current(), &b), "up from c is b");
        w.focus_dir(Dir::Down);
        assert!(Rc::ptr_eq(&w.current(), &c));

        // opening another file in c detaches it from the shared document
        c.load(&d.join("f1.md")).unwrap();
        assert_ne!(c.buf(), a.buf());
        assert_eq!(text(&a), text(&b));
        assert!(a.buf().text(&a.buf().start_iter(), &a.buf().end_iter(), false).contains("file 0"));
        // opening f0 in c again joins the existing document instead of reading it twice
        c.load(&d.join("./f0.md")).unwrap();
        assert_eq!(c.buf(), a.buf());

        // split left / up put the new pane first
        w.set_current(&a);
        let l = w.split_at(Orientation::Horizontal, true).expect("split left");
        let pl = l.root.parent().and_downcast::<Paned>().unwrap();
        assert_eq!(pl.start_child().as_ref(), Some(l.root.upcast_ref::<gtk4::Widget>()));
        w.close_pane(&l);
        w.set_current(&c);

        // the titlebar has the split menu button with all split actions
        let hb = w.win.titlebar().and_downcast::<gtk4::HeaderBar>().expect("header bar");
        let mut child = hb.first_child();
        let mut found = None;
        while let Some(c) = child {
            let mut stack = vec![c.clone()];
            while let Some(x) = stack.pop() {
                if let Ok(m) = x.clone().downcast::<gtk4::MenuButton>() { found = Some(m); }
                let mut k = x.first_child();
                while let Some(y) = k { stack.push(y.clone()); k = y.next_sibling(); }
            }
            child = c.next_sibling();
        }
        let mb = found.expect("split button");
        let model = mb.menu_model().unwrap();
        let mut acts = vec![];
        for sec in 0..model.n_items() {
            let sub = model.item_link(sec, "section").unwrap();
            for i in 0..sub.n_items() {
                acts.push(sub.item_attribute_value(i, "action", None).and_then(|v| v.get::<String>()).unwrap());
            }
        }
        assert_eq!(acts, ["win.split-right", "win.split-down", "win.split-left", "win.split-up", "win.close-pane"]);
        for a in &acts { assert!(gio::prelude::ActionGroupExt::has_action(&w.win, a.trim_start_matches("win."))); }

        // close c: the tree collapses, b keeps its place
        w.close_pane(&c);
        assert_eq!(w.panes().len(), 2);
        assert!(w.panes().iter().all(|p| p.root.parent().is_some()));

        // from outside: an open file gets the focus, a new one opens as a split
        w.set_current(&a);
        ctx.open_files(&[d.join("f0.md")], false);
        assert_eq!(w.panes().len(), 2, "already open: no new pane");
        ctx.open_files(&[d.join("f2.md")], true);
        assert_eq!(w.panes().len(), 3);
        assert_eq!(w.current().path(), Some(d.join("f2.md")));
        assert_eq!(w.current().mode(), crate::document::Mode::Edit, "--edit opens in edit mode");
        // fill to the cap, then the next file gets a new window
        let more: Vec<PathBuf> = (3..12).map(|i| d.join(format!("f{i}.md"))).collect();
        ctx.open_files(&more, false);
        assert_eq!(w.panes().len(), MAX_PANES);
        assert_eq!(ctx.windows().len(), 2, "overflow opens a second window");
        let w2 = ctx.windows()[1].clone();
        assert_eq!(w2.panes().len(), 3, "{:?}", w2.panes().iter().map(|p| p.path()).collect::<Vec<_>>());
        assert!(w.split(Orientation::Horizontal).is_none(), "manual split refused at the cap");
        // a missing file leaves no empty split behind
        ctx.open_files(&[d.join("nope.md")], false);
        assert_eq!(w2.panes().len(), 3);
        w2.win.close();
        w.win.close();
        spin(50);
        crate::style::apply(&crate::config::Config::default());
        fs::remove_dir_all(&d).unwrap();
    }
}
