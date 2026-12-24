//! A Pane is one view of a document: an edit view (GtkSourceView) and a read view
//! (tagged GtkTextView) in a stack, plus a status line. The document itself (buffer,
//! path, disk stamp, watcher) is a `Shared`: panes showing the same file share one, so
//! an edit in one split appears in the other at once and saving cannot conflict
//!. Each pane keeps its own mode and scroll position.

use crate::document::{Document, FileStamp, Mode};
use crate::links::{self, Link};
use crate::config::Config;
use crate::readview::ReadView;
use crate::render::{self, CodeLook, Rendered};
use crate::theme::Theme;
use crate::reconcile::{self, Action};
use crate::watch::FileWatcher;
use crate::save::{self, SaveError};
use gtk4::prelude::*;
use gtk4::{glib, Box as GBox, Button, Label, Orientation, ScrolledWindow, Stack, TextView, WrapMode};
use sourceview5::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

/// Called with the link and whether Ctrl was held (open in a new split).
pub type LinkHandler = Rc<dyn Fn(Link, bool)>;

/// One open document, shown by one or more panes.
pub struct Shared {
    pub buffer: sourceview5::Buffer,
    /// Path, stamp and read-only flag. Its `mode` is unused: the mode is per pane.
    pub doc: RefCell<Document>,
    /// The file was deleted or moved on disk.
    pub missing: Cell<bool>,
    watcher: RefCell<Option<FileWatcher>>,
    watch_tx: async_channel::Sender<()>,
    panes: RefCell<Vec<Weak<Pane>>>,
}

thread_local! {
    /// Every open document, so a file opened twice is shown from one buffer.
    static DOCS: RefCell<Vec<Weak<Shared>>> = const { RefCell::new(Vec::new()) };
    /// The theme last applied, for documents opened after it.
    static THEME: RefCell<Option<Theme>> = const { RefCell::new(None) };
}

impl Shared {
    fn new() -> Rc<Shared> {
        let buffer = sourceview5::Buffer::new(None);
        // Markdown with highlighted fences; plain Markdown if that cannot load.
        if let Some(lang) = crate::highlight::editor_language().or_else(|| sourceview5::LanguageManager::default().language("markdown")) {
            buffer.set_language(Some(&lang));
        }
        let th = THEME.with(|t| t.borrow().clone()).unwrap_or_else(Theme::dark);
        set_scheme(&buffer, &th);
        buffer.set_highlight_matching_brackets(false);
        let (watch_tx, watch_rx) = async_channel::unbounded::<()>();
        let sh = Rc::new(Shared {
            buffer, doc: RefCell::new(Document::empty()), missing: Cell::new(false),
            watcher: RefCell::new(None), watch_tx, panes: RefCell::new(Vec::new()),
        });
        // Watcher events arrive on a background thread; they are only forwarded
        // here, to the GTK main loop, where widgets may be touched.
        let weak = Rc::downgrade(&sh);
        glib::spawn_future_local(async move {
            while watch_rx.recv().await.is_ok() {
                let Some(sh) = weak.upgrade() else { break };
                if let Some(p) = sh.panes().into_iter().next() { p.check_disk(); }
            }
        });
        DOCS.with(|d| {
            let mut d = d.borrow_mut();
            d.retain(|w| w.strong_count() > 0);
            d.push(Rc::downgrade(&sh));
        });
        sh
    }

    /// The open document for `path` (absolute), if any pane shows it.
    fn find(path: &Path) -> Option<Rc<Shared>> {
        DOCS.with(|d| d.borrow().iter().filter_map(Weak::upgrade)
            .find(|s| s.doc.borrow().path.as_deref() == Some(path) && !s.panes().is_empty()))
    }

    /// The panes showing this document.
    pub fn panes(&self) -> Vec<Rc<Pane>> {
        let mut v = self.panes.borrow_mut();
        v.retain(|w| w.strong_count() > 0);
        v.iter().filter_map(Weak::upgrade).collect()
    }

    fn arm_watcher(&self) {
        let path = self.doc.borrow().path.clone();
        let tx = self.watch_tx.clone();
        let w = path.and_then(|p| {
            FileWatcher::new(&p, std::time::Duration::from_millis(150), move || {
                let _ = tx.send_blocking(());
            })
            .map_err(|e| eprintln!("ghostmd: cannot watch file: {e}"))
            .ok()
        });
        *self.watcher.borrow_mut() = w;
    }

    /// Read `path` into the buffer (not an undo step). Leaves everything unchanged on error.
    fn read(&self, path: &Path) -> std::io::Result<()> {
        let (doc, text) = Document::load(path)?;
        self.buffer.begin_irreversible_action();
        self.buffer.set_text(&text);
        self.buffer.end_irreversible_action();
        self.buffer.set_modified(false);
        *self.doc.borrow_mut() = doc;
        self.missing.set(false);
        for p in self.panes() {
            p.edit_view.set_editable(!self.doc.borrow().read_only);
            p.reload_bar.set_visible(false);
        }
        Ok(())
    }

    fn set_bar(&self, show: bool) {
        for p in self.panes() { p.reload_bar.set_visible(show); }
    }

