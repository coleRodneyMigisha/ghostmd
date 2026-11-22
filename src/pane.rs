//! A Pane owns one document view: an edit view (GtkSourceView) and a read view
//! (tagged GtkTextView) in a stack, plus a status line. Single pane for now;
//! splits (M4) will put several of these in a GtkPaned tree.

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
use std::rc::Rc;

pub struct Pane {
    pub root: GBox,
    pub doc: RefCell<Document>,
    pub buffer: sourceview5::Buffer,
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
    on_link: Rc<RefCell<Option<Rc<dyn Fn(Link)>>>>,
    on_path: RefCell<Option<Rc<dyn Fn()>>>,
    pub(crate) msg_label: Label,
    reload_bar: GBox,
    missing: Cell<bool>,
    msg_gen: Rc<Cell<u32>>,
    scroll_target: Cell<Option<(Mode, u32)>>,
    last_scroll: Cell<f64>,
    watcher: RefCell<Option<FileWatcher>>,
    watch_tx: async_channel::Sender<()>,
}

fn set_scheme(buffer: &sourceview5::Buffer, th: &Theme) {
    let schemes = sourceview5::StyleSchemeManager::default();
    let found = crate::scheme::install(th);
    let ids: [&str; 2] = if th.dark { ["Adwaita-dark", "classic-dark"] } else { ["Adwaita", "classic"] };
    if let Some(s) = found.or_else(|| ids.iter().find_map(|id| schemes.scheme(id))) {
        buffer.set_style_scheme(Some(&s));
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
        let buffer = sourceview5::Buffer::new(None);
        // Markdown with highlighted fences (D-033); plain Markdown if that cannot load.
        if let Some(lang) = crate::highlight::editor_language().or_else(|| sourceview5::LanguageManager::default().language("markdown")) {
            buffer.set_language(Some(&lang));
        }
        set_scheme(&buffer, &Theme::dark());
        buffer.set_highlight_matching_brackets(false);

        let edit_view = sourceview5::View::with_buffer(&buffer);
        edit_view.set_wrap_mode(WrapMode::WordChar);
        edit_view.set_monospace(true);
        edit_view.set_auto_indent(true);
        edit_view.set_show_line_numbers(false);
        edit_view.set_highlight_current_line(false);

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
        for (name, w) in [("read", read_view.upcast_ref::<gtk4::Widget>()), ("edit", edit_view.upcast_ref())] {
            let sw = ScrolledWindow::builder().child(w).hscrollbar_policy(gtk4::PolicyType::Automatic).build();
            stack.add_named(&sw, Some(name));
        }
        stack.set_visible_child_name("read");

        let path_label = Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk4::pango::EllipsizeMode::Start).build();
        let msg_label = Label::new(None);
        msg_label.add_css_class("msg");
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
        reload_bar.set_visible(false);

        let root = GBox::new(Orientation::Vertical, 0);
        root.append(&reload_bar);
        root.append(&stack);
        root.append(&bar);

        let (watch_tx, watch_rx) = async_channel::unbounded::<()>();
        let pane = Rc::new(Pane {
            root, doc: RefCell::new(Document::empty()), buffer, edit_view, read_view, read_ov, look: Cell::new(CodeLook::default()), stack,
            path_label, mode_label, pos_label, read_stale: Cell::new(true),
            rendered: RefCell::new(Rendered::default()), on_link: Rc::new(RefCell::new(None)), on_path: RefCell::new(None),
            msg_label, reload_bar, missing: Cell::new(false), msg_gen: Rc::new(Cell::new(0)),
            scroll_target: Cell::new(None), last_scroll: Cell::new(0.0),
            watcher: RefCell::new(None), watch_tx,
        });
        // Watcher events arrive on a background thread; they are only forwarded
        // here, to the GTK main loop, where widgets may be touched.
        let weak = Rc::downgrade(&pane);
        glib::spawn_future_local(async move {
            while watch_rx.recv().await.is_ok() {
                match weak.upgrade() {
                    Some(p) => p.check_disk(),
                    None => break,
                }
            }
        });
        let p = pane.clone();
        reload_btn.connect_clicked(move |_| {
            if let Err(e) = p.reload() { p.message(&format!("reload failed: {e}")); }
        });
        let p = pane.clone();
        keep_btn.connect_clicked(move |_| p.keep_mine());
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
        let p = pane.clone();
        pane.buffer.connect_changed(move |_| { p.read_stale.set(true); p.refresh_status(); });
        let p = pane.clone();
        pane.buffer.connect_cursor_position_notify(move |_| p.refresh_status());
        let p = pane.clone();
        pane.buffer.connect_modified_changed(move |_| p.refresh_status());
        pane.refresh_status();
        pane
    }

    pub fn set_link_handler(&self, f: impl Fn(Link) + 'static) {
        *self.on_link.borrow_mut() = Some(Rc::new(f));
    }

    /// Called after a different document (or a new path) became current.
    pub fn set_path_handler(&self, f: impl Fn() + 'static) {
        *self.on_path.borrow_mut() = Some(Rc::new(f));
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
        self.doc.borrow().path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()))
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
        click.connect_released(move |_, _, x, y| {
            let Some(p) = p.upgrade() else { return };
            if p.read_view.buffer().has_selection() { return; }
            let Some(dest) = p.link_at(x, y) else { return };
            let target = links::resolve(p.base_dir().as_deref(), &dest);
            let h = p.on_link.borrow().clone();
            if let Some(h) = h { h(target); }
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
        label.connect_activate_link(move |_, uri| {
            let h = h.borrow().clone();
            if let Some(h) = h { h(links::resolve(base.as_deref(), uri)); }
            glib::Propagation::Stop
        });
    }

    /// Apply colours (read-view tags in place, editor scheme) and the code-panel look.
    /// `cfg` is the effective config (zoom included). Colours need no re-render; a new
    /// character width or line-number setting does, because panel margins are pixels.
    pub fn apply_look(&self, th: &Theme, cfg: &Config) {
        render::install_tags(&self.read_view.buffer(), th);
        set_scheme(&self.buffer, th);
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
        self.buffer.is_modified()
    }

    /// Open a file from scratch (cursor and scroll at the top, read mode).
    pub fn load(&self, path: &Path) -> std::io::Result<()> {
        self.load_inner(path)?;
        self.buffer.place_cursor(&self.buffer.start_iter());
        self.set_mode(Mode::Read);
        self.arm_watcher();
        self.path_changed();
        Ok(())
    }

    fn load_inner(&self, path: &Path) -> std::io::Result<()> {
        let (doc, text) = Document::load(path)?;
        self.buffer.begin_irreversible_action();
        self.buffer.set_text(&text);
        self.buffer.end_irreversible_action();
        self.buffer.set_modified(false);
        self.edit_view.set_editable(!doc.read_only);
        let mode = self.doc.borrow().mode;
        *self.doc.borrow_mut() = Document { mode, ..doc };
        self.missing.set(false);
        self.reload_bar.set_visible(false);
        Ok(())
    }

    /// Re-read the current file keeping mode, cursor and scroll (by source line).
    pub fn reload(self: &Rc<Self>) -> std::io::Result<()> {
        let Some(path) = self.doc.borrow().path.clone() else { return Ok(()) };
        let line = self.top_source_line();
        let cur = self.buffer.iter_at_offset(self.buffer.cursor_position());
        let (cl, cc) = (cur.line(), cur.line_offset());
        self.load_inner(&path)?;
        let it = self.buffer.iter_at_line_offset(cl, cc).unwrap_or_else(|| self.buffer.end_iter());
        self.buffer.place_cursor(&it);
        let mode = self.mode();
        self.read_stale.set(true);
        self.set_mode(mode);
        self.scroll_to_source_line(line);
        Ok(())
    }

    /// "Keep mine": accept the disk version as the new baseline so the next
    /// save overwrites it, and a further change asks again.
    pub fn keep_mine(&self) {
        let path = self.doc.borrow().path.clone();
        if let Some(p) = path {
            self.doc.borrow_mut().stamp = FileStamp::of(&p).ok();
        }
        self.missing.set(false);
        self.reload_bar.set_visible(false);
        self.message("keeping your version; saving will overwrite the file on disk");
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

    /// React to a possible change of the file on disk (watcher event or focus).
    pub fn check_disk(self: &Rc<Self>) {
        let (path, stamp) = {
            let d = self.doc.borrow();
            (d.path.clone(), d.stamp)
        };
        let Some(path) = path else { return };
        let disk = reconcile::probe(&path, stamp, self.missing.get());
        match reconcile::decide(self.is_dirty(), disk, self.missing.get(), self.reload_bar.is_visible()) {
            Action::Nothing => {}
            Action::AutoReload => match self.reload() {
                Ok(()) => self.message("reloaded: file changed on disk"),
                Err(e) => self.message(&format!("reload failed: {e}")),
            },
            Action::AskReload => self.reload_bar.set_visible(true),
            Action::MarkMissing => {
                self.missing.set(true);
                self.message("file deleted or moved on disk; Ctrl+S recreates it");
                self.refresh_status();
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
        let view: &TextView = match self.mode() {
            Mode::Edit => self.edit_view.upcast_ref(),
            Mode::Read => &self.read_view,
        };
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
        let mark = match buf.mark("ghostmd-scroll") {
            Some(m) => { buf.move_mark(&m, &iter); m }
            None => buf.create_mark(Some("ghostmd-scroll"), &iter, true),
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
        self.doc.borrow().mode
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
            let text = self.buffer.text(&self.buffer.start_iter(), &self.buffer.end_iter(), false);
            let base: Option<PathBuf> = self.doc.borrow().path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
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
        self.doc.borrow_mut().mode = mode;
        match mode {
            Mode::Read => {
                self.render_if_stale();
                self.stack.set_visible_child_name("read");
                self.read_view.grab_focus();
            }
            Mode::Edit => {
                self.stack.set_visible_child_name("edit");
                self.edit_view.grab_focus();
            }
        }
        self.refresh_status();
    }

    pub fn save(&self, force: bool) -> SaveOutcome {
        let (path, stamp, ro) = {
            let d = self.doc.borrow();
            (d.path.clone(), d.stamp, d.read_only)
        };
        if ro {
            return SaveOutcome::Failed("file is not valid UTF-8; opened read-only to avoid corrupting it".into());
        }
        let Some(path) = path else { return SaveOutcome::NeedPath };
        let was_missing = self.missing.get();
        if was_missing && !force {
            return SaveOutcome::Missing;
        }
        let text = self.buffer.text(&self.buffer.start_iter(), &self.buffer.end_iter(), false);
        match save::write_atomic(&path, text.as_bytes(), if force { None } else { stamp }) {
            Ok(st) => {
                self.doc.borrow_mut().stamp = Some(st);
                self.buffer.set_modified(false);
                self.missing.set(false);
                self.reload_bar.set_visible(false);
                if was_missing {
                    self.arm_watcher(); // the directory may have been recreated
                }
                SaveOutcome::Saved
            }
            Err(SaveError::ExternalChange) => SaveOutcome::Conflict,
            Err(SaveError::Io(e)) => SaveOutcome::Failed(e.to_string()),
        }
    }

    pub fn save_as(&self, path: &Path) -> SaveOutcome {
        {
            let mut d = self.doc.borrow_mut();
            d.path = Some(path.to_path_buf());
            d.stamp = None;
        }
        self.read_stale.set(true);
        let out = self.save(true);
        self.arm_watcher();
        self.path_changed();
        out
    }

    pub fn refresh_status(&self) {
        let d = self.doc.borrow();
        let name = d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "[no file]".into());
        let mut s = name;
        if self.buffer.is_modified() { s.push_str(" ●"); }
        if d.read_only { s.push_str(" (read-only: not UTF-8)"); }
        if self.missing.get() { s.push_str(" [missing on disk]"); }
        self.path_label.set_text(&s);
        self.mode_label.set_text(d.mode.label());
        let it = self.buffer.iter_at_offset(self.buffer.cursor_position());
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
        pane.buffer.insert(&mut pane.buffer.end_iter(), "added \u{e9}\n");
        assert!(pane.is_dirty());
        assert!(matches!(pane.save(false), SaveOutcome::Saved));
        assert!(!pane.is_dirty());
        assert_eq!(fs::read(&p).unwrap(), "# t\r\nline two\nadded \u{e9}\n".as_bytes());
        // external change, then a save must be refused and leave the disk alone
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&p, "external").unwrap();
        pane.buffer.insert(&mut pane.buffer.end_iter(), "more");
        assert!(matches!(pane.save(false), SaveOutcome::Conflict));
        assert_eq!(fs::read(&p).unwrap(), b"external");
        assert!(pane.is_dirty());
        assert!(matches!(pane.save(true), SaveOutcome::Saved));
        // undo works after load (load is not an undo step)
        pane.buffer.undo();
        fs::remove_file(&p).unwrap();
    }

    fn buf_text(pane: &Pane) -> String {
        pane.buffer.text(&pane.buffer.start_iter(), &pane.buffer.end_iter(), false).to_string()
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
        pane.buffer.insert(&mut pane.buffer.end_iter(), "mine\n");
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
        pane.buffer.insert(&mut pane.buffer.end_iter(), "x");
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
        assert!(pane.missing.get());
        assert_eq!(buf_text(&pane), "disk wins\n", "buffer kept");
        assert!(matches!(pane.save(false), SaveOutcome::Missing));
        assert!(!p.exists());
        assert!(matches!(pane.save(true), SaveOutcome::Saved));
        assert_eq!(fs::read_to_string(&p).unwrap(), "disk wins\n");
        assert!(!pane.missing.get());
        fs::remove_file(&p).unwrap();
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
