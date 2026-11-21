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

## 7. Build results (21 Nov 2026)

### Step 0: comparison with existing tools (no web browsing; from section 2 research and local checks)
Local check: `inlyne` and `writ` are not installed and `apt-cache policy` shows no apt package for either, so neither was run. Nothing below about their speed or look is measured.

| | Inlyne | writ | ghostmd (this build) |
|---|---|---|---|
| Kind | GPU viewer (wgpu), CLI | GPU editor (winit, wgpu, Vello), young | GTK4 viewer + editor |
| Edit | no | yes | yes (GtkSourceView) |
| View rendered | yes | live inline | yes, separate read view |
| Needs GPU | yes (wgpu) | yes (Vulkan on Mesa) | no (cairo) |
| Start time / look | not measured | not measured | see below |

Conclusion: neither combines viewer and editor with low-footprint no-GPU rendering, and both would need a GPU stack this laptop lacks (per owner). Path B (build from scratch, with GTK instead of winit/wgpu per D-001) stands. Licences of both were not checked; irrelevant while no code is copied.

### Resolved versions
gtk4 0.11.5 (feature v4_10), sourceview5 0.11.3, pulldown-cmark 0.13.6, rustc/cargo 1.93.1. Builds cleanly with no warnings. Release binary 1.25 MB (unstripped). Research item 1 answered: yes, they build on 1.93.1.

### Startup (target under 300 ms): NOT CONFIRMED
Method: `--measure` prints ms from `main` entry to window map and to the first frame-clock after-paint, then quits; `hyperfine -N --warmup 3 --runs 20 './target/release/ghostmd --measure'` for wall time. Warm page cache only.
Problem: the machine was heavily contended throughout (other jobs: pytest, docker health checks; load average 10 to 20 on 4 cores). Control: `python3 -c pass` took 180 to 670 ms here (normally tens of ms), so wall times are inflated several times over and say little about the app.
Raw numbers, empty window, cairo, load about 15: hyperfine mean 1.29 s (min 0.72 s); in-process map 290 to 600 ms, first paint 950 to 1270 ms. Later, load 10 to 15: empty window mean 0.92 s (min 0.59 s); with 1,199-line file mean 1.7 s (min 0.79 s). ngl: mean 0.98 to 2.4 s. User CPU per run was 0.34 to 0.62 s under contention. Not usable as a verdict. Re-run on a quiet machine and compare with `python3 -c pass`.

### Idle CPU and memory (1,199-line generated file, after load settled)
Method: `/proc/PID/stat` utime+stime over 20 to 30 s windows, `/proc/PID/status`.

| Renderer | RSS | RssAnon | RssFile | Idle CPU |
|---|---|---|---|---|
| cairo, read | 64 MB | 14 MB | 44 MB | 0 ticks in 3 x 20 s (about 0%); 0.43% in the first window after launch |
| cairo, edit | 64 MB | 14 MB | 44 MB | 0, 0, then 17 ticks in 20 s (0.85%); with default blinking cursor 0.86% to 1.1% |
| ngl, read | 181 MB | 80 MB | 102 MB | 2.4% |

RSS 64 MB is under the 120 MB target. PSS and GPU memory not measured (smem not installed). Noise is high under load.

### Not verified by hand
Key bindings and dialogs (Ctrl+O/S/E/Q, unsaved prompt, conflict dialog) were not driven interactively; save/conflict logic is covered by `cargo test` (unit tests plus a GTK pane test: edit, save, CRLF kept, external change refused). IME, clipboard, undo/redo feel, scroll smoothness, 125% scaling, and X11 were not tested. The look was checked only from offscreen PNG renders (`GHOSTMD_SHOT=path ghostmd --measure file.md`).

## 8. Session 2 measurements

### Long document (M2), 5,004-line file (715 sections of heading, paragraph with link/bold/code, two bullets)
Release build, cairo. Load average 4.7 to 5.7 on 4 cores at the time (the machine was shared); numbers are inflated by that.
Reading mode render (`GHOSTMD_TIMING=1`): 133 to 140 ms for 2,861 buffer lines (three runs). `--measure` window map / first paint: 5k file read mode 430-590 ms / 650-870 ms; tiny file 313 ms / 517 ms; 5k file edit mode 538 ms / 686 ms. So the 5,000-line file adds roughly 150 to 200 ms; the window opens and paints, no freeze. Method: `./target/release/ghostmd --measure file.md`.

### Watcher (M3)
`pane::tests::watcher_roundtrip`: external write to first buffer reload through the real notify thread, async channel and GTK main loop: 179 ms (debug build, load about 3.7). Debounce 150 ms. Requirement was under 1 s.
Scroll mapping test (`pane::tests::scroll_mapping`, real window, 4,900-line file): read-mode scroll to source line 3000 settled exactly after about 1.0 to 1.1 s (the lazy layout validation, debug build); toggling to edit mode and back, and reload, kept the top line exactly (within 0 lines in all three runs).

### Themes and config (M7)
Tests: `snapshot_tests::theme_snapshots` checks the computed text colour of the read view and, when the compositor delivers frames, offscreen pixels of the real window (`shot::save_png`: text background and status-line background) in read and edit mode for both themes. It then rewrites the config file and times until the new theme is applied: 247 to 259 ms in six runs (debug build, load average about 2; includes the 200 ms debounce). Also checked: colour override, invalid config (message plus defaults), deleted config (default rewritten), first run (file created). All 4 pixel checks ran in all six runs. Caveat: an earlier version relied on pixels only and failed intermittently with "no node" (the window gets no frames when it is occluded or the desktop is idle), so pixel checks are now skipped with a message in that case, while the colour check still runs. PNGs go to `GHOSTMD_SNAP_DIR` if set; both themes were also looked at by eye in read and edit mode.

## 9. Release measurements (M8, 22 Nov 2026)
Release build with lto, codegen-units 1, strip: binary 1,422,200 bytes (1.36 MiB). Method as in section 7.
RSS after 40 s, cairo, load average 1.5 to 2.7: 1,199-line file read mode 64.0 MB (RssAnon 14.0 MB); edit mode 65.0 MB (14.5 MB); 5,004-line file read 66.4 MB (16.3 MB); edit 67.6 MB (16.8 MB). Idle CPU over 20 s after 20 s of settling: 0 ticks in all four cases. (Measuring too early, at 6 to 26 s, showed up to 10% CPU: the scroll-settling timer of D-019; it now does not run when the target line is 0 and ends after at most 12 s.)
Startup, `hyperfine -N --warmup 3 --runs 15 'ghostmd --measure doc1200.md'` (window map plus first paint, then quit), load about 2.3: mean 533 ms, min 438 ms, max 759 ms. Control `python3 -c pass` on the same machine: mean 142 ms. The 300 ms target is NOT met on this machine under this load; GTK4 initialisation dominates (user CPU 443 ms). Not measured on an idle machine.
Targets: RSS under 120 MB met; binary under 15 MB met; idle CPU under 1% met; start under 300 ms not met.
