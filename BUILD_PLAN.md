# ghostmd — Build Plan

Status: **first increment built 21 Nov 2026; M2, M3, M7, M8 done 22 Nov; M4 (split panes) done 22 Nov 2026, with one running instance (D-035, D-036). M5 and M6 left out for now (D-037).** Last updated 2026-11-18 (build day: Saturday 2026-11-21).

Legend: **[V]** verified on this machine or from a source listed in RESEARCH.md; **[A]** assumption, to be tested.

## 1. Recommended architecture (summary)

**Rust + GTK4 + GtkSourceView 5 (via gtk4-rs / `sourceview5` crate), with `pulldown-cmark` for parsing, GTK's Cairo software renderer as the safe default, and SQLite (FTS5) for the index only when M5 starts.**

- Editing uses `GtkSourceView`, a mature component. It supplies cursor movement, selection, clipboard, undo/redo, IME, Unicode, wrapping and accessibility for free. We write none of that.
- Reading mode is a read-only `GtkTextView` whose buffer is built from `pulldown-cmark` events and styled with text tags (headings, lists, quotes, code, rules). Tables and images are the hard parts (see risks).
- Split panes are a tree of `GtkPaned` widgets; each leaf is a "pane" object owning its own document view, scroll position and mode.
- The terminal-style navigator is a small internal command interpreter (Option 1), not a shell.
- No GPU framework. See DECISIONS.md D-001 to D-008 for reasons and the rejected alternatives.

## 2. Environment facts (checked 2026-11-18)

| Item | State |
|---|---|
| OS | Ubuntu 26.04.1 LTS, Wayland session [V] |
| CPU / RAM | 4 cores, 7 GB total, ~2.5 GB available at check time [V] |
| Disk | `/` is 94% full, 14 GB free. Rust toolchain + build cache needs roughly 2–4 GB [A] |
| Installed | gcc 15.2, pkg-config, git, python 3.14, node 24, SQLite lib (FTS5 works via Python) [V] |
| GTK runtime libs | libgtk-4-1 4.22.4, libadwaita 1.9.1, libgtksourceview-5-0 5.18.0 already installed [V] |
| Missing | rustc, cargo, `-dev` packages for GTK4 / GtkSourceView (pkg-config finds none) [V] |
| apt candidates | libgtk-4-dev 4.22.4, libgtksourceview-5-dev 5.18.0, libadwaita-1-dev 1.9.1, rustc/cargo 1.93.1, rustup 1.27.1 [V] |
| Font | JetBrains Mono files exist at `~/Code/JetBrainsMono-2.304/fonts` but are not installed system-wide [V] |

## 3. Decision classes

**Settled by research (will proceed unless you object):** GTK4+GtkSourceView over custom rendering; pulldown-cmark; command interpreter over embedded terminal; Cairo renderer as the safe fallback; atomic save via temp file + rename.

**Needs a prototype (Saturday, timeboxed):** reading-view rendering of tables/images in `GtkTextView`; cairo vs ngl renderer on this laptop; whether `GtkSourceView` can double as the read view; startup time and RAM baseline.

**Needs your approval:** see section 8.

## 4. Saturday scope

Goal: a working first increment, **M0 (short) + M1 + the start of M2**. Realistic exit state:

> A window opens in a dark, monospace theme, shows a Markdown file passed on the command line (or chosen with Ctrl+O) in reading mode, toggles to editing mode with a key, saves safely, and has a status line showing path and unsaved state. Measured baseline numbers recorded.

Not on Saturday: splits (M4), indexing (M5), navigator (M6), config (M7), packaging (M8). Design the code so they fit (a `Pane` type from day one), but do not build them.

### Task sequence

