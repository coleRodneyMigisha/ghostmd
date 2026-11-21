//! Reading mode v0: pulldown-cmark events -> tagged GtkTextBuffer.
//! Tables are monospace-aligned text (the whole UI is monospace); local images
//! are anchored `Picture` widgets (Spike B, D-009).

use gtk4::prelude::*;
use gtk4::{gdk, pango, TextBuffer, TextTag, TextView};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use crate::scrollmap::ScrollMap;
use crate::theme::Theme;
use std::path::Path;

const MAX_IMG_W: f64 = 720.0;

/// Create the read-view tags, or update their colours in place (theme change).
pub fn install_tags(buf: &TextBuffer, th: &Theme) {
    let t = buf.tag_table();
    let mk = |name: &str, f: &dyn Fn(&TextTag)| {
        let tag = t.lookup(name).unwrap_or_else(|| {
            let tag = TextTag::new(Some(name));
            t.add(&tag);
            tag
        });
        f(&tag);
    };
    mk("body", &|g| g.set_pixels_below_lines(6));
    let heads = [(1, 1.6), (2, 1.35), (3, 1.18), (4, 1.05), (5, 1.0), (6, 1.0)];
    for (n, scale) in heads {
        mk(&format!("h{n}"), &move |g| {
            g.set_scale(scale);
            g.set_weight(700);
            g.set_foreground(Some(&th.heading));
            g.set_pixels_above_lines(10);
            g.set_pixels_below_lines(6);
        });
    }
    mk("strong", &|g| g.set_weight(700));
    mk("emph", &|g| g.set_style(pango::Style::Italic));
    mk("strike", &|g| g.set_strikethrough(true));
    mk("link", &|g| {
        g.set_foreground(Some(&th.link));
        g.set_underline(pango::Underline::Single);
    });
    mk("code", &|g| {
        g.set_background(Some(&th.code_background));
        g.set_foreground(Some(&th.code));
    });
    mk("codeblock", &|g| {
        g.set_background(Some(&th.block_background));
        g.set_foreground(Some(&th.block));
        g.set_left_margin(20);
        g.set_pixels_below_lines(0);
        g.set_wrap_mode(gtk4::WrapMode::None);
    });
    mk("quote", &|g| {
        g.set_foreground(Some(&th.quote));
        g.set_style(pango::Style::Italic);
    });
    mk("rule", &|g| g.set_foreground(Some(&th.rule)));
    mk("table", &|g| {
        g.set_wrap_mode(gtk4::WrapMode::None);
        g.set_pixels_below_lines(0);
        g.set_foreground(Some(&th.foreground));
    });
    mk("marker", &|g| g.set_foreground(Some(&th.marker)));
}

/// Indent tag for a quote depth `q` and list depth `d`, created on first use.
fn indent_tag(buf: &TextBuffer, q: u32, d: u32) -> String {
    let name = format!("ind{q}_{d}");
    let table = buf.tag_table();
    if table.lookup(&name).is_none() {
        let tag = TextTag::new(Some(&name));
        tag.set_left_margin((18 * q + 22 * d) as i32);
        if d > 0 {
            tag.set_indent(-18);
        }
        table.add(&tag);
    }
    name
}

/// A clickable range in the read buffer (character offsets) and its target.
#[derive(Debug, Clone)]
pub struct LinkSpan {
    pub start: i32,
    pub end: i32,
    pub dest: String,
}

#[derive(Default)]
pub struct Rendered {
    pub links: Vec<LinkSpan>,
    pub map: ScrollMap,
}

struct Ctx<'a> {
    buf: &'a TextBuffer,
    view: &'a TextView,
    base: Option<&'a Path>,
    inline: Vec<&'static str>,
    heading: Option<String>,
    quote: u32,
    lists: Vec<Option<u64>>,
    in_code: bool,
    // tables
    in_table: bool,
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell: String,
    // images
    image: Option<(String, String)>, // (dest, alt)
    // links and scroll anchors
    link: Option<(i32, String)>,
    out: Rendered,
    line_starts: Vec<usize>,
}

