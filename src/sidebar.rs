//! The side panel: a path bar (Up, Home, Open folder) over a list of the current
//! folder's sub-folders and Markdown files (D-030). Listing runs on a worker thread
//! and the folder is watched with `notify`; nothing here blocks the main loop.

use crate::browse::{self, Entry, Listing};
use crate::watch::DirWatcher;
use gtk4::prelude::*;
use gtk4::{
    gdk, gio, glib, Box as GBox, Button, Entry as GEntry, Label, ListItem, ListScrollFlags, ListView, Orientation,
    ScrolledWindow, SignalListItemFactory, SingleSelection, StringList,
};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

pub struct Callbacks {
    /// A Markdown file was chosen.
    pub open: Rc<dyn Fn(PathBuf)>,
    /// The shown folder changed (to remember it).
    pub root_changed: Rc<dyn Fn(&Path)>,
    /// Escape: hand the focus back to the document.
    pub leave: Rc<dyn Fn()>,
}

pub struct Sidebar {
    pub widget: GBox,
    path_label: Label,
    status: Label,
    filter: GEntry,
    list: ListView,
    model: StringList,
    selection: SingleSelection,
    root: RefCell<PathBuf>,
    all: RefCell<Vec<Entry>>,
    shown: Rc<RefCell<Vec<Entry>>>,
    more: Rc<Cell<usize>>,
    current: Rc<RefCell<Option<PathBuf>>>,
    show_hidden: Cell<bool>,
    generation: Cell<u64>,
    watcher: RefCell<Option<DirWatcher>>,
    watch_tx: async_channel::Sender<()>,
    pending_select: RefCell<Option<PathBuf>>,
    cb: Callbacks,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

fn flat(label: &str, tip: &str) -> Button {
    let b = Button::with_label(label);
    b.add_css_class("sidebar-button");
    b.set_has_frame(false);
    b.set_tooltip_text(Some(tip));
    b
}

impl Sidebar {
    pub fn new(show_hidden: bool, cb: Callbacks) -> Rc<Sidebar> {
        let shown: Rc<RefCell<Vec<Entry>>> = Rc::default();
        let more: Rc<Cell<usize>> = Rc::default();
        let current: Rc<RefCell<Option<PathBuf>>> = Rc::default();

        let model = StringList::new(&[]);
        let selection = SingleSelection::new(Some(model.clone()));
        let factory = SignalListItemFactory::new();
        factory.connect_setup(|_, obj| {
            if let Some(item) = obj.downcast_ref::<ListItem>() {
                let l = Label::builder().xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).build();
                item.set_child(Some(&l));
            }
        });
        {
            let (shown, more, current) = (shown.clone(), more.clone(), current.clone());
            factory.connect_bind(move |_, obj| {
                let Some(item) = obj.downcast_ref::<ListItem>() else { return };
                let Some(label) = item.child().and_downcast::<Label>() else { return };
                for c in ["dir", "current", "more"] {
                    label.remove_css_class(c);
                }
                match shown.borrow().get(item.position() as usize) {
                    Some(e) => {
                        label.set_text(&if e.is_dir { format!("{}/", e.name) } else { e.name.clone() });
                        label.set_tooltip_text(Some(&e.path.display().to_string()));
                        if e.is_dir {
                            label.add_css_class("dir");
                        }
                        if current.borrow().as_deref() == Some(e.path.as_path()) {
                            label.add_css_class("current");
                        }
                        item.set_activatable(true);
                    }
                    None => {
                        label.set_text(&format!("… {} more", more.get()));
                        label.set_tooltip_text(Some("Only the first entries are listed; use the filter or open a sub-folder"));
                        label.add_css_class("more");
                        item.set_activatable(false);
                    }
                }
            });
        }
        let list = ListView::new(Some(selection.clone()), Some(factory));
        list.set_single_click_activate(true);
        list.add_css_class("sidebar-list");
        let scroll = ScrolledWindow::builder().child(&list).vexpand(true).hscrollbar_policy(gtk4::PolicyType::Never).build();

        let up = flat("Up", "Parent folder (Alt+Up or Backspace in the list)");
        let home_btn = flat("Home", "Home folder");
        let open = flat("Open folder…", "Choose a folder to browse");
        let buttons = GBox::new(Orientation::Horizontal, 2);
        for b in [&up, &home_btn, &open] {
            buttons.append(b);
        }
        let path_label = Label::builder().xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::Start).build();
        path_label.add_css_class("sidebar-path");
        let status = Label::builder().xalign(0.0).build();
        status.add_css_class("sidebar-status");
        status.set_visible(false);
        let filter = GEntry::builder().placeholder_text("filter by name").build();
        filter.add_css_class("sidebar-filter");
        filter.set_visible(false);

