//! The read view: a GtkTextView that also draws what belongs to the layout, not the
//! text, of code panels (D-031): line numbers, the `↪` sign on wrapped rows and the
//! language label. They are painted above the text, never inserted into the buffer,
//! so selecting and copying give back the code exactly as written.
//! It also holds the tables (D-032): each is its own sideways scroller, sized to the
//! width of the text area, so a wide table scrolls by itself instead of the page.

use crate::render::Panel;
use gtk4::subclass::prelude::*;
use gtk4::{gdk, glib, graphene, pango, prelude::*};
use std::cell::RefCell;

#[derive(Clone, Default)]
pub struct Overlay {
    pub panels: Vec<Panel>,
    pub numbers: bool,
    /// Line numbers and label.
    pub muted: Option<gdk::RGBA>,
    /// The wrap sign.
    pub mark: Option<gdk::RGBA>,
    /// Panel background.
    pub panel: Option<gdk::RGBA>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ReadView {
        pub overlay: RefCell<Overlay>,
        /// Table scrollers and their left offset (list/quote margin).
        pub tables: RefCell<Vec<(gtk4::ScrolledWindow, i32)>>,
        pub fit_pending: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ReadView {
        const NAME: &'static str = "GhostmdReadView";
        type Type = super::ReadView;
        type ParentType = gtk4::TextView;
    }

    impl ObjectImpl for ReadView {}
    impl WidgetImpl for ReadView {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.obj().fit_tables_later();
        }
    }

    impl TextViewImpl for ReadView {
        fn snapshot_layer(&self, layer: gtk4::TextViewLayer, snapshot: gtk4::Snapshot) {
            self.parent_snapshot_layer(layer, snapshot.clone());
            let o = self.overlay.borrow();
            match layer {
                gtk4::TextViewLayer::BelowText => super::draw_panels(&self.obj(), &o, &snapshot),
                gtk4::TextViewLayer::AboveText => super::draw(&self.obj(), &o, &snapshot),
                _ => {}
            }
        }
    }
}

glib::wrapper! {
    pub struct ReadView(ObjectSubclass<imp::ReadView>)
        @extends gtk4::TextView, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Scrollable;
}

impl ReadView {
    pub fn new(buf: &gtk4::TextBuffer) -> ReadView {
        glib::Object::builder().property("buffer", buf).build()
    }

    /// Replace the table list (after a render) and size them to the text area.
    pub fn set_tables(&self, tables: Vec<(gtk4::ScrolledWindow, i32)>) {
        *self.imp().tables.borrow_mut() = tables;
        self.fit_tables_later();
    }

    /// Width a table at left offset `base` may take: the text area minus the offset.
    fn table_width(&self, base: i32) -> i32 {
        let tv: &gtk4::TextView = self.upcast_ref();
        (tv.visible_rect().width() - base).max(40)
    }

    /// Size requests cannot change during an allocation, so the fit runs on idle.
    fn fit_tables_later(&self) {
        if self.imp().fit_pending.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(v) = weak.upgrade() else { return };
            v.imp().fit_pending.set(false);
            for (sw, base) in v.imp().tables.borrow().iter() {
                let w = v.table_width(*base);
                if sw.width_request() != w {
                    sw.set_size_request(w, -1);
                }
            }
        });
    }

    pub fn set_panels(&self, panels: Vec<Panel>) {
        self.imp().overlay.borrow_mut().panels = panels;
        self.queue_draw();
    }

    pub fn set_style(&self, numbers: bool, muted: &str, mark: &str, panel: &str) {
        let mut o = self.imp().overlay.borrow_mut();
        o.numbers = numbers;
        o.muted = gdk::RGBA::parse(muted).ok();
        o.mark = gdk::RGBA::parse(mark).ok();
        o.panel = gdk::RGBA::parse(panel).ok();
        drop(o);
        self.queue_draw();
    }

    /// Buffer y of every wrapped (continuation) row of buffer line `line`.
    pub fn continuation_rows(&self, line: i32) -> Vec<i32> {
        let tv: &gtk4::TextView = self.upcast_ref();
        let Some(mut it) = tv.buffer().iter_at_line(line) else { return vec![] };
        let mut ys = Vec::new();
        while tv.forward_display_line(&mut it) && it.line() == line && !it.is_end() {
            ys.push(tv.iter_location(&it).y());
        }
        ys
    }
}