impl Ctx<'_> {
    fn tags(&self, extra: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = vec!["body".into()];
        if let Some(h) = &self.heading {
            v.push(h.clone());
        }
        if self.quote > 0 {
            v.push("quote".into());
        }
        if self.quote > 0 || !self.lists.is_empty() {
            v.push(indent_tag(self.buf, self.quote.min(6), self.lists.len().min(8) as u32));
        }
        v.extend(self.inline.iter().map(|s| s.to_string()));
        v.extend(extra.iter().map(|s| s.to_string()));
        v
    }

    fn ins(&self, text: &str, extra: &[&str]) {
        let tags = self.tags(extra);
        let refs: Vec<&str> = tags.iter().map(|s| s.as_str()).collect();
        let mut it = self.buf.end_iter();
        self.buf.insert_with_tags_by_name(&mut it, text, &refs);
    }

    fn src_line(&self, byte: usize) -> u32 {
        self.line_starts.partition_point(|&s| s <= byte).saturating_sub(1) as u32
    }

    fn anchor_start(&mut self, byte: usize) {
        let (l, b) = (self.src_line(byte), self.buf.end_iter().line() as u32);
        self.out.map.push(l, b);
    }

    fn anchor_end(&mut self, end_byte: usize) {
        let (l, b) = (self.src_line(end_byte.saturating_sub(1)), self.buf.end_iter().line() as u32);
        self.out.map.push(l, b);
    }

    fn ensure_newline(&self) {
        let it = self.buf.end_iter();
        if !it.starts_line() {
            self.ins("\n", &[]);
        }
    }

    fn text(&mut self, s: &str) {
        if let Some((_, alt)) = &mut self.image {
            alt.push_str(s);
        } else if self.in_table {
            self.cell.push_str(s);
        } else if self.in_code {
            self.ins(s, &["codeblock"]);
        } else {
            self.ins(s, &[]);
        }
    }

    fn image(&self, dest: &str, alt: &str) {
        let path = self.base.map(|b| b.join(dest)).filter(|p| !dest.contains("://") && p.is_file());
        if let Some(p) = path {
            if let Ok(tex) = gdk::Texture::from_filename(&p) {
                let (w, h) = (tex.width() as f64, tex.height() as f64);
                let k = (MAX_IMG_W / w).min(1.0);
                let pic = gtk4::Picture::for_paintable(&tex);
                pic.set_can_shrink(true);
                pic.set_size_request((w * k) as i32, (h * k) as i32);
                pic.set_halign(gtk4::Align::Start);
                let mut it = self.buf.end_iter();
                let anchor = self.buf.create_child_anchor(&mut it);
                self.view.add_child_at_anchor(&pic, &anchor);
                self.ins("\n", &[]);
                return;
            }
        }
        self.ins(&format!("[image: {alt}]"), &["marker"]);
    }

    fn finish_table(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut w = vec![1usize; cols];
        for r in &rows {
            for (i, c) in r.iter().enumerate() {
                w[i] = w[i].max(c.chars().count());
            }
        }
        let line = |l: &str, m: &str, r: &str| {
            let mut s = String::from(l);
            for (i, n) in w.iter().enumerate() {
                s.push_str(&"─".repeat(n + 2));
                s.push_str(if i + 1 == cols { r } else { m });
            }
            s.push('\n');
            s
        };
        let mut out = line("┌", "┬", "┐");
        for (ri, r) in rows.iter().enumerate() {
            out.push('│');
            for (i, n) in w.iter().enumerate() {
                let c = r.get(i).map(String::as_str).unwrap_or("");
                out.push(' ');
                out.push_str(c);
                out.push_str(&" ".repeat(n - c.chars().count() + 1));
                out.push('│');
            }
            out.push('\n');
            if ri == 0 && rows.len() > 1 {
                out.push_str(&line("├", "┼", "┤"));
            }
        }
        out.push_str(&line("└", "┴", "┘"));
        self.ins(&out, &["table"]);
        self.ins("\n", &[]);
    }
}

