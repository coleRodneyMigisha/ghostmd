# ghostmd — Research Log

Date of research: 2026-11-18. **[V]** = verified directly on this machine or on a cited source. **[A]** = assumption or estimate. No benchmark in this file is a measurement of ghostmd; none has been run.

## 1. Machine inspection [V]

Ubuntu 26.04.1 LTS, kernel 7.0.0-43, Wayland, 4 cores, 7 GB RAM (about 2.5 GB available when checked), `/` 94% used (14 GB free). Installed: gcc 15.2.0, pkg-config 2.5.1, git 2.53, Python 3.14.4, Node 24, system SQLite 3.46.1 (Python's `fts5` virtual table creation succeeded). Not installed: rustc, cargo, meson, sqlite3 CLI, any GTK `-dev` package. Runtime libraries installed: libgtk-4-1 4.22.4, libadwaita-1-0 1.9.1, libgtksourceview-5-0 5.18.0. gnome-shell RSS was about 120 MB at check time, indicating the desktop already loads GTK-family libraries. JetBrains Mono files are in `~/Code/JetBrainsMono-2.304` and not installed as a system font.

apt candidates (`apt-cache policy`, no install performed): libgtk-4-dev 4.22.4, libgtksourceview-5-dev 5.18.0, libadwaita-1-dev 1.9.1, libwebkitgtk-6.0-dev 2.52.6, rustc and cargo 1.93.1, rustup 1.27.1, python3-gi 3.56.2, gir1.2-gtksource-5 5.18.0, libmd4c-dev 0.5.2, libcmark-gfm-dev 0.29.0. No candidate was reported for libvte-2-91-gtk4-dev.

## 2. Architecture options compared

| | A: Rust + GTK4 + GtkSourceView (recommended) | B: Rust + winit/iced + cosmic-text (+ optional wgpu) | C: Python + PyGObject GTK4 | D: Tauri / WebKitGTK |
|---|---|---|---|---|
| Editor | Mature: undo, selection, clipboard, IME, a11y from the component | cosmic-text `Editor` has cursor, selection, undo (via cosmic_undo_2) [V]; IME/a11y gaps in the ecosystem [V for one downstream project, unconfirmed for iced] | Same as A | Browser textarea or CodeMirror; strong editing, heavy |
| Rendering | GSK; Cairo software renderer available [V] | Own: CPU path possible, GPU path tempting | Same as A | Browser engine |
| RAM | Moderate; GTK libs shared with desktop [A] | Potentially lowest if CPU-only [A] | A plus interpreter [A] | Highest [A] |
| Startup | Unknown; measure (Spike A) | Potentially fast [A] | Slower than A [A] | Slowest [A] |
| Splits | `GtkPaned` tree | Build ourselves | Same as A | CSS/JS or build |
| Dev complexity | Low–medium | High | Lowest | Medium, two stacks |
| Linux fit | Native on Ubuntu/GNOME, Wayland and X11 | Good but own input/IME/clipboard handling | Same as A | Fine |
| Maintainability | Good; stable toolkit | Risky: many fast-moving crates | Moderate | Dependency churn |

**Result:** A. B is the best fit only if GTK fails the resource targets and we accept weeks of editor work.

## 3. Findings by topic

### GTK4 rendering without a GPU
- GSK_RENDERER accepts `broadway`, `cairo`, `opengl/gl`, `ngl`, `vulkan` per help output reported in search results [V, search summary].
- Cairo is the renderer that needs no GPU. Mesa llvmpipe GL can be problematic on low-power CPUs (maintainer comment) [V, anecdotal]. The old `gl` renderer is deprecated/removed [V, search summary]. Vulkan reported laggy on old hardware [anecdotal].
- No authoritative cairo-vs-ngl benchmark was found. **Spike A on this laptop is required.** Sources: GTK blog "New renderers for GTK" (https://blog.gtk.org/2024/01/28/new-renderers-for-gtk/), GNOME GitLab issue 4900 and issue 1339, GNOME Discourse threads.

### Rust bindings
- `sourceview5` crate: 0.11.0 listed as latest, released 2026-02-21, MIT, depends on `sourceview5-sys` 0.11 [V via ecosyste.ms/docs.rs, not confirmed on crates.io]. The matching `gtk4` crate version must be chosen by `cargo add` on the day; the compatible pair is not verified. Minimum rustc version for the pair is not verified (risk R7).

### Markdown parsing
- `pulldown-cmark`: MIT; 0.13.x current (0.13.4 on docs.rs; ecosyste.ms listed 0.13.1) [V, sources disagree on minor]. Alternatives available via apt: md4c (C, fast, SAX), cmark-gfm. Not needed.

### Text editing component
- cosmic-text editor: undo/redo via cosmic_undo_2, edit-action grouping; iced's editor wraps `cosmic_text::Editor` [V]. Accessibility is flagged experimental in libcosmic [V]. IME status of iced was not confirmed.
- GtkSourceView 5.18.0 is already installed [V]; it is a `GtkTextView` subclass, so standard GTK IME, clipboard and a11y apply [A from GTK design, to be checked with a quick manual test].

### Reading view
- Using `GtkTextView` tags is the lightest path. Tables and images need anchored child widgets or aligned monospace text; this is the main unknown (R1).
- WebKitGTK would render everything but is a browser engine [A: heavy, not measured].

### Terminal navigator
| Criterion | Command interpreter | Embedded terminal (VTE + shell) |
|---|---|---|
| RAM / CPU | Negligible [A] | A pty, a shell process, terminal buffer and renderer [A] |
| Startup | Instant [A] | Spawns a shell [A] |
| Complexity | Small parser and output formatter | Dependency on VTE GTK4; availability on this Ubuntu unverified |
| Security | No subprocesses; commands limited to read-only listing/search | Arbitrary command execution |
| Integration | Direct calls to the index and workspace | Needs escape-sequence or file-path scraping to open files |
**Conclusion:** interpreter (matches your preference).

### Indexing
- FTS5 is compiled into the system SQLite 3.46.1 [V]. Whether SQLite beats walk-plus-scan is **not measured**. Plan: count `.md`/`.markdown` files under `~/Documents`, `~/Desktop`, `~/Code` and time a plain scan first (do Saturday afternoon only if ahead of schedule, otherwise at M5).
- Crates (existence only, versions unchecked): `ignore` (gitignore-aware walking), `notify` (inotify), `rusqlite`. Licenses of `notify` and `rusqlite` were not confirmed in this session; check before adding. Both are expected to be permissive [A].

### Atomic saving
- Standard pattern: write temp file in same directory, fsync, rename. Applies on ext4 [A]. Edge cases: symlinks, permissions, files on other filesystems; see D-012.

## 4. Measurement methodology (to be used; no results yet)

Hardware: this laptop (4 cores, 7 GB, no dedicated GPU [per user]). Close heavy apps before measuring; record `free -m` before each run. Use a generated 1,000-line Markdown document and a real long document. For each metric record command, number of runs, median and range.
- Cold start: timestamp at `main` to first mapped frame; 10 runs; define "cold" (page cache dropped needs root, so otherwise "warm cache" and say so).
- Idle CPU: 60 s idle, `pidstat` or `top` batch mode.
- RAM: `/proc/PID/status` VmRSS, RssAnon, RssFile; plus `smem` PSS if installed. Application RAM only. GPU memory is not measured (no dedicated GPU; integrated GPU memory is shared system RAM and would appear in system totals, not necessarily in RSS [A]).
- Scroll: frame-clock deltas while scrolling programmatically at constant speed.
- Index: time to scan, UI frame deltas during scan.

Targets table from the brief stays "unverified" until these runs exist.

## 5. Open research items
1. Do `gtk4` and `sourceview5` crate versions build on rustc 1.93.1?
2. Cold start and idle numbers for cairo vs ngl (Spike A).
3. Table and image approach in `GtkTextView` (Spike B).
4. Does GtkSourceView work acceptably in read-only mode with tags for reading mode, or is a plain `GtkTextView` better?
5. Count of Markdown files across candidate roots; index scan timing.
6. Licenses of `notify`, `rusqlite`, `ignore`, `directories`.

## 6. Sources
- https://docs.rs/crate/sourceview5-sys/latest
- https://packages.ecosyste.ms/registries/crates.io/packages/sourceview5
- https://docs.rs/crate/sourceview5/0.11.0/source/Cargo.toml
- https://blog.gtk.org/2024/01/28/new-renderers-for-gtk/
- https://gitlab.gnome.org/GNOME/gtk/-/issues/4900
- https://gitlab.gnome.org/GNOME/gtk/issues/1339
- https://docs.rs/crate/pulldown-cmark/0.13.4/source/Cargo.toml
- https://docs.iced.rs/src/iced_graphics/text/editor.rs.html
- https://rust-digger.code-maven.com/src/egui_cosmic_text-0.2.0/README.md
- Local: `apt-cache policy`, `pkg-config`, `/proc`, Python `sqlite3`.

Note: search-result summaries were used for most web claims; pages were not individually fetched. Treat version numbers as indicative.