    fn bar_shown(&self) -> bool {
        self.panes().iter().any(|p| p.reload_bar.is_visible())
    }
}

pub struct Pane {
    pub root: GBox,
    shared: RefCell<Rc<Shared>>,
    mode: Cell<Mode>,
    /// Buffer signal handlers of this pane, disconnected when it changes document.
    sigs: RefCell<Vec<glib::SignalHandlerId>>,
    edit_view: sourceview5::View,
    read_view: TextView,
    /// The same widget as `read_view`, for the code-panel overlay.
    read_ov: ReadView,
    look: Cell<CodeLook>,
    stack: Stack,
    path_label: Label,
    mode_label: Label,
    pos_label: Label,
    read_stale: Cell<bool>,
    rendered: RefCell<Rendered>,
    on_link: Rc<RefCell<Option<LinkHandler>>>,
    on_path: RefCell<Option<Rc<dyn Fn()>>>,
    on_focus: RefCell<Option<Rc<dyn Fn()>>>,
    /// Files this pane showed before, for Alt+Left.
    pub history: RefCell<Vec<PathBuf>>,
    pub(crate) msg_label: Label,
    reload_bar: GBox,
    msg_gen: Rc<Cell<u32>>,
    scroll_target: Cell<Option<(Mode, u32)>>,
    last_scroll: Cell<f64>,
}

fn set_scheme(buffer: &sourceview5::Buffer, th: &Theme) {
    let schemes = sourceview5::StyleSchemeManager::default();
    let found = crate::scheme::install(th);
    let ids: [&str; 2] = if th.dark { ["Adwaita-dark", "classic-dark"] } else { ["Adwaita", "classic"] };
    if let Some(s) = found.or_else(|| ids.iter().find_map(|id| schemes.scheme(id))) {
        buffer.set_style_scheme(Some(&s));
    }
}

/// `path` for display, with the home folder shortened to `~`.
fn tilde(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(h) if h.as_os_str().len() > 1 && path.starts_with(&h) => {
            format!("~/{}", path.strip_prefix(&h).unwrap_or(path).display())
        }
        _ => path.display().to_string(),
    }
}

pub enum SaveOutcome {
    Saved,
    /// Needs a path first (new document).
    NeedPath,
    /// The file was deleted or moved; saving recreates it after confirmation.
    Missing,
    /// File changed on disk since load.
    Conflict,
    Failed(String),
}

impl Pane {
    pub fn new() -> Rc<Pane> {
        Pane::with_shared(Shared::new())
    }

    /// A second view of this pane's document (a split): same buffer, same mode, own scroll.
    pub fn split_off(&self) -> Rc<Pane> {
        let p = Pane::with_shared(self.sh());
        p.mode.set(self.mode());
        p.read_stale.set(true);
        p.show_mode(self.mode(), false);
        p
    }

    fn with_shared(shared: Rc<Shared>) -> Rc<Pane> {
        let edit_view = sourceview5::View::with_buffer(&shared.buffer);
        edit_view.set_wrap_mode(WrapMode::WordChar);
        edit_view.set_monospace(true);
        edit_view.set_auto_indent(true);
        edit_view.set_show_line_numbers(false);
        edit_view.set_highlight_current_line(false);
        edit_view.set_editable(!shared.doc.borrow().read_only);

        let read_buf = gtk4::TextBuffer::new(None);
        render::install_tags(&read_buf, &Theme::dark());
        let read_ov = ReadView::new(&read_buf);
        let read_view: TextView = read_ov.clone().upcast();
        read_view.set_editable(false);
        read_view.set_cursor_visible(false);
        read_view.set_wrap_mode(WrapMode::WordChar);
        read_view.set_monospace(true);

        let stack = Stack::new();
        stack.set_vexpand(true);
        stack.set_hexpand(true);
        for (name, w) in [("read", read_view.upcast_ref::<gtk4::Widget>()), ("edit", edit_view.upcast_ref())] {
            let sw = ScrolledWindow::builder().child(w).hscrollbar_policy(gtk4::PolicyType::Automatic).build();
            stack.add_named(&sw, Some(name));
        }
        stack.set_visible_child_name("read");

        let path_label = Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk4::pango::EllipsizeMode::Start).build();
        let msg_label = Label::new(None);
        msg_label.add_css_class("msg");
        msg_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let mode_label = Label::new(None);
        mode_label.add_css_class("mode");
        let pos_label = Label::new(None);
        let bar = GBox::new(Orientation::Horizontal, 16);
        bar.add_css_class("statusline");
        bar.append(&path_label);
        bar.append(&msg_label);
        bar.append(&mode_label);
        bar.append(&pos_label);

        // Non-modal bar shown when the file changes on disk while the buffer has edits.
        let reload_bar = GBox::new(Orientation::Horizontal, 12);
        reload_bar.add_css_class("reloadbar");
        let bar_text = Label::builder().label("File changed on disk:").xalign(0.0).hexpand(true).build();
        let reload_btn = Button::with_label("Reload");
        let keep_btn = Button::with_label("Keep mine");
        reload_bar.append(&bar_text);
        reload_bar.append(&reload_btn);
        reload_bar.append(&keep_btn);
        reload_bar.set_visible(shared.bar_shown());