pub fn render(buf: &TextBuffer, view: &TextView, src: &str, base: Option<&Path>) -> Rendered {
    buf.set_text("");
    let mut line_starts = vec![0usize];
    line_starts.extend(src.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);
    let mut c = Ctx {
        buf, view, base,
        inline: vec![], heading: None, quote: 0, lists: vec![], in_code: false,
        in_table: false, rows: vec![], row: vec![], cell: String::new(), image: None,
        link: None, out: Rendered::default(), line_starts,
    };
    for (ev, range) in Parser::new_ext(src, opts).into_offset_iter() {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    let n = match level {
                        HeadingLevel::H1 => 1, HeadingLevel::H2 => 2, HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4, HeadingLevel::H5 => 5, HeadingLevel::H6 => 6,
                    };
                    c.anchor_start(range.start);
                    c.heading = Some(format!("h{n}"));
                }
                Tag::Paragraph => {
                    c.anchor_start(range.start);
                    if c.quote > 0 { c.ins(&"▎ ".repeat(c.quote as usize), &["marker"]); }
                }
                Tag::BlockQuote(_) => c.quote += 1,
                Tag::CodeBlock(kind) => {
                    c.ensure_newline();
                    c.anchor_start(range.start);
                    c.in_code = true;
                    if let CodeBlockKind::Fenced(l) = kind {
                        if !l.is_empty() {
                            c.ins(&format!("{l}\n"), &["codeblock", "marker"]);
                        }
                    }
                }
                Tag::List(start) => c.lists.push(start),
                Tag::Item => {
                    c.ensure_newline();
                    c.anchor_start(range.start);
                    let marker = match c.lists.last_mut() {
                        Some(Some(n)) => { let s = format!("{n}. "); *n += 1; s }
                        _ => "• ".to_string(),
                    };
                    c.ins(&marker, &["marker"]);
                }
                Tag::Emphasis => c.inline.push("emph"),
                Tag::Strong => c.inline.push("strong"),
                Tag::Strikethrough => c.inline.push("strike"),
                Tag::Link { dest_url, .. } => {
                    c.link = Some((c.buf.end_iter().offset(), dest_url.to_string()));
                    c.inline.push("link");
                }
                Tag::Image { dest_url, .. } => c.image = Some((dest_url.to_string(), String::new())),
                Tag::Table(_) => { c.ensure_newline(); c.anchor_start(range.start); c.in_table = true; c.rows.clear(); }
                Tag::TableHead | Tag::TableRow => c.row.clear(),
                Tag::TableCell => c.cell.clear(),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => { c.ins("\n", &[]); c.heading = None; c.anchor_end(range.end); }
                TagEnd::Paragraph => { c.ins("\n", &[]); c.anchor_end(range.end); }
                TagEnd::BlockQuote(_) => c.quote = c.quote.saturating_sub(1),
                TagEnd::CodeBlock => { c.ensure_newline(); c.anchor_end(range.end); c.in_code = false; c.ins("\n", &[]); }
                TagEnd::List(_) => { c.lists.pop(); if c.lists.is_empty() { c.ensure_newline(); } }
                TagEnd::Item => { c.ensure_newline(); c.anchor_end(range.end); }
                TagEnd::Link => {
                    c.inline.pop();
                    if let Some((start, dest)) = c.link.take() {
                        let end = c.buf.end_iter().offset();
                        if end > start { c.out.links.push(LinkSpan { start, end, dest }); }
                    }
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => { c.inline.pop(); }
                TagEnd::Image => {
                    if let Some((d, a)) = c.image.take() { c.image(&d, &a); }
                }
                TagEnd::TableCell => { let s = std::mem::take(&mut c.cell); c.row.push(s); }
                TagEnd::TableHead | TagEnd::TableRow => { let r = std::mem::take(&mut c.row); c.rows.push(r); }
                TagEnd::Table => { c.in_table = false; c.finish_table(); c.anchor_end(range.end); }
                _ => {}
            },
            Event::Text(s) => c.text(&s),
            Event::Code(s) => {
                if c.in_table { c.cell.push_str(&s); }
                else if let Some((_, a)) = &mut c.image { a.push_str(&s); }
                else { c.ins(&s, &["code"]); }
            }
            Event::SoftBreak => c.text(" "),
            Event::HardBreak => c.text("\n"),
            Event::Rule => { c.anchor_start(range.start); c.ins(&"─".repeat(48), &["rule"]); c.ins("\n", &[]); }
            Event::TaskListMarker(done) => c.ins(if done { "☑ " } else { "☐ " }, &["marker"]),
            Event::FootnoteReference(s) => c.ins(&format!("[^{s}]"), &["marker"]),
            Event::Html(s) | Event::InlineHtml(s) => c.ins(&s, &["rule"]),
            _ => {}
        }
    }
    c.out
}
