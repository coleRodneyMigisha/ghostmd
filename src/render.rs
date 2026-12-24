//! Reading mode v0: pulldown-cmark events -> tagged GtkTextBuffer.
//! Tables are monospace-aligned text (the whole UI is monospace); local images
//! are anchored `Picture` widgets (Spike B).

use gtk4::prelude::*;
use gtk4::{gdk, pango, TextBuffer, TextTag, TextView};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use crate::scrollmap::ScrollMap;
use crate::theme::Theme;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::path::{Path, PathBuf};

const MAX_IMG_W: f64 = 720.0;
// Limits on what one document may cost: a few bytes of Markdown can name gigabytes.
const MAX_IMG_BYTES: u64 = 32 << 20;
/// Pixels of one picture as stored (a 64 Mpx photo), and of all decoded ones together.
const MAX_IMG_PIXELS: i64 = 64_000_000;
/// Beyond this a picture is decoded at this width (twice the width it is shown at).
const DECODE_W: i32 = 1440;
/// Table widgets per page; later tables are plain text.
const MAX_TABLES: usize = 500;
/// Characters a table may take once its columns are padded to equal width.
const MAX_PADDED: usize = 2_000_000;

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
    // A file named in prose or in inline code that exists: clickable, keeps its own colour.
    mk("mention", &|g| g.set_underline(pango::Underline::Single));
    mk("code", &|g| {
        g.set_background(Some(&th.code_background));
        g.set_foreground(Some(&th.code));
    });
    mk("codeblock", &|g| {
        // The panel background is drawn by the read view as one rectangle (gutter included).
        g.set_foreground(Some(&th.block));
        g.set_pixels_above_lines(0);
        g.set_pixels_below_lines(0);
        g.set_wrap_mode(gtk4::WrapMode::WordChar);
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
    // Created after "codeblock", so they win over its foreground.
    for c in crate::highlight::CLASSES {
        mk(c.tag(), &|g| {
            g.set_foreground(Some(&c.color(th)));
            if c == crate::highlight::Class::Comment {
                g.set_style(pango::Style::Italic);
            }
        });
    }
}

/// What the code panels depend on besides colours: the width of one character of
/// the current font (pixels) and whether line numbers are drawn. A change re-renders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CodeLook {
    pub cw: i32,
    pub numbers: bool,
}

impl Default for CodeLook {
    fn default() -> Self {
        CodeLook { cw: 8, numbers: false }
    }
}

/// Horizontal layout of one code panel, in pixels from the text area's left edge.
/// The panel spans from `base` to the right edge. Gutter: [base + pad, num_right] line numbers, then the wrap sign at `wrap_x`,
/// then the code at `text_x`. Wrapped rows start at `text_x` plus the line's indent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geom {
    pub base: i32,
    pub num_right: i32,
    pub wrap_x: i32,
    pub text_x: i32,
}

pub fn geom(base: i32, digits: u32, look: CodeLook) -> Geom {
    let cw = look.cw.max(1);
    let num_right = base + cw + if look.numbers { digits as i32 * cw } else { 0 };
    let wrap_x = num_right + if look.numbers { cw } else { 0 };
    Geom { base, num_right, wrap_x, text_x: wrap_x + 2 * cw }
}

/// Columns of leading whitespace (tabs to the next multiple of 8, as GTK draws them).
pub fn indent_cols(line: &str) -> i32 {
    let mut col = 0;
    for ch in line.chars() {
        match ch {
            ' ' => col += 1,
            '\t' => col = (col / 8 + 1) * 8,
            _ => break,
        }
    }
    col.min(64)
}

/// One rendered code block, for the overlay that draws its gutter and label.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    /// First and last buffer line (inclusive).
    pub first: i32,
    pub last: i32,
    /// The fence's language word as written, if any.
    pub label: Option<String>,
    pub geom: Geom,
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
    pub panels: Vec<Panel>,
    /// Table scrollers and their left offset, for `ReadView::set_tables`.
    pub tables: Vec<(gtk4::ScrolledWindow, i32)>,
    /// The labels inside the tables; their `<a href>` links are wired up by the pane.
    pub table_labels: Vec<gtk4::Label>,
}

/// A decoded picture and its original width and height, or why there is none.
type Picture = Result<(gdk::Texture, i32, i32), &'static str>;