        let widget = GBox::new(Orientation::Vertical, 0);
        widget.add_css_class("sidebar");
        for w in [buttons.upcast_ref::<gtk4::Widget>(), path_label.upcast_ref(), filter.upcast_ref(), status.upcast_ref(), scroll.upcast_ref()] {
            widget.append(w);
        }

        let (watch_tx, watch_rx) = async_channel::unbounded::<()>();
        let sb = Rc::new(Sidebar {
            widget, path_label, status, filter, list, model, selection,
            root: RefCell::new(PathBuf::from("/")),
            all: RefCell::default(), shown, more, current,
            show_hidden: Cell::new(show_hidden),
            generation: Cell::new(0),
            watcher: RefCell::new(None), watch_tx,
            pending_select: RefCell::new(None), cb,
        });

        let weak = Rc::downgrade(&sb);
        glib::spawn_future_local(async move {
            while watch_rx.recv().await.is_ok() {
                match weak.upgrade() {
                    Some(s) => s.reload(),
                    None => break,
                }
            }
        });
        sb.wire(&up, &home_btn, &open);
        sb
    }

    fn wire(self: &Rc<Self>, up: &Button, home_btn: &Button, open: &Button) {
        let w = Rc::downgrade(self);
        up.connect_clicked({ let w = w.clone(); move |_| if let Some(s) = w.upgrade() { s.up() } });
        home_btn.connect_clicked({ let w = w.clone(); move |_| if let Some(s) = w.upgrade() { s.go_home() } });
        open.connect_clicked({ let w = w.clone(); move |_| if let Some(s) = w.upgrade() { s.choose_folder() } });
        self.list.connect_activate({ let w = w.clone(); move |_, pos| if let Some(s) = w.upgrade() { s.activate(pos as usize) } });

        // Keys in the list: "/" filter, Backspace and Alt+Up go up, Escape leaves.
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed({
            let w = w.clone();
            move |_, key, _, mods| {
                let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
                let alt = mods.contains(gdk::ModifierType::ALT_MASK);
                match key {
                    gdk::Key::slash if !mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) => s.focus_filter(),
                    gdk::Key::BackSpace => s.up(),
                    gdk::Key::Up if alt => s.up(),
                    gdk::Key::Escape => (s.cb.leave)(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        self.list.add_controller(keys);

        // The filter box: typing filters, Enter opens the first match, Down or Escape leave.
        self.filter.connect_changed({ let w = w.clone(); move |_| if let Some(s) = w.upgrade() { s.refresh_view(false) } });
        self.filter.connect_activate({
            let w = w.clone();
            move |_| {
                if let Some(s) = w.upgrade() {
                    let pos = if s.selection.selected() == gtk4::INVALID_LIST_POSITION { 0 } else { s.selection.selected() as usize };
                    s.activate(pos);
                }
            }
        });
        let fkeys = gtk4::EventControllerKey::new();
        fkeys.connect_key_pressed({
            move |_, key, _, _| {
                let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
                match key {
                    gdk::Key::Escape => s.close_filter(),
                    gdk::Key::Down => s.focus_list(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        self.filter.add_controller(fkeys);
    }

    pub fn root(&self) -> PathBuf {
        self.root.borrow().clone()
    }

    /// Show another folder: lists it on a worker and watches it.
    pub fn set_root(self: &Rc<Self>, dir: PathBuf) {
        let from = self.root.replace(dir.clone());
        if from != dir && from.parent() == Some(dir.as_path()) {
            *self.pending_select.borrow_mut() = Some(from); // going up: keep the folder we came from selected
        }
        self.path_label.set_text(&browse::display_path(&dir, home().as_deref()));
        self.path_label.set_tooltip_text(Some(&dir.display().to_string()));
        self.filter.set_text("");
        self.all.borrow_mut().clear();
        self.more.set(0);
        self.refresh_view(false);
        self.status.set_text("loading…");
        self.status.set_visible(true);
        let tx = self.watch_tx.clone();
        *self.watcher.borrow_mut() = DirWatcher::new(&dir, Duration::from_millis(250), move || {
            let _ = tx.send_blocking(());
        })
        .map_err(|e| eprintln!("ghostmd: cannot watch {}: {e}", dir.display()))
        .ok();
        (self.cb.root_changed)(&dir);
        self.reload();
    }

    pub fn set_show_hidden(self: &Rc<Self>, on: bool) {
        if self.show_hidden.replace(on) != on {
            self.reload();
        }
    }

    /// List the current folder again on a worker thread; stale answers are dropped.
    fn reload(self: &Rc<Self>) {
        let seq = self.generation.get() + 1;
        self.generation.set(seq);
        let (dir, hidden) = (self.root(), self.show_hidden.get());
        let (tx, rx) = async_channel::bounded::<std::io::Result<Listing>>(1);
        let spawned = std::thread::Builder::new().name("ghostmd-list".into()).spawn(move || {
            let _ = tx.send_blocking(browse::list_dir(&dir, hidden, browse::CAP));
        });
        if spawned.is_err() {
            self.show_error("cannot start the listing thread");
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = rx.recv().await else { return };
            let Some(s) = weak.upgrade() else { return };
            if s.generation.get() != seq {
                return;
            }
            match result {
                Ok(l) => {
                    s.status.set_visible(false);
                    s.more.set(l.more);
                    *s.all.borrow_mut() = l.entries;
                    s.refresh_view(true);
                }
                Err(e) => s.show_error(&format!("cannot read this folder: {e}")),
            }
        });
    }

    fn show_error(&self, msg: &str) {
        self.all.borrow_mut().clear();
        self.more.set(0);
        self.refresh_view(false);
        self.status.set_text(msg);
        self.status.set_visible(true);
    }

    fn selected_path(&self) -> Option<PathBuf> {
        let i = self.selection.selected();
        self.shown.borrow().get(i as usize).map(|e| e.path.clone())
    }

    /// Rebuild the visible rows from the loaded entries and the filter text. The
    /// selection stays on the same entry, else moves to the pending, current or first.
    fn refresh_view(&self, keep_scroll_target: bool) {
        let keep = self.selected_path();
        let shown: Vec<Entry> = browse::filter(&self.all.borrow(), &self.filter.text()).into_iter().cloned().collect();
        let mut rows: Vec<String> = shown.iter().map(|e| e.name.clone()).collect();
        if self.more.get() > 0 {
            rows.push(String::new()); // the "… N more" row, drawn by the factory
        }
        *self.shown.borrow_mut() = shown;
        let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
        self.model.splice(0, self.model.n_items(), &refs);
        let pending = self.pending_select.borrow_mut().take();
        let current = self.current.borrow().clone();
        let filtering = !self.filter.text().is_empty();
        let target = pending
            .or(if keep_scroll_target || filtering { keep } else { None })
            .or(if filtering { None } else { current });
        let shown = self.shown.borrow();
        let idx = target.and_then(|t| shown.iter().position(|e| e.path == t)).or(if shown.is_empty() { None } else { Some(0) });
        match idx {
            Some(i) => {
                self.selection.set_selected(i as u32);
                self.list.scroll_to(i as u32, ListScrollFlags::NONE, None);
            }
            None => self.selection.set_selected(gtk4::INVALID_LIST_POSITION),
        }
    }

    /// Highlight the open document (and select it when it is in the shown folder).
    pub fn set_current(&self, path: Option<PathBuf>) {
        // The document may have been opened by a relative path; entries are absolute.
        let path = path.map(|p| std::path::absolute(&p).unwrap_or(p));
        *self.pending_select.borrow_mut() = path.clone().filter(|p| p.parent() == Some(self.root().as_path()));
        *self.current.borrow_mut() = path;
        self.refresh_view(false);
    }

    fn activate(self: &Rc<Self>, pos: usize) {
        let Some(e) = self.shown.borrow().get(pos).cloned() else { return };
        if e.is_dir {
            self.set_root(e.path);
        } else {
            (self.cb.open)(e.path);
        }
    }

    pub fn up(self: &Rc<Self>) {
        if let Some(p) = self.root().parent() {
            self.set_root(p.to_path_buf());
        }
    }

    pub fn go_home(self: &Rc<Self>) {
        if let Some(h) = home() {
            self.set_root(h);
        }
    }

    fn choose_folder(self: &Rc<Self>) {
        let parent = self.widget.root().and_downcast::<gtk4::Window>();
        let dialog = gtk4::FileDialog::builder().title("Open folder").initial_folder(&gio::File::for_path(self.root())).build();
        let weak = Rc::downgrade(self);
        dialog.select_folder(parent.as_ref(), gio::Cancellable::NONE, move |r| {
            if let (Some(s), Some(path)) = (weak.upgrade(), r.ok().and_then(|f| f.path())) {
                s.set_root(path);
            }
        });
    }

    pub fn focus_list(&self) {
        let n = self.shown.borrow().len();
        let sel = self.selection.selected();
        if n > 0 {
            let i = if sel == gtk4::INVALID_LIST_POSITION { 0 } else { sel };
            self.list.scroll_to(i, ListScrollFlags::FOCUS | ListScrollFlags::SELECT, None);
        }
        self.list.grab_focus();
    }

    /// Ctrl+P or "/": show the filter box and focus it.
    pub fn focus_filter(&self) {
        self.filter.set_visible(true);
        self.filter.grab_focus();
    }

    fn close_filter(&self) {
        self.filter.set_text("");
        self.filter.set_visible(false);
        self.focus_list();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::time::Instant;

    fn spin_until(mut done: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        let ctx = glib::MainContext::default();
        while t.elapsed() < Duration::from_secs(4) {
            ctx.iteration(false);
            if done() { return true; }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    impl Sidebar {
        fn names(&self) -> Vec<String> {
            self.shown.borrow().iter().map(|e| if e.is_dir { format!("{}/", e.name) } else { e.name.clone() }).collect()
        }
    }

    /// Run from `gtk_suite`: listing on a worker, filter, navigation, watching, highlight.
    pub(crate) fn browse_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-sidebar-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for dir in ["docs", "docs/deep", ".git"] {
            fs::create_dir_all(d.join(dir)).unwrap();
        }
        for f in ["b.md", "a.md", "notes.markdown", "skip.txt", "docs/inner.md"] {
            fs::write(d.join(f), "# x\n").unwrap();
        }
        let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
        let roots: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
        let sb = Sidebar::new(false, Callbacks {
            open: Rc::new({ let o = opened.clone(); move |p| o.borrow_mut().push(p) }),
            root_changed: Rc::new({ let r = roots.clone(); move |p: &Path| r.borrow_mut().push(p.to_path_buf()) }),
            leave: Rc::new(|| {}),
        });
        let win = gtk4::Window::builder().default_width(300).default_height(400).child(&sb.widget).build();
        win.present();

        sb.set_root(d.clone());
        assert!(spin_until(|| !sb.names().is_empty()), "listing did not arrive");
        assert_eq!(sb.names(), ["docs/", "a.md", "b.md", "notes.markdown"]);
        assert_eq!(roots.borrow().last(), Some(&d));
        assert_eq!(sb.model.n_items(), 4);

        // filter by name (Ctrl+P / "/" show the box; the logic is the same)
        sb.focus_filter();
        sb.filter.set_text("NOTE");
        assert_eq!(sb.names(), ["notes.markdown"]);
        sb.filter.set_text("zzz");
        assert!(sb.names().is_empty());
        sb.filter.set_text("");
        assert_eq!(sb.names().len(), 4);

        // opening a file calls back; a folder is entered
        sb.activate(2);
        assert_eq!(opened.borrow().as_slice(), [d.join("b.md")]);
        sb.activate(0);
        assert_eq!(sb.root(), d.join("docs"));
        assert!(spin_until(|| sb.names() == ["deep/", "inner.md"]), "{:?}", sb.names());

        // up goes to the parent and keeps the folder we came from selected
        sb.up();
        assert!(spin_until(|| sb.names().len() == 4 && sb.root() == d));
        assert_eq!(sb.selected_path(), Some(d.join("docs")));

        // the open document is highlighted and selected when it is in the shown folder
        sb.set_current(Some(d.join("notes.markdown")));
        assert_eq!(sb.selected_path(), Some(d.join("notes.markdown")));
        assert_eq!(sb.current.borrow().as_deref(), Some(d.join("notes.markdown").as_path()));

        // added and removed files show up without any action (notify, debounced)
        fs::write(d.join("new.md"), "x").unwrap();
        assert!(spin_until(|| sb.names().contains(&"new.md".to_string())), "added file not shown");
        assert_eq!(sb.selected_path(), Some(d.join("notes.markdown")), "selection survives a refresh");
        fs::remove_file(d.join("a.md")).unwrap();
        assert!(spin_until(|| !sb.names().contains(&"a.md".to_string())), "removed file still shown");

        // hidden entries on request
        fs::write(d.join(".secret.md"), "x").unwrap();
        sb.set_show_hidden(true);
        assert!(spin_until(|| sb.names().contains(&".secret.md".to_string())));
        assert!(!sb.names().contains(&".git/".to_string()), ".git stays skipped");
        sb.set_show_hidden(false);
        assert!(spin_until(|| !sb.names().contains(&".secret.md".to_string())));

        // an unreadable or missing folder shows a message and an empty list, no crash
        sb.set_root(d.join("gone"));
        assert!(spin_until(|| sb.status.is_visible() && sb.status.text().contains("cannot read")));
        assert!(sb.names().is_empty());

        // the cap row
        let big = d.join("big");
        fs::create_dir(&big).unwrap();
        for i in 0..browse::CAP + 5 {
            fs::write(big.join(format!("{i:05}.md")), "").unwrap();
        }
        sb.set_root(big);
        assert!(spin_until(|| sb.names().len() == browse::CAP), "capped listing did not arrive");
        assert_eq!(sb.more.get(), 5);
        assert_eq!(sb.model.n_items() as usize, browse::CAP + 1, "one extra row says \"... N more\"");
        sb.activate(browse::CAP); // the "more" row does nothing
        assert_eq!(opened.borrow().len(), 1);

        win.close();
        fs::remove_dir_all(&d).unwrap();
    }
}