| # | Task | Output | Depends on | Effort |
|---|---|---|---|---|
| 0 | Install dependencies (section 5) and confirm `cargo` + `pkg-config gtk4` work | Toolchain ready | — | 20–40 min (download bound) |
| 1 | `cargo new`, add crates, empty GTK4 window with custom CSS dark theme | Window opens | 0 | 30 min |
| 2 | **Spike A:** measure cold start and idle RSS/CPU of the empty window under `GSK_RENDERER=cairo` vs `ngl` | Numbers in RESEARCH.md | 1 | 30 min |
| 3 | Pane/Document model: `Document { path, mode, mtime, dirty }`, `Pane` owning a view; single pane only | Structure that splits can extend | 1 | 45 min |
| 4 | Edit mode: `GtkSourceView` + Markdown language highlighting, monospace font, wrap, load file as UTF-8 | Can edit a file | 3 | 45 min |
| 5 | Safe save: temp file in same dir + fsync + rename; compare mtime/size before write; refuse and prompt on external change | Ctrl+S works safely | 4 | 60 min |
| 6 | Keyboard layer: Ctrl+O open, Ctrl+S save, Ctrl+E toggle read/edit, Ctrl+Q quit with unsaved guard | Keys work | 4–5 | 45 min |
| 7 | Status line: path, mode, dirty marker, line:col | Visible state | 4 | 30 min |
| 8 | Reading mode v0: `pulldown-cmark` → tagged `GtkTextView` for headings, paragraphs, emphasis, code, lists, quotes, rules | Rendered view | 3 | 90 min |
| 9 | **Spike B:** how to show tables and images in the read view (see risk R1); pick approach, record in DECISIONS.md | Decision D-009 | 8 | 45 min |
| 10 | Measure RAM with a generated 1,000-line document, record real numbers | RESEARCH.md measurements | 8 | 30 min |
| 11 | Commit locally (no push) | Clean history | all | 10 min |

Total ≈ 8–9 hours if nothing goes wrong. Tasks 8–10 are the first to drop if time runs short; tasks 0–7 are the core.

## 5. Dependencies and install commands

Run before Saturday if possible (needs sudo, ~1 GB download; **not run yet**):

```bash
sudo apt update
sudo apt install -y libgtk-4-dev libgtksourceview-5-dev libadwaita-1-dev \
    libsqlite3-dev pkg-config build-essential
# Rust: choose ONE (see decision D-010)
sudo apt install -y rustc cargo          # 1.93.1 from Ubuntu, simplest
# or: sudo apt install -y rustup && rustup default stable
```

Optional later: `sudo apt install -y heaptrack` or use `/usr/bin/time -v` and `smem` for memory measurement.

Rust crates (versions to confirm with `cargo add` on the day; the crate list is verified to exist, versions are not pinned): `gtk4`, `sourceview5` (0.11.0 reported latest [V, unconfirmed on crates.io]), `pulldown-cmark` (0.13.x, MIT [V]), later `rusqlite` (feature `bundled` optional), `notify`, `ignore`, `serde` + `toml`, `directories`.

All of these are free and open source.

## 6. Build, run, validate

```bash
cd ~/Code/ghostmd
cargo build --release
GSK_RENDERER=cairo ./target/release/ghostmd sample.md     # software renderer
GSK_RENDERER=ngl   ./target/release/ghostmd sample.md     # for comparison
```

Measurement recipes (also in SATURDAY_CHECKLIST.md):

- **Startup:** time from process spawn to first frame. Log `Instant::now()` at `main` entry and in the first `map`/`present` callback; also wall-clock with `hyperfine` if installed. Report median of 10 cold-ish runs and say how "cold" was achieved.
- **Idle CPU:** let the app sit 60 s, sample with `pidstat -p PID 5 12` or `top -b -n 12 -d 5 -p PID`.
- **RAM:** `grep -E 'VmRSS|RssAnon|RssFile' /proc/PID/status` after loading the document; record RSS and PSS (`smem -P ghostmd`). RSS includes shared GTK libraries, so also record RssAnon. State both. GPU memory is not counted by these.
- **Scroll:** subjective at first, then frame timing via `GDK_DEBUG=frames` or a frame-clock callback logging deltas.

Validation per task: open a file, edit, save, change the file externally from another terminal, confirm the app refuses to overwrite silently; confirm `git status`/mtime of unopened files is untouched.

## 7. Milestones after Saturday (revised order)

