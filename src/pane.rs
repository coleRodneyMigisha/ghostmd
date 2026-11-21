//! A Pane owns one document view: an edit view (GtkSourceView) and a read view
//! (tagged GtkTextView) in a stack, plus a status line. Single pane for now;
//! splits (M4) will put several of these in a GtkPaned tree.

use crate::document::{Document, Mode};
use crate::links::{self, Link};
use crate::render::{self, Rendered};
use crate::save::{self, SaveError};
use gtk4::prelude::*;
use gtk4::{Box as GBox, Label, Orientation, ScrolledWindow, Stack, TextView, WrapMode};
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
    stack: Stack,
    path_label: Label,
    mode_label: Label,
    pos_label: Label,
    read_stale: Cell<bool>,
    rendered: RefCell<Rendered>,
    on_link: RefCell<Option<Rc<dyn Fn(Link)>>>,
}

pub enum SaveOutcome {
    Saved,
    /// Needs a path first (new document).
    NeedPath,
    /// File changed on disk since load.
    Conflict,
    Failed(String),
}

impl Pane {
    pub fn new() -> Rc<Pane> {
        let buffer = sourceview5::Buffer::new(None);
        if let Some(lang) = sourceview5::LanguageManager::default().language("markdown") {
            buffer.set_language(Some(&lang));
        }
        let schemes = sourceview5::StyleSchemeManager::default();
        if let Some(s) = schemes.scheme("Adwaita-dark").or_else(|| schemes.scheme("classic-dark")) {
            buffer.set_style_scheme(Some(&s));
        }
        buffer.set_highlight_matching_brackets(false);

        let edit_view = sourceview5::View::with_buffer(&buffer);
        edit_view.set_wrap_mode(WrapMode::WordChar);
        edit_view.set_monospace(true);
        edit_view.set_auto_indent(true);
        edit_view.set_show_line_numbers(false);
        edit_view.set_highlight_current_line(false);

        let read_buf = gtk4::TextBuffer::new(None);
        render::install_tags(&read_buf);
        let read_view = TextView::with_buffer(&read_buf);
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
        let mode_label = Label::new(None);
        mode_label.add_css_class("mode");
        let pos_label = Label::new(None);
        let bar = GBox::new(Orientation::Horizontal, 16);
        bar.add_css_class("statusline");
        bar.append(&path_label);
        bar.append(&mode_label);
        bar.append(&pos_label);

        let root = GBox::new(Orientation::Vertical, 0);
        root.append(&stack);
        root.append(&bar);

        let pane = Rc::new(Pane {
            root, doc: RefCell::new(Document::empty()), buffer, edit_view, read_view, stack,
            path_label, mode_label, pos_label, read_stale: Cell::new(true),
            rendered: RefCell::new(Rendered::default()), on_link: RefCell::new(None),
        });
        pane.wire_links();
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

    pub fn is_dirty(&self) -> bool {
        self.buffer.is_modified()
    }

    pub fn load(&self, path: &Path) -> std::io::Result<()> {
        let (doc, text) = Document::load(path)?;
        self.buffer.begin_irreversible_action();
        self.buffer.set_text(&text);
        self.buffer.end_irreversible_action();
        self.buffer.set_modified(false);
        self.buffer.place_cursor(&self.buffer.start_iter());
        self.edit_view.set_editable(!doc.read_only);
        *self.doc.borrow_mut() = doc;
        self.set_mode(Mode::Read);
        Ok(())
    }

    pub fn mode(&self) -> Mode {
        self.doc.borrow().mode
    }

    pub fn toggle_mode(&self) {
        let next = if self.mode() == Mode::Read { Mode::Edit } else { Mode::Read };
        self.set_mode(next);
    }

    fn set_mode(&self, mode: Mode) {
        self.doc.borrow_mut().mode = mode;
        match mode {
            Mode::Read => {
                if self.read_stale.replace(false) {
                    let text = self.buffer.text(&self.buffer.start_iter(), &self.buffer.end_iter(), false);
                    let base: Option<PathBuf> = self.doc.borrow().path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
                    let rb = self.read_view.buffer();
                    let t = std::time::Instant::now();
                    *self.rendered.borrow_mut() = render::render(&rb, &self.read_view, &text, base.as_deref());
                    if std::env::var_os("GHOSTMD_TIMING").is_some() {
                        eprintln!("render_ms={:.1} lines={}", t.elapsed().as_secs_f64() * 1000.0, rb.line_count());
                    }
                }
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
        let text = self.buffer.text(&self.buffer.start_iter(), &self.buffer.end_iter(), false);
        match save::write_atomic(&path, text.as_bytes(), if force { None } else { stamp }) {
            Ok(st) => {
                self.doc.borrow_mut().stamp = Some(st);
                self.buffer.set_modified(false);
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
        self.save(true)
    }

    pub fn refresh_status(&self) {
        let d = self.doc.borrow();
        let name = d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "[no file]".into());
        let mut s = name;
        if self.buffer.is_modified() { s.push_str(" ●"); }
        if d.read_only { s.push_str(" (read-only: not UTF-8)"); }
        self.path_label.set_text(&s);
        self.mode_label.set_text(d.mode.label());
        let it = self.buffer.iter_at_offset(self.buffer.cursor_position());
        self.pos_label.set_text(&format!("{}:{}", it.line() + 1, it.line_offset() + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Needs a display. One GTK test only: GTK must stay on a single thread.
    #[test]
    fn edit_save_conflict_flow() {
        if gtk4::init().is_err() { eprintln!("no display, skipping"); return; }
        sourceview5::init();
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
}