        let root = GBox::new(Orientation::Vertical, 0);
        root.add_css_class("pane");
        root.append(&reload_bar);
        root.append(&stack);
        root.append(&bar);

        let pane = Rc::new(Pane {
            root, shared: RefCell::new(shared.clone()), mode: Cell::new(Mode::Read), sigs: RefCell::new(Vec::new()),
            edit_view, read_view, read_ov, look: Cell::new(CodeLook::default()), stack,
            path_label, mode_label, pos_label, read_stale: Cell::new(true),
            rendered: RefCell::new(Rendered::default()), on_link: Rc::new(RefCell::new(None)), on_path: RefCell::new(None),
            on_focus: RefCell::new(None), history: RefCell::new(Vec::new()),
            msg_label, reload_bar, msg_gen: Rc::new(Cell::new(0)),
            scroll_target: Cell::new(None), last_scroll: Cell::new(0.0),
        });
        shared.panes.borrow_mut().push(Rc::downgrade(&pane));
        let p = Rc::downgrade(&pane);
        reload_btn.connect_clicked(move |_| {
            let Some(p) = p.upgrade() else { return };
            if let Err(e) = p.reload() { p.message(&format!("reload failed: {e}")); }
        });
        let p = Rc::downgrade(&pane);
        keep_btn.connect_clicked(move |_| if let Some(p) = p.upgrade() { p.keep_mine() });
        pane.wire_links();
        // Any wheel or key input from the user ends the settling of a programmatic scroll.
        for v in [pane.read_view.clone().upcast::<gtk4::Widget>(), pane.edit_view.clone().upcast()] {
            let sc = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            let p = Rc::downgrade(&pane);
            sc.connect_scroll(move |_, _, _| {
                if let Some(p) = p.upgrade() { p.scroll_target.set(None); }
                glib::Propagation::Proceed
            });
            v.add_controller(sc);
            let keys = gtk4::EventControllerKey::new();
            let p = Rc::downgrade(&pane);
            keys.connect_key_pressed(move |_, _, _, _| {
                if let Some(p) = p.upgrade() { p.scroll_target.set(None); }
                glib::Propagation::Proceed
            });
            v.add_controller(keys);
        }
        // Focus anywhere inside the pane makes it the window's current pane.
        let focus = gtk4::EventControllerFocus::new();
        let p = Rc::downgrade(&pane);
        focus.connect_enter(move |_| {
            let Some(p) = p.upgrade() else { return };
            let h = p.on_focus.borrow().clone();
            if let Some(h) = h { h(); }
        });
        pane.root.add_controller(focus);
        pane.connect_buffer();
        pane.refresh_status();
        pane
    }

    /// Follow the shared buffer: re-render when it changes, keep the status line current.
    fn connect_buffer(self: &Rc<Self>) {
        let buf = self.buf();
        let mut ids = Vec::new();
        let p = Rc::downgrade(self);
        ids.push(buf.connect_changed(move |_| if let Some(p) = p.upgrade() { p.read_stale.set(true); p.refresh_status(); }));
        let p = Rc::downgrade(self);
        ids.push(buf.connect_cursor_position_notify(move |_| if let Some(p) = p.upgrade() { p.refresh_status() }));
        let p = Rc::downgrade(self);
        ids.push(buf.connect_modified_changed(move |_| if let Some(p) = p.upgrade() { p.refresh_status() }));
        *self.sigs.borrow_mut() = ids;
    }

    /// Stop showing the current document (on close, or before showing another).
    pub fn detach(self: &Rc<Self>) {
        let old = self.sh();
        for id in self.sigs.take() { old.buffer.disconnect(id); }
        old.panes.borrow_mut().retain(|w| w.upgrade().is_some_and(|p| !Rc::ptr_eq(&p, self)));
    }

    /// Show `sh` instead of the current document.
    fn attach(self: &Rc<Self>, sh: Rc<Shared>) {
        self.detach();
        self.edit_view.set_buffer(Some(&sh.buffer));
        self.edit_view.set_editable(!sh.doc.borrow().read_only);
        sh.panes.borrow_mut().push(Rc::downgrade(self));
        self.reload_bar.set_visible(sh.bar_shown());
        *self.shared.borrow_mut() = sh;
        self.connect_buffer();
        self.read_stale.set(true);
        self.refresh_status();
    }

    pub fn sh(&self) -> Rc<Shared> {
        self.shared.borrow().clone()
    }

    pub fn buf(&self) -> sourceview5::Buffer {
        self.shared.borrow().buffer.clone()
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.shared.borrow().doc.borrow().path.clone()
    }

    /// Other panes showing the same document (not this one).
    pub fn siblings(self: &Rc<Self>) -> Vec<Rc<Pane>> {
        self.sh().panes().into_iter().filter(|p| !Rc::ptr_eq(p, self)).collect()
    }

    /// True if no other pane shows this document, so closing it would lose unsaved edits.
    pub fn is_last_view(self: &Rc<Self>) -> bool {
        self.siblings().is_empty()
    }

    pub fn set_link_handler(&self, f: impl Fn(Link, bool) + 'static) {
        *self.on_link.borrow_mut() = Some(Rc::new(f));
    }

    /// Called after a different document (or a new path) became current.
    pub fn set_path_handler(&self, f: impl Fn() + 'static) {
        *self.on_path.borrow_mut() = Some(Rc::new(f));
    }

    /// Called when the keyboard focus enters the pane.
    pub fn set_focus_handler(&self, f: impl Fn() + 'static) {
        *self.on_focus.borrow_mut() = Some(Rc::new(f));
    }

    fn path_changed(&self) {
        let h = self.on_path.borrow().clone();
        if let Some(h) = h { h(); }
    }

    /// Give the keyboard focus to the view of the current mode.
    pub fn focus_view(&self) {
        self.view_for(self.mode()).grab_focus();
    }

    pub fn base_dir(&self) -> Option<PathBuf> {
        self.path().and_then(|p| p.parent().map(|d| d.to_path_buf()))
    }

    /// Link target (if any) under a point in read-view widget coordinates.
    fn link_at(&self, x: f64, y: f64) -> Option<String> {
        let (bx, by) = self.read_view.window_to_buffer_coords(gtk4::TextWindowType::Widget, x as i32, y as i32);
        let it = self.read_view.iter_at_location(bx, by)?;
        let off = it.offset();
        self.rendered.borrow().links.iter().find(|l| l.start <= off && off < l.end).map(|l| l.dest.clone())
    }

    fn wire_links(self: &Rc<Self>) {
        let click = gtk4::GestureClick::new();
        click.set_button(1);
        let p = Rc::downgrade(self);
        click.connect_released(move |g, _, x, y| {
            let Some(p) = p.upgrade() else { return };
            if p.read_view.buffer().has_selection() { return; }
            let Some(dest) = p.link_at(x, y) else { return };
            let ctrl = g.current_event_state().contains(gtk4::gdk::ModifierType::CONTROL_MASK);
            let target = links::resolve(p.base_dir().as_deref(), &dest);
            let h = p.on_link.borrow().clone();
            if let Some(h) = h { h(target, ctrl); }
        });
        self.read_view.add_controller(click);
        let motion = gtk4::EventControllerMotion::new();
        let p = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            let Some(p) = p.upgrade() else { return };
            let over = p.link_at(x, y).is_some();
            p.read_view.set_cursor_from_name(Some(if over { "pointer" } else { "text" }));
        });
        self.read_view.add_controller(motion);
    }

    /// Links inside a table label (`<a href>`) go to the same handler as the page's links.
    fn wire_table_links(&self, label: &Label) {
        let (h, base) = (self.on_link.clone(), self.base_dir());
        // activate-link carries no modifier state; remember it from the press.
        let ctrl = Rc::new(Cell::new(false));
        let press = gtk4::GestureClick::new();
        press.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let c = ctrl.clone();
        press.connect_pressed(move |g, _, _, _| c.set(g.current_event_state().contains(gtk4::gdk::ModifierType::CONTROL_MASK)));
        label.add_controller(press);
        label.connect_activate_link(move |_, uri| {
            let h = h.borrow().clone();
            if let Some(h) = h { h(links::resolve(base.as_deref(), uri), ctrl.replace(false)); }
            glib::Propagation::Stop
        });
    }

    /// Apply colours (read-view tags in place, editor scheme) and the code-panel look.
    /// `cfg` is the effective config (zoom included). Colours need no re-render; a new
    /// character width or line-number setting does, because panel margins are pixels.
    pub fn apply_look(&self, th: &Theme, cfg: &Config) {
        THEME.with(|t| *t.borrow_mut() = Some(th.clone()));
        render::install_tags(&self.read_view.buffer(), th);
        set_scheme(&self.buf(), th);
        self.read_ov.set_style(cfg.code_line_numbers, &th.quote, &th.marker, &th.block_background);
        let desc = gtk4::pango::FontDescription::from_string(&format!("{}, monospace {}", cfg.font_family, cfg.font_size));
        let metrics = self.read_view.pango_context().metrics(Some(&desc), None);
        let cw = (metrics.approximate_digit_width() as f64 / gtk4::pango::SCALE as f64).round().max(1.0) as i32;
        let look = CodeLook { cw, numbers: cfg.code_line_numbers };
        if self.look.replace(look) != look {
            self.read_stale.set(true);
            if self.mode() == Mode::Read {
                self.render_if_stale();
            }
        }
    }

    /// Computed text colour of the read view (what the CSS currently gives it).
    #[cfg(test)]
    pub(crate) fn read_color(&self) -> gtk4::gdk::RGBA {
        self.read_view.color()
    }

    /// Font size (points) the read view currently uses.
    #[cfg(test)]
    pub(crate) fn read_font_pt(&self) -> f64 {
        self.read_view.pango_context().font_description().map_or(0.0, |f| {
            let v = f.size() as f64 / 1024.0;
            if f.is_size_absolute() { v * 0.75 } else { v } // CSS points become absolute px at 96 dpi
        })
    }

    pub fn is_dirty(&self) -> bool {
        self.buf().is_modified()
    }

    /// Open a file from scratch (cursor and scroll at the top, read mode). If another
    /// pane already shows it, this pane shows the same document. If other panes share
    /// this pane's current document, they keep it and this pane gets a new one.
    pub fn load(self: &Rc<Self>, path: &Path) -> std::io::Result<()> {
        let abs = crate::document::normal_path(path);
        let cur = self.sh();
        match Shared::find(&abs) {
            Some(other) if !Rc::ptr_eq(&other, &cur) => self.attach(other),
            // Already shared with another split: reading it again would make a second copy.
            Some(_) if !self.is_last_view() => {}
            _ if !self.is_last_view() => {
                let fresh = Shared::new();
                fresh.read(&abs)?;
                self.attach(fresh);
                self.after_read();
            }
            _ => {
                cur.read(&abs)?;
                self.after_read();
            }
        }
        self.history_limit();
        self.read_stale.set(true);
        self.set_mode(Mode::Read);
        self.scroll_to_source_line(0);
        self.path_changed();
        Ok(())
    }

    fn after_read(&self) {
        let sh = self.sh();
        sh.buffer.place_cursor(&sh.buffer.start_iter());
        sh.arm_watcher();
    }

    fn history_limit(&self) {
        let mut h = self.history.borrow_mut();
        let n = h.len();
        if n > 200 { h.drain(..n - 200); }
    }

    /// Re-read the current file keeping each pane's mode and scroll (by source line) and the cursor.
    pub fn reload(self: &Rc<Self>) -> std::io::Result<()> {
        let sh = self.sh();
        let Some(path) = self.path() else { return Ok(()) };
        let tops: Vec<(Rc<Pane>, u32)> = sh.panes().into_iter().map(|p| { let l = p.top_source_line(); (p, l) }).collect();
        let cur = sh.buffer.iter_at_offset(sh.buffer.cursor_position());
        let (cl, cc) = (cur.line(), cur.line_offset());
        sh.read(&path)?;
        let it = sh.buffer.iter_at_line_offset(cl, cc).unwrap_or_else(|| sh.buffer.end_iter());
        sh.buffer.place_cursor(&it);
        for (p, line) in tops {
            p.read_stale.set(true);
            p.show_mode(p.mode(), false);
            p.scroll_to_source_line(line);
        }
        Ok(())
    }

    /// "Keep mine": accept the disk version as the new baseline so the next
    /// save overwrites it, and a further change asks again.
    pub fn keep_mine(&self) {
        let sh = self.sh();
        let path = self.path();
        if let Some(p) = path {
            sh.doc.borrow_mut().stamp = FileStamp::of(&p).ok();
        }
        sh.missing.set(false);
        sh.set_bar(false);
        self.message("keeping your version; saving will overwrite the file on disk");
    }

    /// React to a possible change of the file on disk (watcher event or focus).
    pub fn check_disk(self: &Rc<Self>) {
        let sh = self.sh();
        let (path, stamp) = {
            let d = sh.doc.borrow();
            (d.path.clone(), d.stamp)
        };
        let Some(path) = path else { return };
        let disk = reconcile::probe(&path, stamp, sh.missing.get());
        match reconcile::decide(self.is_dirty(), disk, sh.missing.get(), sh.bar_shown()) {
            Action::Nothing => {}
            Action::AutoReload => match self.reload() {
                Ok(()) => for p in sh.panes() { p.message("reloaded: file changed on disk") },
                Err(e) => self.message(&format!("reload failed: {e}")),
            },
            Action::AskReload => sh.set_bar(true),
            Action::MarkMissing => {
                sh.missing.set(true);
                for p in sh.panes() {
                    p.message("file deleted or moved on disk; Ctrl+S recreates it");
                    p.refresh_status();
                }
            }
        }
    }

    /// Transient text in the status line, cleared after a few seconds.
    pub fn message(&self, text: &str) {
        self.message_for(text, 8);
    }

    pub fn message_for(&self, text: &str, secs: u64) {
        self.msg_label.set_text(text);
        let g = self.msg_gen.get().wrapping_add(1);
        self.msg_gen.set(g);
        let l = self.msg_label.clone();
        let gen_cell = self.msg_gen.clone();
        glib::timeout_add_local_once(std::time::Duration::from_secs(secs), move || {
            if gen_cell.get() == g { l.set_text(""); }
        });
    }

    /// Source line at the top of the visible area, in the current mode.
    pub fn top_source_line(&self) -> u32 {
        let view = self.view_for(self.mode());
        let y = view.visible_rect().y();
        let (iter, _) = view.line_at_y(y);
        let line = iter.line().max(0) as u32;
        match self.mode() {
            Mode::Edit => line,
            Mode::Read => self.rendered.borrow().map.to_src(line),
        }
    }

    /// Scroll the current mode's view so `line` (a source line) is at the top.
    pub fn scroll_to_source_line(self: &Rc<Self>, line: u32) {
        let mode = self.mode();
        self.scroll_target.set(Some((mode, line)));
        self.apply_scroll(mode, line);
        if line == 0 {
            return; // the top is exact; nothing to settle
        }
        // Line heights are validated lazily, so positions far down are estimates
        // at first. Re-apply until the position stops moving (or the user scrolls).
        let weak = Rc::downgrade(self);
        let (mut ticks, mut stable, mut last_upper) = (0u32, 0u32, 0f64);
        glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
            let Some(p) = weak.upgrade() else { return glib::ControlFlow::Break };
            if p.scroll_target.get() != Some((mode, line)) || p.mode() != mode {
                return glib::ControlFlow::Break;
            }
            ticks += 1;
            let before = p.last_scroll.get();
            p.apply_scroll(mode, line);
            let upper = gtk4::prelude::ScrollableExt::vadjustment(p.view_for(mode)).map_or(0.0, |a| a.upper());
            // settled = position and total height both stopped changing (layout validated)
            if (p.last_scroll.get() - before).abs() < 1.0 && (upper - last_upper).abs() < 1.0 { stable += 1 } else { stable = 0 }
            last_upper = upper;
            if stable >= 15 || ticks > 150 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    }

    fn view_for(&self, mode: Mode) -> &TextView {
        match mode {
            Mode::Edit => self.edit_view.upcast_ref(),
            Mode::Read => &self.read_view,
        }
    }

    fn apply_scroll(&self, mode: Mode, line: u32) {
        let view = self.view_for(mode);
        let buf = view.buffer();
        let l = match mode {
            Mode::Edit => line,
            Mode::Read => self.rendered.borrow().map.to_buf(line),
        };
        let iter = buf.iter_at_line(l as i32).unwrap_or_else(|| buf.end_iter());
        // A mark per pane: in edit mode the buffer is shared with other panes.
        let name = format!("ghostmd-scroll-{:p}", self as *const Pane);
        let mark = match buf.mark(&name) {
            Some(m) => { buf.move_mark(&m, &iter); m }
            None => buf.create_mark(Some(&name), &iter, true),
        };
        view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
        if let Some(adj) = gtk4::prelude::ScrollableExt::vadjustment(view) {
            if view.height() > 0 {
                let y = view.iter_location(&iter).y() as f64;
                adj.set_value(y.min((adj.upper() - adj.page_size()).max(0.0)));
                self.last_scroll.set(adj.value());
            }
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode.get()
    }

    pub fn toggle_mode(self: &Rc<Self>) {
        let next = if self.mode() == Mode::Read { Mode::Edit } else { Mode::Read };
        let line = self.top_source_line();
        self.set_mode(next);
        self.scroll_to_source_line(line);
    }

    /// Rebuild the read buffer if the source or the code look changed since the last render.
    fn render_if_stale(&self) {
        if self.read_stale.replace(false) {
            let buf = self.buf();
            let text = buf.text(&buf.start_iter(), &buf.end_iter(), false);
            let base = self.base_dir();
            let rb = self.read_view.buffer();
            let t = std::time::Instant::now();
            *self.rendered.borrow_mut() = render::render(&rb, &self.read_view, &text, base.as_deref(), self.look.get());
            self.read_ov.set_panels(self.rendered.borrow().panels.clone());
            self.read_ov.set_tables(std::mem::take(&mut self.rendered.borrow_mut().tables));
            for label in std::mem::take(&mut self.rendered.borrow_mut().table_labels) {
                self.wire_table_links(&label);
            }
            if std::env::var_os("GHOSTMD_TIMING").is_some() {
                eprintln!("render_ms={:.1} lines={} hl_ms={}", t.elapsed().as_secs_f64() * 1000.0, rb.line_count(), crate::highlight::take_spent_ms());
            }
        }
    }

    fn set_mode(&self, mode: Mode) {
        self.show_mode(mode, true);
    }

    /// Switch the visible view; `focus` moves the keyboard focus into it.
    fn show_mode(&self, mode: Mode, focus: bool) {
        self.mode.set(mode);
        match mode {
            Mode::Read => {
                self.render_if_stale();
                self.stack.set_visible_child_name("read");
            }
            Mode::Edit => self.stack.set_visible_child_name("edit"),
        }
        if focus { self.focus_view(); }
        self.refresh_status();
    }

    pub fn save(&self, force: bool) -> SaveOutcome {
        let sh = self.sh();
        let (path, stamp, ro) = {
            let d = sh.doc.borrow();
            (d.path.clone(), d.stamp, d.read_only)
        };
        if ro {
            let why = sh.doc.borrow().why;
            let why = if why == "not UTF-8" { "is not valid UTF-8" } else { why };
            return SaveOutcome::Failed(format!("file {why}; opened read-only to avoid corrupting it"));
        }
        let Some(path) = path else { return SaveOutcome::NeedPath };
        let was_missing = sh.missing.get();
        if was_missing && !force {
            return SaveOutcome::Missing;
        }
        // "Recreate": the folder may have gone with the file.
        if let Some(dir) = path.parent().filter(|d| was_missing && !d.exists()) {
            if let Err(e) = std::fs::create_dir_all(dir) {
                return SaveOutcome::Failed(e.to_string());
            }
        }
        let text = sh.buffer.text(&sh.buffer.start_iter(), &sh.buffer.end_iter(), false);
        match save::write_atomic(&path, text.as_bytes(), if force { None } else { stamp }) {
            Ok(st) => {
                sh.doc.borrow_mut().stamp = Some(st);
                sh.buffer.set_modified(false);
                sh.missing.set(false);
                sh.set_bar(false);
                if was_missing {
                    sh.arm_watcher(); // the directory may have been recreated
                }
                SaveOutcome::Saved
            }
            Err(SaveError::ExternalChange) => SaveOutcome::Conflict,
            Err(SaveError::Io(e)) => SaveOutcome::Failed(e.to_string()),
        }
    }

    pub fn save_as(&self, path: &Path) -> SaveOutcome {
        let sh = self.sh();
        let (old_path, old_stamp) = {
            let abs = crate::document::normal_path(path);
            let mut d = sh.doc.borrow_mut();
            (d.path.replace(abs), d.stamp.take())
        };
        let out = self.save(true);
        if !matches!(out, SaveOutcome::Saved) {
            // Nothing was written: the next Ctrl+S must ask again, not reuse this path.
            let mut d = sh.doc.borrow_mut();
            d.path = old_path;
            d.stamp = old_stamp;
        }
        sh.arm_watcher();
        for p in sh.panes() {
            p.read_stale.set(true);
            p.refresh_status();
            p.path_changed();
        }
        out
    }

    pub fn refresh_status(&self) {
        let sh = self.sh();
        let d = sh.doc.borrow();
        let name = d.path.as_ref().map(|p| tilde(p)).unwrap_or_else(|| "[no file]".into());
        let mut s = name;
        if sh.buffer.is_modified() { s.push_str(" ●"); }
        if d.read_only { s.push_str(&format!(" (read-only: {})", d.why)); }
        if sh.missing.get() { s.push_str(" [missing on disk]"); }
        self.path_label.set_text(&s);
        self.mode_label.set_text(self.mode().label());
        let it = sh.buffer.iter_at_offset(sh.buffer.cursor_position());
        self.pos_label.set_text(&format!("{}:{}", it.line() + 1, it.line_offset() + 1));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// Run from `gtk_suite` (one thread owns GTK).
    pub(crate) fn edit_save_conflict_flow() {
        let p = std::env::temp_dir().join(format!("ghostmd-pane-{}.md", std::process::id()));
        fs::write(&p, "# t\r\nline two\n").unwrap();
        let pane = Pane::new();
        pane.load(&p).unwrap();
        assert!(!pane.is_dirty());
        pane.buf().insert(&mut pane.buf().end_iter(), "added \u{e9}\n");
        assert!(pane.is_dirty());
        assert!(matches!(pane.save(false), SaveOutcome::Saved));
        assert!(!pane.is_dirty());
        assert_eq!(fs::read(&p).unwrap(), "# t\r\nline two\nadded \u{e9}\n".as_bytes());
        // external change, then a save must be refused and leave the disk alone
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "external").unwrap();
        pane.buf().insert(&mut pane.buf().end_iter(), "more");
        assert!(matches!(pane.save(false), SaveOutcome::Conflict));
        assert_eq!(fs::read(&p).unwrap(), b"external");
        assert!(pane.is_dirty());
        assert!(matches!(pane.save(true), SaveOutcome::Saved));
        // undo works after load (load is not an undo step)
        pane.buf().undo();
        fs::remove_file(&p).unwrap();
    }

    fn buf_text(pane: &Pane) -> String {
        pane.buf().text(&pane.buf().start_iter(), &pane.buf().end_iter(), false).to_string()
    }

    /// External-change handling: clean reload, dirty bar, keep mine, deleted file.
    pub(crate) fn external_change_flow() {
        let p = std::env::temp_dir().join(format!("ghostmd-ext-{}.md", std::process::id()));
        fs::write(&p, "one\n").unwrap();
        let pane = Pane::new();
        pane.load(&p).unwrap();

        // clean buffer: silent reload
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "two changed\n").unwrap();
        pane.check_disk();
        assert_eq!(buf_text(&pane), "two changed\n");
        assert!(!pane.is_dirty() && !pane.reload_bar.is_visible());

        // dirty buffer: bar, text untouched
        pane.buf().insert(&mut pane.buf().end_iter(), "mine\n");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "three from disk\n").unwrap();
        pane.check_disk();
        assert!(pane.reload_bar.is_visible());
        assert_eq!(buf_text(&pane), "two changed\nmine\n");
        // keep mine: bar hidden, save now overwrites without a conflict
        pane.keep_mine();
        assert!(!pane.reload_bar.is_visible());
        assert!(matches!(pane.save(false), SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&p).unwrap(), "two changed\nmine\n");

        // dirty + change + Reload takes the disk version
        pane.buf().insert(&mut pane.buf().end_iter(), "x");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "disk wins\n").unwrap();
        pane.check_disk();
        assert!(pane.reload_bar.is_visible());
        pane.reload().unwrap();
        assert_eq!(buf_text(&pane), "disk wins\n");
        assert!(!pane.is_dirty() && !pane.reload_bar.is_visible());

        // deleted: marked missing, save asks, forced save recreates
        fs::remove_file(&p).unwrap();
        pane.check_disk();
        assert!(pane.sh().missing.get());
        assert_eq!(buf_text(&pane), "disk wins\n", "buffer kept");
        assert!(matches!(pane.save(false), SaveOutcome::Missing));
        assert!(!p.exists());
        assert!(matches!(pane.save(true), SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&p).unwrap(), "disk wins\n");
        assert!(!pane.sh().missing.get());
        fs::remove_file(&p).unwrap();
    }

    /// Ways the buffer or the file used to be lost.
    pub(crate) fn data_loss_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-loss-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();

        // a failed "save as" keeps the document as it was: no path, so it asks again
        let pane = Pane::new();
        pane.buf().insert(&mut pane.buf().end_iter(), "new text");
        assert!(matches!(pane.save_as(&d.join("nodir/x.md")), SaveOutcome::Failed(_)));
        assert_eq!(pane.path(), None);
        assert!(matches!(pane.save(false), SaveOutcome::NeedPath));

        // "Recreate" brings back a removed folder
        let p = d.join("sub/a.md");
        fs::write(&p, "kept\n").unwrap();
        let pane = Pane::new();
        pane.load(&p).unwrap();
        fs::remove_dir_all(d.join("sub")).unwrap();
        pane.check_disk();
        assert!(matches!(pane.save(true), SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&p).unwrap(), "kept\n");

        // opening the same file again in a split keeps the one shared document
        let split = pane.split_off();
        pane.buf().insert(&mut pane.buf().end_iter(), "edit");
        split.load(&p).unwrap();
        assert!(Rc::ptr_eq(&pane.sh(), &split.sh()));
        assert_eq!(buf_text(&split), "kept\nedit");
        fs::remove_dir_all(&d).unwrap();
    }

    fn spin(ms: u64) {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let ctx = glib::MainContext::default();
        while std::time::Instant::now() < end {
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Spin the main loop until `pane.top_source_line()` is within `tol` of `want`.
    fn settle(pane: &Rc<Pane>, want: u32, tol: u32, what: &str) -> u32 {
        let t = std::time::Instant::now();
        let mut top = pane.top_source_line();
        while top.abs_diff(want) > tol && t.elapsed() < std::time::Duration::from_secs(8) {
            spin(100);
            top = pane.top_source_line();
        }
        eprintln!("scroll: {what}: wanted {want}, got {top} after {:?}", t.elapsed());
        top
    }

    /// Real watcher -> main loop -> reload, within 1 s, while the loop runs.
    pub(crate) fn watcher_roundtrip() {
        let p = std::env::temp_dir().join(format!("ghostmd-rt-{}.md", std::process::id()));
        fs::write(&p, "before\n").unwrap();
        let pane = Pane::new();
        pane.load(&p).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let t = std::time::Instant::now();
        fs::write(&p, "after\n").unwrap();
        while buf_text(&pane) != "after\n" && t.elapsed() < std::time::Duration::from_secs(3) {
            spin(20);
        }
        let took = t.elapsed();
        eprintln!("watcher_roundtrip: reload after {took:?}");
        assert_eq!(buf_text(&pane), "after\n");
        assert!(took < std::time::Duration::from_secs(1), "reload took {took:?}");
        fs::remove_file(&p).unwrap();
    }

    /// Scroll position survives mode toggles and reloads (approximate, by source line).
    pub(crate) fn scroll_mapping() {
        let p = std::env::temp_dir().join(format!("ghostmd-scroll-{}.md", std::process::id()));
        let mut text = String::new();
        for i in 0..700 {
            text.push_str(&format!("## Section {i}\n\nParagraph {i} with **bold**.\n\n- item a\n- item b\n\n"));
        }
        fs::write(&p, &text).unwrap();
        let pane = Pane::new();
        pane.load(&p).unwrap();
        let win = gtk4::Window::builder().default_width(800).default_height(600).child(&pane.root).build();
        win.present();
        spin(600);
        pane.scroll_to_source_line(3000);
        let top = settle(&pane, 3000, 12, "read, scroll to 3000");
        assert!(top.abs_diff(3000) <= 12, "read top {top}");
        pane.toggle_mode();
        let top = settle(&pane, 3000, 14, "edit after toggle");
        assert!(top.abs_diff(3000) <= 14, "edit top {top}");
        pane.scroll_to_source_line(1500);
        settle(&pane, 1500, 2, "edit, scroll to 1500");
        pane.toggle_mode();
        let top = settle(&pane, 1500, 14, "back in read");
        assert!(top.abs_diff(1500) <= 14, "back in read {top}");
        // reload keeps position
        fs::write(&p, format!("{text}\nextra\n")).unwrap();
        pane.reload().unwrap();
        let top = settle(&pane, 1500, 14, "after reload");
        assert!(top.abs_diff(1500) <= 14, "after reload {top}");
        win.close();
        fs::remove_file(&p).unwrap();
    }
}