/// Width and height written in the header of the common bitmap formats.
fn header_size(b: &[u8]) -> Option<(u32, u32)> {
    let be = |i: usize, n: usize| b.get(i..i + n).map(|s| s.iter().fold(0u32, |v, &x| v << 8 | u32::from(x)));
    let le = |i: usize, n: usize| b.get(i..i + n).map(|s| s.iter().rev().fold(0u32, |v, &x| v << 8 | u32::from(x)));
    if b.starts_with(b"\x89PNG") {
        return Some((be(16, 4)?, be(20, 4)?));
    }
    if b.starts_with(b"GIF8") {
        return Some((le(6, 2)?, le(8, 2)?));
    }
    if b.starts_with(b"BM") {
        return Some((le(18, 4)?, (le(22, 4)? as i32).unsigned_abs()));
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP".as_slice()) {
        return match b.get(12..16)? {
            b"VP8X" => Some((le(24, 3)? + 1, le(27, 3)? + 1)),
            b"VP8L" => le(21, 4).map(|v| ((v & 0x3fff) + 1, (v >> 14 & 0x3fff) + 1)),
            _ => Some((le(26, 2)? & 0x3fff, le(28, 2)? & 0x3fff)),
        };
    }
    if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        // Tags 256 and 257 of the first directory, a short or a long.
        let get = |i, n| if b[0] == b'I' { le(i, n) } else { be(i, n) };
        let dir = get(4, 4)? as usize;
        let tag = |want| (0..get(dir, 2)? as usize).map(|k| dir + 2 + 12 * k)
            .find(|&e| get(e, 2) == Some(want))
            .and_then(|e| get(e + 8, if get(e + 2, 2) == Some(3) { 2 } else { 4 }));
        return Some((tag(256)?, tag(257)?));
    }
    if b.get(4..8) == Some(b"ftyp".as_slice()) {
        // AVIF and HEIF: the largest of the "ispe" (image size) boxes.
        return b.windows(4).enumerate().filter(|(_, w)| w == b"ispe")
            .filter_map(|(i, _)| Some((be(i + 8, 4)?, be(i + 12, 4)?)))
            .max_by_key(|&(w, h)| u64::from(w) * u64::from(h));
    }
    if b.starts_with(b"\xff\xd8") {
        // Walk the segments to the frame header (SOF0..SOF15, less DHT, JPG and DAC).
        let mut i = 2;
        loop {
            // Decoders skip stray bytes between segments, so this must too.
            i += b.get(i..)?.iter().position(|&x| x == 0xff)?;
            let m = *b.get(i + 1)?;
            match m {
                0xff => i += 1,
                0x00 | 0x01 | 0xd0..=0xd8 => i += 2,
                0xd9 | 0xda => return None,
                0xc0..=0xcf if !matches!(m, 0xc4 | 0xc8 | 0xcc) => return Some((be(i + 7, 2)?, be(i + 5, 2)?)),
                _ => i += 2 + be(i + 2, 2)? as usize,
            }
        }
    }
    None
}

/// Read and decode one picture within the limits. A header that says it
/// is too large never reaches a decoder. Otherwise the size is taken from the loader,
/// which also covers SVG, and the decode size chosen there.
fn decode(path: &Path) -> Picture {
    let bytes = crate::document::read_regular(path, MAX_IMG_BYTES).map_err(|_| "image")?.1;
    if let Some((w, h)) = header_size(&bytes) {
        if u64::from(w) * u64::from(h) > MAX_IMG_PIXELS as u64 {
            return Err("image too large");
        }
        // Small enough as it is: GTK's own loader, which keeps the pixels exactly.
        if w <= DECODE_W as u32 {
            let tex = gdk::Texture::from_bytes(&gtk4::glib::Bytes::from_owned(bytes)).map_err(|_| "image")?;
            return Ok((tex, w as i32, h as i32));
        }
    }
    let loader = gtk4::gdk_pixbuf::PixbufLoader::new();
    let size = Rc::new(Cell::new((0, 0)));
    let seen = size.clone();
    loader.connect_size_prepared(move |l, w, h| {
        seen.set((w, h));
        if i64::from(w) * i64::from(h) > MAX_IMG_PIXELS {
            l.set_size(1, 1);
        } else if w > DECODE_W {
            l.set_size(DECODE_W, (i64::from(h) * i64::from(DECODE_W) / i64::from(w)).max(1) as i32);
        }
    });
    let written = loader.write(&bytes);
    let closed = loader.close();
    let (w, h) = size.get();
    if i64::from(w) * i64::from(h) > MAX_IMG_PIXELS {
        return Err("image too large");
    }
    if written.is_err() || closed.is_err() {
        return Err("image");
    }
    let pixbuf = loader.pixbuf().ok_or("image")?;
    Ok((gdk::Texture::for_pixbuf(&pixbuf), w, h))
}