fn text_at(view: &ReadView, snap: &gtk4::Snapshot, text: &str, x: f32, y: f32, scale: f64, color: &gdk::RGBA, right: bool) {
    let layout = view.create_pango_layout(Some(text));
    if scale != 1.0 {
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrFloat::new_scale(scale));
        layout.set_attributes(Some(&attrs));
    }
    let w = if right { layout.pixel_size().0 as f32 } else { 0.0 };
    snap.save();
    snap.translate(&graphene::Point::new(x - w, y));
    snap.append_layout(&layout, color);
    snap.restore();
}

/// Buffer-coordinate rectangles (x, y, w, h) of the panels that touch the visible area.
fn visible_panels(view: &ReadView, o: &Overlay) -> Vec<(usize, i32, i32, i32, i32)> {
    let tv: &gtk4::TextView = view.upcast_ref();
    let buf = tv.buffer();
    let vis = tv.visible_rect();
    let right = vis.x() + vis.width();
    let line_y = |l: i32| buf.iter_at_line(l).map(|it| tv.line_yrange(&it));
    o.panels.iter().enumerate().filter_map(|(i, p)| {
        let ((y0, _), (yl, hl)) = (line_y(p.first)?, line_y(p.last)?);
        let visible = yl + hl >= vis.y() && y0 <= vis.y() + vis.height();
        visible.then_some((i, p.geom.base, y0, right - p.geom.base, yl + hl - y0))
    }).collect()
}

fn draw_panels(view: &ReadView, o: &Overlay, snap: &gtk4::Snapshot) {
    let Some(bg) = o.panel else { return };
    for (_, x, y, w, h) in visible_panels(view, o) {
        snap.append_color(&bg, &graphene::Rect::new(x as f32, y as f32, w as f32, h as f32));
    }
}

fn draw(view: &ReadView, o: &Overlay, snap: &gtk4::Snapshot) {
    let (Some(muted), Some(mark)) = (o.muted, o.mark) else { return };
    let tv: &gtk4::TextView = view.upcast_ref();
    let buf = tv.buffer();
    let vis = tv.visible_rect();
    for (i, x, y0, w, _) in visible_panels(view, o) {
        let p = &o.panels[i];
        if let Some(label) = &p.label {
            text_at(view, snap, label, (x + w) as f32 - 8.0, y0 as f32 + 2.0, 0.8, &muted, true);
        }
        // Only the lines in view.
        let from = tv.line_at_y(vis.y()).0.line().max(p.first);
        let to = tv.line_at_y(vis.y() + vis.height()).0.line().min(p.last);
        for l in from..=to {
            let Some(it) = buf.iter_at_line(l) else { continue };
            let y = tv.iter_location(&it).y() as f32;
            if o.numbers {
                text_at(view, snap, &(l - p.first + 1).to_string(), p.geom.num_right as f32, y, 1.0, &muted, true);
            }
            for cy in view.continuation_rows(l) {
                text_at(view, snap, "↪", p.geom.wrap_x as f32, cy as f32, 1.0, &mark, false);
            }
        }
    }
}

