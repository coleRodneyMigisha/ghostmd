//! The read view: a GtkTextView that also draws what belongs to the layout, not the
//! text, of code panels (D-031): line numbers, the `↪` sign on wrapped rows and the
//! language label. They are painted above the text, never inserted into the buffer,
//! so selecting and copying give back the code exactly as written.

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
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ReadView {
        const NAME: &'static str = "GhostmdReadView";
        type Type = super::ReadView;
        type ParentType = gtk4::TextView;
    }

    impl ObjectImpl for ReadView {}
    impl WidgetImpl for ReadView {}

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
}