/// A piece of a table cell, with the link it belongs to (if any).
type Seg = (String, Option<String>);

struct Ctx<'a> {
    buf: &'a TextBuffer,
    view: &'a TextView,
    base: Option<&'a Path>,
    inline: Vec<&'static str>,
    heading: Option<String>,
    quote: u32,
    lists: Vec<Option<u64>>,
    in_code: bool,
    code: String,
    code_info: Option<String>,
    look: CodeLook,
    // tables
    in_table: bool,
    rows: Vec<Vec<Vec<Seg>>>,
    row: Vec<Vec<Seg>>,
    cell: Vec<Seg>,
    cell_link: Option<String>,
    /// Prose waiting to be inserted: pulldown-cmark can split one word over several
    /// text events (`BUILD_PLAN.md` around the `_`), so mentions are found on the whole run.
    pending: String,
    // images
    image: Option<(String, String)>, // (dest, alt)
    // links and scroll anchors
    link: Option<(i32, String)>,
    out: Rendered,
    line_starts: Vec<usize>,
    /// Decoded pictures with their original size, and the pixels they hold.
    images: HashMap<PathBuf, Picture>,
    image_pixels: i64,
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
            self.cell.push((s.to_string(), self.cell_link.clone()));
        } else if self.in_code {
            self.code.push_str(s);
        } else {
            self.pending.push_str(s);
        }
    }

    /// Insert the pending prose; words naming an existing Markdown file become links.
    fn flush_text(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.pending);
        if self.link.is_some() {
            return self.ins(&text, &[]);
        }
        let mut at = 0;
        for (a, b) in crate::links::mention_ranges(&text) {
            if !crate::links::mention_exists(self.base, &text[a..b]) {
                continue;
            }
            if a > at { self.ins(&text[at..a], &[]); }
            self.mention(&text[a..b], &[]);
            at = b;
        }
        if at < text.len() { self.ins(&text[at..], &[]); }
    }

    /// Insert `word` as a clickable mention of a file.
    fn mention(&mut self, word: &str, extra: &[&str]) {
        let start = self.buf.end_iter().offset();
        let mut tags = extra.to_vec();
        tags.push("mention");
        self.ins(word, &tags);
        let end = self.buf.end_iter().offset();
        self.out.links.push(LinkSpan { start, end, dest: word.to_string() });
    }

    /// One table cell as Pango markup: explicit links, then mentions of existing files.
    fn cell_markup(&self, cell: &[Seg]) -> String {
        let esc = |t: &str| gtk4::glib::markup_escape_text(t).to_string();
        let a = |dest: &str, t: &str| format!("<a href=\"{}\">{}</a>", esc(dest), esc(t));
        let mut m = String::new();
        for (t, dest) in cell {
            if let Some(d) = dest {
                m.push_str(&a(d, t));
                continue;
            }
            let mut at = 0;
            for (x, y) in crate::links::mention_ranges(t) {
                if !crate::links::mention_exists(self.base, &t[x..y]) { continue; }
                m.push_str(&esc(&t[at..x]));
                m.push_str(&a(&t[x..y], &t[x..y]));
                at = y;
            }
            m.push_str(&esc(&t[at..]));
        }
        m
    }

    /// The picture at `path` with its original size, or why there is none. Failures
    /// are remembered too, so a picture named many times costs one decode.
    fn texture(&mut self, path: &Path) -> Picture {
        if let Some(t) = self.images.get(path) {
            return t.clone();
        }
        let mut pic = decode(path);
        if let Ok((tex, ..)) = &pic {
            let pixels = i64::from(tex.width()) * i64::from(tex.height());
            if self.image_pixels + pixels > MAX_IMG_PIXELS {
                pic = Err("image too large");
            } else {
                self.image_pixels += pixels;
            }
        }
        self.images.insert(path.to_path_buf(), pic.clone());
        pic
    }

    fn image(&mut self, dest: &str, alt: &str) {
        let path = self.base.map(|b| b.join(dest)).filter(|p| !dest.contains("://") && p.is_file());
        if let Some(p) = path {
            match self.texture(&p) {
                Ok((tex, w, h)) => {
                    let (w, h) = (w as f64, h as f64);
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
                Err(why) => return self.ins(&format!("[{why}: {alt}]"), &["marker"]),
            }
        }
        self.ins(&format!("[image: {alt}]"), &["marker"]);
    }

    /// A tag by name, created with `f` on first use (names carry the values).
    fn lazy_tag(&self, name: &str, f: impl FnOnce(&TextTag)) -> String {
        let table = self.buf.tag_table();
        if table.lookup(name).is_none() {
            let tag = TextTag::new(Some(name));
            f(&tag);
            table.add(&tag);
        }
        name.to_string()
    }

    /// Emit the collected code block as a panel: one paragraph per source line, so a
    /// copy gives the code back unchanged; wrapping and the gutter are layout only.
    fn finish_code(&mut self) {
        let code = std::mem::take(&mut self.code).replace("\r\n", "\n");
        let code = code.strip_suffix('\n').unwrap_or(&code).to_string();
        let info = self.code_info.take();
        let lines: Vec<&str> = code.split('\n').collect();
        let cw = self.look.cw.max(1);
        let base = (18 * self.quote.min(6) + 22 * self.lists.len().min(8) as u32) as i32;
        let digits = lines.len().to_string().len().max(2) as u32;
        let g = geom(base, digits, self.look);
        let label = info.as_deref().and_then(|i| i.split(|c: char| c.is_whitespace() || c == ',' || c == '{').next()).filter(|w| !w.is_empty()).map(str::to_string);
        let first = self.buf.end_iter().line();
        let start = self.buf.end_iter().offset();
        let top = if label.is_some() { (cw * 9) / 4 } else { cw };
        let top_tag = self.lazy_tag(&format!("cbt{top}"), |t| t.set_pixels_above_lines(top));
        let bot = cw / 2 + 2;
        let bot_tag = self.lazy_tag(&format!("cbb{bot}"), |t| t.set_pixels_below_lines(bot));
        let n = lines.len();
        for (i, l) in lines.iter().enumerate() {
            let ws = indent_cols(l) * cw;
            let margin = self.lazy_tag(&format!("cbl{}_{ws}_{cw}", g.text_x), |t| {
                // Pango's negative indent hangs: first row at the margin, wrapped rows `ws` further.
                t.set_left_margin(g.text_x);
                t.set_indent(-ws);
                t.set_right_margin(cw);
            });
            let mut tags = vec!["codeblock".to_string(), margin];
            if i == 0 { tags.push(top_tag.clone()); }
            if i + 1 == n { tags.push(bot_tag.clone()); }
            let refs: Vec<&str> = tags.iter().map(|s| s.as_str()).collect();
            let mut it = self.buf.end_iter();
            self.buf.insert_with_tags_by_name(&mut it, &format!("{l}\n"), &refs);
        }
        if let Some(lang) = info.as_deref().and_then(crate::highlight::language) {
            for (s, e, c) in crate::highlight::spans(&lang, &code) {
                let (a, b) = (self.buf.iter_at_offset(start + s), self.buf.iter_at_offset(start + e));
                self.buf.apply_tag_by_name(c.tag(), &a, &b);
            }
        }
        self.out.panels.push(Panel { first, last: first + n as i32 - 1, label, geom: g });
    }

    fn finish_table(&mut self) {
        let segs = std::mem::take(&mut self.rows);
        let rows: Vec<Vec<String>> = segs.iter().map(|r| r.iter().map(|c| c.iter().map(|(t, _)| t.as_str()).collect()).collect()).collect();
        let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut w = vec![1usize; cols];
        for r in &rows {
            for (i, c) in r.iter().enumerate() {
                w[i] = w[i].max(c.chars().count());
            }
        }
        // One long cell pads every row to its width: past the limit, leave them unaligned.
        let padded = w.iter().map(|n| n + 3).sum::<usize>().saturating_mul(rows.len() + 3);
        if padded > MAX_PADDED {
            w = vec![1; cols];
        }
        let line = |l: &str, m: &str, r: &str| -> String {
            let mut s = String::from(l);
            for (i, n) in w.iter().enumerate() {
                s.push_str(&"─".repeat(n + 2));
                s.push_str(if i + 1 == cols { r } else { m });
            }
            s.push('\n');
            s
        };
        // Markup, built like the plain text: box characters need no escaping.
        let mut out = line("┌", "┬", "┐");
        for (ri, r) in rows.iter().enumerate() {
            out.push('│');
            for (i, n) in w.iter().enumerate() {
                let c = r.get(i).map(String::as_str).unwrap_or("");
                out.push(' ');
                out.push_str(&segs[ri].get(i).map(|s| self.cell_markup(s)).unwrap_or_default());
                out.push_str(&" ".repeat(n.saturating_sub(c.chars().count()) + 1));
                out.push('│');
            }
            out.push('\n');
            if ri == 0 && rows.len() > 1 {
                out.push_str(&line("├", "┼", "┤"));
            }
        }
        out.push_str(&line("└", "┴", "┘"));
        // One anchored widget per table, so a wide table scrolls sideways by itself.
        let base = (18 * self.quote.min(6) + 22 * self.lists.len().min(8) as u32) as i32;
        if self.out.tables.len() >= MAX_TABLES {
            let plain = gtk4::pango::parse_markup(&out, '\0').map_or_else(|_| String::new(), |m| m.1.to_string());
            self.ins(&plain, &["table"]);
            self.ins("\n", &[]);
            return;
        }
        let (sw, label) = crate::readview::table_widget(out.trim_end_matches('\n'), self.view);
        self.out.table_labels.push(label);
        let w = self.view.visible_rect().width() - base;
        if w > 40 {
            sw.set_size_request(w, -1);
        }
        let tags = self.tags(&["table"]);
        let refs: Vec<&str> = tags.iter().map(|s| s.as_str()).collect();
        let mut it = self.buf.end_iter();
        let anchor = self.buf.create_child_anchor(&mut it);
        let (a, b) = (self.buf.iter_at_offset(self.buf.end_iter().offset() - 1), self.buf.end_iter());
        for t in &refs {
            self.buf.apply_tag_by_name(t, &a, &b);
        }
        self.view.add_child_at_anchor(&sw, &anchor);
        self.out.tables.push((sw, base));
        self.ins("\n", &[]);
        self.ins("\n", &[]);
    }
}

