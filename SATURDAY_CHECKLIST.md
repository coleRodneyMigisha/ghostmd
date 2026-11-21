# Saturday 2026-11-21 — Checklist

Target: M0 (short) + M1 + start of M2. Details in `BUILD_PLAN.md`.

## Before Saturday (Thursday/Friday)
- [ ] Answer the open decisions in `BUILD_PLAN.md` section 8 (Rust confirmed? apt vs rustup? font? license?).
- [ ] Free disk space if possible (`/` is 94% full, 14 GB free at last check).
- [ ] Run installs (needs sudo):
  ```bash
  sudo apt update
  sudo apt install -y libgtk-4-dev libgtksourceview-5-dev libadwaita-1-dev \
      libsqlite3-dev pkg-config build-essential rustc cargo
  ```
- [ ] Verify: `cargo --version`, `pkg-config --modversion gtk4 gtksourceview-5`.
- [ ] Optional: `sudo apt install -y hyperfine smem sysstat` for measurements.
- [ ] Optional: install JetBrains Mono for the user: copy TTFs from `~/Code/JetBrainsMono-2.304/fonts` to `~/.local/share/fonts/` and run `fc-cache -f`.

## Session
1. [ ] Start: `cd ~/Code/ghostmd && git init` (local only, no remote).
2. [ ] `cargo new --bin app` or init in place; `cargo add gtk4 sourceview5 pulldown-cmark`. Note resolved versions in RESEARCH.md. If build fails on rustc version, switch to rustup (D-010).
3. [ ] Empty dark window with CSS. Commit.
4. [ ] **Spike A:** startup, idle CPU, RSS (RssAnon too) under `GSK_RENDERER=cairo` and `ngl`. Record in RESEARCH.md. Choose renderer (D-004).
5. [ ] `Document` and `Pane` types; single pane.
6. [ ] Edit mode with GtkSourceView, Markdown highlighting, monospace font. Test Unicode and IME by hand, clipboard, undo/redo.
7. [ ] Safe save: temp file + fsync + rename; external-change check. Test by modifying the file from another terminal mid-edit.
8. [ ] Keys: Ctrl+O, Ctrl+S, Ctrl+E (toggle), Ctrl+Q with unsaved guard.
9. [ ] Status line: path, mode, dirty marker, line:col.
10. [ ] Reading mode v0 via pulldown-cmark into tagged text view.
11. [ ] **Spike B:** tables and images; record D-009.
12. [ ] Generate a 1,000-line document; measure RAM; record real numbers.
13. [ ] Commit locally. Update `BUILD_PLAN.md` and `DECISIONS.md` with outcomes.

## Cut order if time runs short
Drop 12, then 11, then 10. Items 1–9 are the core.

## Validation checklist
- [ ] Edit and save a file; content identical apart from edits (diff it).
- [ ] External modification is detected; no silent overwrite.
- [ ] Unsaved quit prompts.
- [ ] Opening a file does not change its mtime.
- [ ] Non-UTF-8 file does not get corrupted.
- [ ] Numbers recorded with method; nothing claimed without a run.

## Rules
No push to any remote. Do not overwrite existing files outside `~/Code/ghostmd`. No scope additions without a `DECISIONS.md` entry.