Order changed from the brief: **M5 and M6 shift after M4** as written, but the Pane abstraction is built in Saturday's task 3 so M4 is cheap.

| Milestone | Notes | Rough effort |
|---|---|---|
| M2 finish | Tables, images, links, nested lists, long-doc check | 1 session |
| M3 finish | External-change watcher (`notify`), reload prompt, deleted/moved file handling | 1 session |
| M4 splits | **Done 22 Nov 2026.** Recursive `GtkPaned` tree, Ghostty keys (Ctrl+Alt+arrows focus), close guards, shared documents, 9 panes per window (D-035) | 1 session |
| M5 index | **Left out (D-037).** Walker with ignore list, background thread, mtime/size incremental; decide SQLite vs flat file with a measurement | 1–2 sessions |
| M6 navigator | **Left out (D-037).** Command parser + output renderer, 8 commands, restricted to read-only filesystem ops | 1 session |
| M7 | TOML config, theme, font, panel toggles | 1 session |
| M8 | Release build, measurements, `.deb` or install script, usage doc | 1 session |

## 8. Decisions that need you

1. **Rust vs a simpler language.** Recommendation: Rust. It costs a longer first compile and a 2–4 GB toolchain on a nearly full disk. Python+PyGObject would be faster to start but uses more RAM and startup time and could not meet the 300 ms target as easily. Confirm Rust.
2. **Rust source: apt (1.93.1) or rustup?** Recommendation: apt for simplicity unless a crate needs newer.
3. **Run the `sudo apt install` commands** (or let me run them Saturday).
4. **Disk space.** 14 GB free is enough, but confirm you are happy to put `target/` (~1–3 GB) there.
5. **Font.** Install JetBrains Mono system-wide from `~/Code/JetBrainsMono-2.304` (user-level, `~/.local/share/fonts`) or depend on system monospace fallback?
6. **Scope of Saturday**: accept M0+M1+start of M2, or do you want the editor and splits earlier at the cost of reading quality?
7. **Reading mode behaviour:** separate rendered view (recommended) vs a single live-styled editor view. Single view is simpler but is "styled source", not rendered Markdown.
8. **Project name and license** for the repo (MIT/GPL?) — not decided.

## 9. Risks

| ID | Risk | Likelihood | Mitigation |
|---|---|---|---|
| R1 | `GtkTextView` handles tables and images poorly (tables need a grid; images need child anchors) | High | Spike B on Saturday. Options: monospace-aligned text tables; `GtkTextChildAnchor` with a `GtkGrid`; images as `GtkPicture` anchors scaled to width |
| R2 | Rendered read view and edit view feel like two apps | Medium | Same font, same width, shared scroll fraction mapping by source line |
| R3 | Scroll position restoration across modes is approximate | Medium | Map via source line numbers kept on tags/marks; "where practical" per the brief |
| R4 | Startup under 300 ms is not met by GTK4 on this machine | Medium | Measure first (task 2); GTK4 init alone may exceed it. Report honestly, do not tune blindly |
| R5 | Idle CPU 1% / RAM 120 MB unattainable because shared GTK libs inflate RSS | Medium | Report RssAnon and PSS as well as RSS; define the metric in advance |
| R6 | Disk fills during build | Low–Medium | Set `CARGO_TARGET_DIR` on a roomier path if needed; `cargo clean` between experiments |
| R7 | gtk4-rs crate versions need a newer rustc than 1.93.1 | Low | Switch to rustup |
| R8 | Wayland-specific behaviour (clipboard, window sizing) differs from X11 | Low | Develop on Wayland; test XWayland with `GDK_BACKEND=x11` if time permits |
| R9 | Scope creep into rendering engine or shell | Medium | Section 7 of the brief; DECISIONS.md locks scope |

## 10. Done criteria for Saturday

- Items 0–7 of the task table work, verified by hand.
- Baseline numbers from tasks 2 and 10 are written into RESEARCH.md with method and hardware.
- DECISIONS.md updated with outcomes of Spikes A and B.
- Everything committed locally. Nothing pushed.