pub fn render(buf: &TextBuffer, view: &TextView, src: &str, base: Option<&Path>, look: CodeLook) -> Rendered {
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
        code: String::new(), code_info: None, look,
        in_table: false, rows: vec![], row: vec![], cell: vec![], cell_link: None, pending: String::new(), image: None,
        link: None, out: Rendered::default(), line_starts, images: HashMap::new(), image_pixels: 0,
    };
    for (ev, range) in Parser::new_ext(src, opts).into_offset_iter() {
        if !matches!(ev, Event::Text(_) | Event::SoftBreak | Event::HardBreak) {
            c.flush_text();
        }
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
                    c.code.clear();
                    c.code_info = match kind {
                        CodeBlockKind::Fenced(l) if !l.trim().is_empty() => Some(l.to_string()),
                        _ => None,
                    };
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
                Tag::Link { dest_url, .. } if c.in_table => c.cell_link = Some(dest_url.to_string()),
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
                TagEnd::CodeBlock => { c.in_code = false; c.finish_code(); c.anchor_end(range.end); c.ins("\n", &[]); }
                TagEnd::List(_) => { c.lists.pop(); if c.lists.is_empty() { c.ensure_newline(); } }
                TagEnd::Item => { c.ensure_newline(); c.anchor_end(range.end); }
                TagEnd::Link if c.in_table => c.cell_link = None,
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
                if c.in_table { c.cell.push((s.to_string(), c.cell_link.clone())); }
                else if let Some((_, a)) = &mut c.image { a.push_str(&s); }
                else if c.link.is_none() && crate::links::is_markdown(Path::new(s.trim())) && crate::links::mention_exists(c.base, s.trim()) {
                    c.mention(&s, &["code"]);
                }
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
    c.flush_text();
    c.out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Run from `gtk_suite`: a small file must not cost unbounded memory.
    pub(crate) fn limits_flow() {
        let d = std::env::temp_dir().join(format!("ghostmd-limits-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let svg = |n: &str, w: u32, h: u32| std::fs::write(d.join(n),
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><rect width=\"9\" height=\"9\"/></svg>")).unwrap();
        svg("huge.svg", 9000, 9000);
        svg("wide.svg", 3000, 200);
        let buf = gtk4::TextBuffer::new(None);
        install_tags(&buf, &Theme::dark());
        let view: TextView = crate::readview::ReadView::new(&buf).upcast();
        let draw = |src: &str| render(&buf, &view, src, Some(&d), CodeLook::default());
        let text = || buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();

        // a header is enough to refuse a picture; no decoder sees it
        let png = [b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".as_slice(), &30_000u32.to_be_bytes(), &30_000u32.to_be_bytes()].concat();
        assert_eq!(header_size(&png), Some((30_000, 30_000)));
        std::fs::write(d.join("bomb.png"), &png).unwrap();
        draw("![bomb](bomb.png)\n");
        assert!(text().contains("[image too large: bomb]"), "{}", text());
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0x12, 0x34, 0x56, 0x78, 1, 0, 0, 0];
        assert_eq!(header_size(&jpeg), Some((0x5678, 0x1234)));
        assert_eq!(header_size(b"GIF89a\x01\x02\x03\x04"), Some((0x0201, 0x0403)));
        assert_eq!(header_size(b"not a picture"), None);
        // TIFF (either byte order), AVIF/HEIF, and a JPEG with stray bytes before a marker
        let tiff = |w: u32, h: u32| {
            let mut t = b"II*\0\x08\0\0\0\x02\0".to_vec();
            for (tag, v) in [(256u16, w), (257, h)] {
                t.extend([tag.to_le_bytes().as_slice(), &4u16.to_le_bytes(), &1u32.to_le_bytes(), &v.to_le_bytes()].concat());
            }
            t
        };
        assert_eq!(header_size(&tiff(25_000, 24_000)), Some((25_000, 24_000)));
        assert_eq!(header_size(b"MM\0*\0\0\0\x08\0\x02\x01\0\0\x03\0\0\0\x01\x01\x02\0\0\x01\x01\0\x03\0\0\0\x01\x03\x04\0\0"), Some((0x0102, 0x0304)));
        let avif = [b"\0\0\0\x1cftypavif....ispe\0\0\0\0".as_slice(), &9000u32.to_be_bytes(), &8000u32.to_be_bytes()].concat();
        assert_eq!(header_size(&avif), Some((9000, 8000)));
        let stray = [0xff, 0xd8, 0, 0, 0xff, 0xc0, 0, 11, 8, 0x12, 0x34, 0x56, 0x78, 1, 0, 0, 0];
        assert_eq!(header_size(&stray), Some((0x5678, 0x1234)));
        std::fs::write(d.join("bomb.tif"), tiff(25_000, 25_000)).unwrap();
        draw("![t](bomb.tif)\n");
        assert!(text().contains("[image too large: t]"), "{}", text());

        draw("![big](huge.svg)\n");
        assert!(text().contains("[image too large: big]"), "{}", text());

        // a large picture is decoded no bigger than it is shown, and once per file
        draw("![a](wide.svg)\n\n![b](wide.svg)\n");
        let pics: Vec<gtk4::gdk::Paintable> = [0, 2].iter().map(|&l| {
            let anchor = buf.iter_at_line(l).unwrap().child_anchor().unwrap();
            anchor.widgets()[0].clone().downcast::<gtk4::Picture>().unwrap().paintable().unwrap()
        }).collect();
        assert!(pics[0].intrinsic_width() <= 1440, "{}", pics[0].intrinsic_width());
        assert_eq!(pics[0], pics[1]);

        // one long cell must not pad every row to its width
        let out = draw(&format!("|a|\n|-|\n|{}|\n{}", "x".repeat(20_000), "|b|\n".repeat(500)));
        let n = out.table_labels[0].text().len();
        assert!(n < 200_000, "{n}");

        // past a few hundred tables the rest are plain text, not widgets
        let out = draw(&"|h|\n|-|\n|cell|\n\n".repeat(600));
        assert!(out.tables.len() <= 500, "{}", out.tables.len());
        assert!(text().contains("cell"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn geometry_and_indent() {
        let g = geom(0, 2, CodeLook { cw: 8, numbers: false });
        assert_eq!(g, Geom { base: 0, num_right: 8, wrap_x: 8, text_x: 24 });
        let g = geom(22, 3, CodeLook { cw: 8, numbers: true });
        assert_eq!((g.num_right, g.wrap_x, g.text_x), (22 + 8 + 24, 22 + 8 + 24 + 8, 22 + 8 + 24 + 8 + 16));
        assert_eq!(indent_cols("    x"), 4);
        assert_eq!(indent_cols("\tx"), 8);
        assert_eq!(indent_cols("  \tx"), 8);
        assert_eq!(indent_cols("x  "), 0);
        assert_eq!(indent_cols(&" ".repeat(100)), 64);
    }
}
