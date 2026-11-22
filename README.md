# ghostmd

A lightweight, keyboard-first Markdown workspace for Linux (Ubuntu first).

**Status: daily-usable viewer/editor with split panes.** The library index and the navigator are left out for now. Licence: MIT. See `BUILD_PLAN.md`.

## Install (no sudo)

Needs GTK 4.12 or newer, GtkSourceView 5 and a Rust toolchain (`cargo`).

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
ghostmd a.md b.md         # opens both, side by side
ghostmd "my notes/day one.md"
ghostmd --new-window x.md # a separate window and process
```

Only one ghostmd runs. Opening a file while it is running (double-click in the file manager, or `ghostmd file.md` in a terminal) opens it in the running ghostmd as a split to the right of the focused pane, and brings the window forward. A file that is already open just gets the focus. A window holds at most 9 panes; once the window you used last is full, the file opens in a new window. `ghostmd` with no file brings the window forward.

| Key | Action |
|---|---|
| Ctrl+E | toggle reading and editing (scroll position is kept by source line) |
| Ctrl+S | save (atomic; refuses if the file changed on disk, asks before recreating a deleted file) |
| Ctrl+O | open a file (system dialog) |
| Ctrl+B | show or hide the side panel (browse folders) |
| Ctrl+P, or / in the panel | filter the panel's list by name |
| Ctrl+Shift+O | split: a new pane to the right |
| Ctrl+Shift+E | split: a new pane below |
| Ctrl+Shift+W | close the focused pane (asks if it holds the only copy of unsaved changes) |
| Ctrl+Alt+arrows | move the focus to the pane in that direction |
| Ctrl+Q | close the window (asks once for all unsaved documents) |
| Alt+Left | back to the previous document after following a `.md` link or opening one from the panel |
| Ctrl+plus, Ctrl+=, Ctrl+keypad plus | bigger text, 1 pt per step (max 48 pt) |
| Ctrl+minus, Ctrl+keypad minus | smaller text, 1 pt per step (min 6 pt) |
| Ctrl+0 | back to the `font_size` of the config |
| Ctrl+mouse wheel | zoom, same steps (wheel up is bigger) |

Reading mode renders headings, emphasis, inline code, code blocks, nested lists, task lists, block quotes, tables (as aligned box-drawn text) and local images. A table wider than the window scrolls sideways on its own (Shift+wheel or a sideways swipe; a thin scrollbar shows on hover) while the page around it stays put; its text can be selected and copied, but a selection cannot run from the surrounding text into a table.

Code blocks look like an editor pane: a full-width panel, syntax highlighting by the fence's language (GtkSourceView's language definitions; `sh`, `bash`, `py`, `rs`, `js`, `ts`, `yml` and other common aliases work), and the language name as a small label in the top-right corner. A block with no language, or one GtkSourceView does not know, is plain text in the same panel; ghostmd never guesses from the content. Long lines wrap: the wrapped part starts under the line's own indentation and a `↪` in the gutter marks it. The label, the `↪` and the optional line numbers (`code_line_numbers = true`) are drawn, not part of the text, so copying a line gives back the single line as written. Code colours come from the theme: keywords use `heading`, strings `code`, comments `quote` (italic), types `link`, functions `accent`, numbers and constants `marker`, built-ins `rule`, escapes `warning`. Each is raised to 4.5:1 contrast on `block_background` if needed. In edit mode the code inside a fence is highlighted the same way (for about 30 common languages and their aliases), each fence sits on a full-width band of `block_background`, and the rest stays Markdown highlighting; the light theme now uses a generated editor scheme too, so both modes share one set of colours. Clicking a link opens it: relative `.md` links open in ghostmd, anything else (web, mail, other files) in the default application. A Markdown file named in the text, in inline code or in a table (`BUILD_PLAN.md`, `docs/notes.md`) is underlined and opens the same way, but only if that file exists next to the document (or at the path given); names of files that do not exist stay plain text. Links inside tables are clickable too.

## Split panes

![two panes](assets/preview-dark-splits.png)

Split with Ctrl+Shift+O (left and right) or Ctrl+Shift+E (top and bottom), or with the split button next to the window buttons, whose menu also has "Split left" and "Split up". A split halves the focused pane, and splits nest, so any mix of rows and columns works, up to 9 panes per window. Drag a divider to resize.

The new pane shows the same file. Both panes share one document: an edit in one appears in the other at once, Ctrl+S saves it once, and undo is shared. Each pane has its own reading or editing mode and its own scroll position, so you can read in one and edit in the other. The text cursor is shared, because it belongs to the document.

Links, Ctrl+O, Alt+Left and the side panel act on the focused pane (its mode label is in the accent colour, the others are dimmed). Ctrl+click on a link opens it in a new split to the right. Opening a file that another pane already shows joins that document instead of reading the file twice. Opening another file in a pane whose document is still shown elsewhere asks nothing, because the edits stay in the other pane. The layout is not remembered: a restart opens one pane per file given.

If the file changes on disk: a clean buffer reloads by itself within about a second; with unsaved edits a bar asks "Reload / Keep mine". If it is deleted or moved, the buffer stays, the status line says so, and Ctrl+S offers to recreate it.

## Browsing folders

Ctrl+B toggles a side panel on the left; it is also shown when ghostmd starts without a file. It lists the sub-folders and Markdown files (`.md`, `.markdown`, `.mdown`) of one folder, folders first, then by name. It starts at the open file's folder, or at the folder you last browsed, or at `$HOME`. Hidden entries are left out unless `show_hidden = true`; `.git`, `node_modules`, `target`, `.venv`, `venv`, `__pycache__` and `.cache` are never listed. A folder with more than 2,000 matching entries shows the first 2,000 and a last row "… N more" (use the filter or a sub-folder).

| In the panel | |
|---|---|
| Up / Down, Page Up / Down, Home / End | move |
| Enter or click | open the file (unsaved-changes prompt first, scroll, watcher and Alt+Left history work as for links), or go into the folder |
| Backspace, Alt+Up, the "Up" button | parent folder (the folder you left stays selected) |
| "Home" button | `$HOME` |
| "Open folder…" button | choose any folder (system folder chooser) |
| `/` or Ctrl+P | filter box: type to narrow the list, Enter opens the first match, Down goes to the list, Esc clears it |
| Esc | back to the document |

The open file is shown in bold with a bar at its left when it is in the listed folder. The list is read on a worker thread and refreshed (debounced) when files are added, removed or renamed in the folder. The panel's visibility, width and last folder are kept in the state file (see Zoom), not in `config.toml`. This is a list you move through, one folder at a time, not an expandable tree (D-030).

## Zoom

The zoom changes the text in reading and editing views and the status line (the side panel scales with the status line). The status line shows the size for two seconds ("14 pt"), and the top line of the view stays where it was. The zoom is stored as an offset from `font_size` in the state file, `$XDG_STATE_HOME/ghostmd/state.toml` (default `~/.local/state/ghostmd/state.toml`), never in `config.toml`. If you change `font_size` in the config (while running, or between runs) the zoom is dropped and the new size is used; any other config change keeps it.

## Config

`~/.config/ghostmd/config.toml` (or `$XDG_CONFIG_HOME/ghostmd/config.toml`) is written with comments on first run and re-applied to the open window when you save it. A mistake shows "config error: ... (using defaults)" in the status line and never stops the app.

| Key | Default | Meaning |
|---|---|---|
| `font_family` | `"JetBrains Mono"` | font for everything; falls back to `monospace` |
| `font_size` | `13.0` | points, 6 to 72; if the key is absent the `font-size` of your Ghostty config is used when it has one |
| `theme` | `"dark"` | `"dark"` or `"light"` |
| `line_height` | `1.3` | multiple of the font size, 0.8 to 3.0 |
| `padding` | `16` | horizontal padding in pixels (vertical is half), 0 to 200 |
| `cursor_blink` | `false` | blinking cursor |
| `show_hidden` | `false` | show hidden files and folders in the side panel |
| `code_line_numbers` | `false` | line numbers beside code blocks in reading mode (never copied) |
| `ghostty_theme` | unset | name of a Ghostty theme to take the dark colours from; `"none"` ignores Ghostty |
| `[colors]` | none | optional `#rgb` / `#rrggbb` overrides: `background foreground accent heading link code code_background block block_background quote rule marker status_background status_foreground selection_background selection_foreground warning` |

## Theme

The dark theme uses the colours of the author's Ghostty theme, Synthwave (black background, `#dad9c7` text, pink headings, cyan links and cursor, orange bullets, yellow inline code, muted `#7f7094` quotes, blue rules). The editor gets a matching GtkSourceView scheme, generated from the theme colours and written to `~/.cache/ghostmd/styles/ghostmd-dark.xml`.

At start (and on each config reload) ghostmd reads `~/.config/ghostty/config.ghostty` (or `config`) for `theme = NAME` (`light:A,dark:B` uses the dark one) and loads `NAME` from `~/.config/ghostty/themes/` or `/usr/share/ghostty/themes/`. Set `ghostty_theme = "Name"` in `config.toml` to choose another theme, or `"none"` to use the built-in Synthwave values. A missing, unreadable, oversized or light theme file falls back to the built-in colours. Small text that would fall under 4.5:1 contrast on its background is nudged towards white. `[colors]` overrides still win over everything. The light theme is unchanged.

![dark, reading](assets/preview-dark-read.png)
![dark, editing](assets/preview-dark-edit.png)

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