/// A table as its own sideways scroller: a selectable monospace label with the
/// box-drawn text, no frame, styled like the text around it (`.md-table` in the CSS).
/// Vertical wheel movement goes to the page; Shift+wheel and sideways swipes scroll the
/// table. Ctrl+wheel never arrives here (the window takes it first for the zoom).
/// `markup` is Pango markup: the same text with `<a href>` around links and mentions.
pub fn table_widget(markup: &str, outer: &gtk4::TextView) -> (gtk4::ScrolledWindow, gtk4::Label) {
    let label = gtk4::Label::builder().selectable(true).xalign(0.0).wrap(false).build();
    label.set_markup(markup);
    label.add_css_class("md-table");
    let sw = gtk4::ScrolledWindow::builder()
        .child(&label)
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .overlay_scrolling(true)
        .build();
    sw.add_css_class("md-table-scroll");
    let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    wheel.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let (outer, me) = (outer.downgrade(), sw.downgrade());
    wheel.connect_scroll(move |c, dx, dy| {
        let (Some(outer), Some(me)) = (outer.upgrade(), me.upgrade()) else { return glib::Propagation::Proceed };
        let wheel_unit = c.unit() == gdk::ScrollUnit::Wheel;
        let step = |adj: &gtk4::Adjustment, d: f64| if wheel_unit { d * adj.page_size().powf(2.0 / 3.0) } else { d };
        let shift = c.current_event_state().contains(gdk::ModifierType::SHIFT_MASK);
        let (h, v) = if shift && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
        if h != 0.0 {
            let a = me.hadjustment();
            a.set_value((a.value() + step(&a, h)).clamp(a.lower(), a.upper() - a.page_size()));
        }
        if v != 0.0 {
            if let Some(a) = outer.vadjustment() {
                a.set_value((a.value() + step(&a, v)).clamp(a.lower(), a.upper() - a.page_size()));
            }
        }
        glib::Propagation::Stop
    });
    sw.add_controller(wheel);
    (sw, label)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::render::{self, CodeLook};
    use crate::theme::Theme;
    use std::time::{Duration, Instant};

    const DOC: &str = "Intro.\n\n```rust\nfn main() {\n    let s = \"a very long string that has to wrap in a narrow window, really it does, more words here\";\n}\n```\n\n```\nplain\n```\n";

    /// Run from `gtk_suite`: code panels keep the text exact, highlight, wrap with
    /// signs drawn outside the buffer, and follow the theme in place.
    pub(crate) fn code_panel_flow() {
        let buf = gtk4::TextBuffer::new(None);
        render::install_tags(&buf, &Theme::dark());
        let view = ReadView::new(&buf);
        view.set_wrap_mode(gtk4::WrapMode::WordChar);
        let tv: gtk4::TextView = view.clone().upcast();
        let out = render::render(&buf, &tv, DOC, None, CodeLook { cw: 8, numbers: false });
        view.set_panels(out.panels.clone());

        // Two panels; the language is a label, not a line of text.
        let labels: Vec<_> = out.panels.iter().map(|p| p.label.clone()).collect();
        assert_eq!(labels, vec![Some("rust".to_string()), None]);
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        assert!(!text.contains("rust"), "{text}");

        // Copying the panel gives the code back unchanged.
        let p = &out.panels[0];
        let a = buf.iter_at_line(p.first).unwrap();
        let mut b = buf.iter_at_line(p.last).unwrap();
        b.forward_to_line_end();
        let code = DOC.split("```rust\n").nth(1).unwrap().split("\n```").next().unwrap();
        assert_eq!(buf.text(&a, &b, false), code);

        // Highlighting: "fn" carries the keyword tag.
        let kw = buf.tag_table().lookup("syn-keyword").unwrap();
        assert!(buf.iter_at_line(p.first).unwrap().has_tag(&kw));

        // Wrapping in a narrow window: continuation rows exist, buffer lines do not change.
        let lines = buf.line_count();
        let sw = gtk4::ScrolledWindow::builder().child(&view).hscrollbar_policy(gtk4::PolicyType::Never).build();
        let win = gtk4::Window::builder().default_width(320).default_height(400).child(&sw).build();
        win.present();
        let ctx = glib::MainContext::default();
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && view.continuation_rows(p.first + 1).is_empty() {
            ctx.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!view.continuation_rows(p.first + 1).is_empty(), "long line did not wrap");
        assert!(view.continuation_rows(p.first).is_empty());
        assert_eq!(buf.line_count(), lines);

        // A theme change recolours the syntax tags in place.
        let light = Theme::light();
        render::install_tags(&buf, &light);
        let want = gdk::RGBA::parse(&light.heading).unwrap();
        assert_eq!(kw.foreground_rgba(), Some(want));
        win.close();
    }

    /// Run from `gtk_suite`: a wide table scrolls by itself, the page does not.
    pub(crate) fn table_flow() {
        let doc = format!("Before.\n\n| a | b |\n|---|---|\n| {} | x |\n\nAfter.\n", "w".repeat(200));
        let buf = gtk4::TextBuffer::new(None);
        render::install_tags(&buf, &Theme::dark());
        let view = ReadView::new(&buf);
        view.set_wrap_mode(gtk4::WrapMode::WordChar);
        let outer = gtk4::ScrolledWindow::builder().child(&view).hscrollbar_policy(gtk4::PolicyType::Automatic).build();
        let win = gtk4::Window::builder().default_width(360).default_height(300).child(&outer).build();
        win.present();
        let tv: gtk4::TextView = view.clone().upcast();
        let ctx = glib::MainContext::default();
        let spin = |done: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end && !done() {
                ctx.iteration(false);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        spin(&|| tv.visible_rect().width() > 100);
        let out = render::render(&buf, &tv, &doc, None, CodeLook::default());
        assert_eq!(out.tables.len(), 1);
        let sw = out.tables[0].0.clone();
        view.set_tables(out.tables);

        // The table text lives in the widget, not in the page's buffer.
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        assert!(!text.contains('┌') && text.contains("Before.") && text.contains("After."), "{text}");
        let vp = sw.child().and_downcast::<gtk4::Viewport>().unwrap();
        let label = vp.child().and_downcast::<gtk4::Label>().unwrap();
        assert!(label.text().starts_with('┌') && label.text().contains(&"w".repeat(200)));
        assert!(label.is_selectable());

        // Scrolls sideways by itself; the page does not get wider than the window.
        let ha = sw.hadjustment();
        spin(&|| ha.upper() > ha.page_size() + 1.0 && ha.page_size() > 0.0);
        assert!(ha.upper() > ha.page_size() + 1.0, "table does not overflow: {} <= {}", ha.upper(), ha.page_size());
        let page = outer.hadjustment();
        assert!(page.upper() <= page.page_size() + 1.0, "page overflows: {} > {}", page.upper(), page.page_size());
        assert!(sw.width_request() <= tv.visible_rect().width());

        // Narrower window: the table follows.
        let before = sw.width_request();
        win.set_default_size(260, 300);
        spin(&|| sw.width_request() < before);
        assert!(sw.width_request() < before, "table width did not follow the window");
        win.close();
    }

    /// Run from `gtk_suite`: names of existing Markdown files become links in prose,
    /// in inline code and in table cells; names of missing files stay plain text.
    pub(crate) fn mention_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-mentions-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("BUILD_PLAN.md"), "x").unwrap();
        std::fs::write(d.join("sub/b.md"), "x").unwrap();
        let doc = "See BUILD_PLAN.md and `sub/b.md` but not gone.md.\n\n\
                   *in emph sub/b.md*\n\n\
                   | file | what |\n|---|---|\n| `BUILD_PLAN.md` | [plan](sub/b.md) & gone.md |\n";
        let buf = gtk4::TextBuffer::new(None);
        render::install_tags(&buf, &Theme::dark());
        let view = ReadView::new(&buf);
        let tv: gtk4::TextView = view.clone().upcast();
        let out = render::render(&buf, &tv, doc, Some(&d), CodeLook::default());
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        let words: Vec<String> = out.links.iter()
            .map(|l| buf.text(&buf.iter_at_offset(l.start), &buf.iter_at_offset(l.end), false).to_string()).collect();
        assert_eq!(words, vec!["BUILD_PLAN.md", "sub/b.md", "sub/b.md"], "{text}");
        assert!(out.links.iter().all(|l| l.dest == buf.text(&buf.iter_at_offset(l.start), &buf.iter_at_offset(l.end), false).as_str()));
        assert!(text.contains("See BUILD_PLAN.md and sub/b.md but not gone.md."), "text unchanged: {text}");
        let mention = buf.tag_table().lookup("mention").unwrap();
        assert!(buf.iter_at_offset(out.links[0].start).has_tag(&mention));
        // table: markup links, plain text unchanged
        assert_eq!(out.table_labels.len(), 1);
        let label = &out.table_labels[0];
        let m = label.label().to_string();
        assert!(m.contains("<a href=\"BUILD_PLAN.md\">BUILD_PLAN.md</a>"), "{m}");
        assert!(m.contains("<a href=\"sub/b.md\">plan</a>"), "{m}");
        assert!(m.contains("&amp; gone.md") && !m.contains("href=\"gone.md\""), "{m}");
        assert!(label.text().contains("│ BUILD_PLAN.md │ plan & gone.md │"), "{}", label.text());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
