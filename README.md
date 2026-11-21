# ghostmd

A lightweight, keyboard-first Markdown workspace for Linux (Ubuntu first).

**Status: daily-usable single-pane viewer/editor.** Splits, the library index and the navigator are not built yet. Licence: MIT. See `BUILD_PLAN.md`.

## Install (no sudo)

Needs GTK 4, GtkSourceView 5 and a Rust toolchain (`cargo`).

```sh
make install          # builds with --release, installs under ~/.local
make set-default      # optional: open Markdown files with ghostmd by default
ghostmd --version
```

`make install` puts the binary in `~/.local/bin`, the launcher entry in `~/.local/share/applications/dev.ghostmd.app.desktop` (with the absolute path in `Exec`, because GNOME may not have `~/.local/bin` on its PATH) and the icon in `~/.local/share/icons/hicolor/scalable/apps/ghostmd.svg`. `make uninstall` removes all three. Use `make install PREFIX=/some/dir` for another location; `DESTDIR` is honoured for packaging.

`make set-default` records the current explicit defaults for `text/markdown` and `text/x-markdown` in `~/.local/state/ghostmd/previous-defaults`, then runs `xdg-mime default ghostmd.desktop text/markdown text/x-markdown` (writes `~/.config/mimeapps.list` only). `make unset-default` restores the recorded values, and only if ghostmd is still the default. Defaults before this was first run on the author's machine: no explicit entry for either type (`xdg-mime query default` printed nothing); the desktop used `org.gnome.TextEditor.desktop` (`gio mime text/markdown`). Undo by hand: delete the two `ghostmd.desktop` lines from `~/.config/mimeapps.list`.

## Use

```sh
ghostmd notes.md          # opens in reading mode
ghostmd --edit notes.md   # opens in edit mode
ghostmd a.md b.md         # opens a.md; the rest are ignored with a status message
ghostmd "my notes/day one.md"
```

| Key | Action |
|---|---|
| Ctrl+E | toggle reading and editing (scroll position is kept by source line) |
| Ctrl+S | save (atomic; refuses if the file changed on disk, asks before recreating a deleted file) |
| Ctrl+O | open a file |
| Ctrl+Q | quit (asks if there are unsaved changes) |
| Alt+Left | back to the previous document after following a `.md` link |

Reading mode renders headings, emphasis, inline code, code blocks, nested lists, task lists, block quotes, tables (as aligned box-drawn text) and local images. Clicking a link opens it: relative `.md` links open in ghostmd, anything else (web, mail, other files) in the default application.

If the file changes on disk: a clean buffer reloads by itself within about a second; with unsaved edits a bar asks "Reload / Keep mine". If it is deleted or moved, the buffer stays, the status line says so, and Ctrl+S offers to recreate it.

## Config

`~/.config/ghostmd/config.toml` (or `$XDG_CONFIG_HOME/ghostmd/config.toml`) is written with comments on first run and re-applied to the open window when you save it. A mistake shows "config error: ... (using defaults)" in the status line and never stops the app.

| Key | Default | Meaning |
|---|---|---|
| `font_family` | `"JetBrains Mono"` | font for everything; falls back to `monospace` |
| `font_size` | `13.0` | points, 6 to 72 |
| `theme` | `"dark"` | `"dark"` or `"light"` |
| `line_height` | `1.3` | multiple of the font size, 0.8 to 3.0 |
| `padding` | `16` | horizontal padding in pixels (vertical is half), 0 to 200 |
| `cursor_blink` | `false` | blinking cursor |
| `[colors]` | none | optional `#rgb` / `#rrggbb` overrides: `background foreground accent heading link code code_background block block_background quote rule marker status_background status_foreground selection_background selection_foreground warning` |

## Develop

`cargo test` runs the unit tests, the GTK tests (they need a display; they skip without one) and the install tests (temporary prefix, temporary config home). Debug aids: `ghostmd --measure file.md` prints start-up timings and quits; `GHOSTMD_SHOT=out.png` with `--measure` saves a PNG of the window; `GHOSTMD_TIMING=1` prints the reading-mode render time; `GHOSTMD_CONFIG=path` uses another config file.

## Idea

Working with Markdown files across a computer should feel immediate, organised and quiet.

- JetBrains-terminal clarity: strong hierarchy, readable output, restrained colour, useful context (paths, state).
- Ghostty simplicity: minimal chrome, keyboard first, split panes, fast.
- A local library: pick directories, find files by name or content, open them in panes.

Design references only; nothing is copied from either application.

## Four parts

1. **Markdown workspace** — reading and editing modes, multiple documents, path and unsaved indicators.
2. **Split panes** — vertical/horizontal splits, independent scroll and documents per pane.
3. **Discovery and index** — user-chosen directories only, background and incremental, filename and content search.
4. **Terminal-style navigator** — a small built-in command interpreter (`pwd ls cd scan find grep open clear`), not a shell.

## Principles

- Respect files: atomic saves, never overwrite silently, never modify indexed files.
- Spend CPU and RAM carefully. No GPU required; targets are goals to measure, not claims.
- You choose what is indexed. No whole-disk scans, no mounts, no symlink escapes.
- Small scope. Not a note platform, graph, sync, plugin system, AI tool or terminal emulator.

## Recommended stack (provisional)

Rust, GTK4, GtkSourceView 5, pulldown-cmark; SQLite only if measurement justifies it. Details and alternatives: `DECISIONS.md`, `RESEARCH.md`.

## Documents

| File | Purpose |
|---|---|
| `BUILD_PLAN.md` | Plan, tasks, risks, open decisions |
| `DECISIONS.md` | Architectural decisions and reasons |
| `RESEARCH.md` | Findings, comparisons, measurement method |
| `SATURDAY_CHECKLIST.md` | Step-by-step list for the session |
