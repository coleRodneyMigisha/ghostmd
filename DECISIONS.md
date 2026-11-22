# ghostmd — Architectural Decisions

Status values: **Proposed** (needs your approval), **Provisional** (go unless you object), **Open**.
Verified facts are tagged [V]; assumptions [A]. Evidence is in RESEARCH.md.

## D-001 — Toolkit: GTK4 + GtkSourceView 5 (Provisional, needs approval)

**Choice:** Native GTK4 with GtkSourceView 5 for the editor.
**Why:** The brief says to reuse a mature editing component. GtkSourceView gives undo/redo, selection, clipboard, IME, bidirectional text, accessibility and large-file handling. The runtime libraries are already installed (GTK 4.22.4, GtkSourceView 5.18.0) [V], so the app adds little new shared memory beyond what the desktop already loads.
**Rejected:** a custom text engine (see D-002).
**Cost:** GTK4 has its own startup cost; the 300 ms target is unverified.

## D-002 — Reject custom rendering stack (winit + cosmic-text + glyphon/wgpu) (Provisional)

**Why:** cosmic-text provides an `Editor` with cursor, selection and undo, and iced wraps it, but IME and accessibility are the usual gaps in this ecosystem; a related project built on it lists "no IME" and "no accessibility" [V, other project, not iced itself]. We would also build split panes, scrolling, selection in the read view and text widgets ourselves. The brief explicitly prefers reuse over weeks of editor work. wgpu is also excluded by the no-GPU requirement unless measured to help.
**Revisit if:** GTK startup or memory fail the targets by a wide margin in Spike A.

## D-003 — Language: Rust (Needs approval)

**Why:** Low memory, fast startup, safe threads for background indexing, good gtk4-rs bindings (`sourceview5` crate 0.11.0 reported [V, unconfirmed on crates.io]). Rust is not installed yet [V]; costs disk and one-time setup.
**Alternative:** Python + PyGObject (`python3-gi`, `gir1.2-gtksource-5` available [V]). Quicker to prototype, but heavier at runtime and weaker on the startup target. Retained as a fallback for throwaway spikes only.

## D-004 — Rendering backend: default to GTK's Cairo renderer; test ngl (Provisional)

**Why:** No dedicated GPU. Cairo is the software renderer. Community reports are mixed, and no authoritative benchmark was found [V search; anecdotal]. GTK's old `gl` renderer is deprecated and removed, Vulkan is the weakest choice without a GPU [anecdotal]. Spike A measures cairo vs ngl on this laptop, and we pick on data. Set via `GSK_RENDERER` for tests; the app can set it in `main` if cairo wins.

## D-005 — Markdown parser: pulldown-cmark (Provisional)

**Why:** MIT licensed [V], CommonMark with tables, task lists, footnotes via options, streaming events, offsets available for source-line mapping. Lightweight and widely used.

## D-006 — Reading mode is a separate read-only view built from parser events (Needs approval)

**Choice:** `GtkTextView` with tags and anchors for rich pieces.
**Why:** Cheap, selectable, same family of widget as the editor, no web engine. **Rejected:** WebKitGTK (`libwebkitgtk-6.0-dev` exists [V]) — a full browser engine is contrary to the footprint goals [A, not measured].
**Known weakness:** tables and images (R1 in BUILD_PLAN). Spike B decides the mechanism (D-009).

## D-007 — Split panes: tree of GtkPaned, each leaf a Pane object (Provisional)

**Why:** Native resizable dividers, nesting gives vertical and horizontal splits and more than two panes. Each Pane owns its document reference, scroll, and mode, so reading in one and editing in another is natural. Cap pane count (suggest 6) for usability. Two panes viewing the same file share one buffer.

## D-008 — Navigator: internal command interpreter, no shell (Provisional, matches your preference)

**Why:** Fixed command set (`pwd ls cd scan find grep open clear`) is a small parser plus functions over the same index API the library uses. No pty, no subprocess, no arbitrary command execution, so there is no injection surface and no extra memory for a terminal emulator. A real embedded terminal (VTE is in the Ubuntu archive; `libvte-2-91-gtk4-dev` had no candidate in the check, so GTK4 VTE availability is unverified [V]) would add a shell process, a pty and a much larger security surface for little benefit here. Integration with panes is also direct for the interpreter.
**Revisit if:** you later want arbitrary shell commands; then add an opt-in VTE panel as a separate decision.

## D-009 — Tables and images in the read view (Open, decided by Spike B)

Candidates: (a) monospace-aligned text tables inside the text buffer; (b) `GtkTextChildAnchor` containing a `GtkGrid`; images via anchored `GtkPicture` scaled to pane width. Prefer (a) for tables if good enough since it is cheapest in memory; images need (b)-style anchors.

## D-010 — Rust installation source (Open)

apt `rustc`/`cargo` 1.93.1 [V candidate] vs `rustup`. Default apt; switch if a crate requires newer.

## D-011 — Index storage: decide at M5 by measurement (Open)

**Starting position:** SQLite is justified only for content search and incremental updates. FTS5 works with the system SQLite 3.46.1 [V via Python]. Simpler alternative: in-memory file list built by a background walk plus on-demand content scan of indexed files with a cached (path, mtime, size) table. If a library of a few thousand files can be content-searched in well under a second without a database, skip SQLite. Measure on `~/Documents`, `~/Desktop`, `~/Code` with real file counts first.
**Index rules (fixed regardless of storage):** user-chosen roots only; do not follow symlinks leaving a root; skip other filesystems/mounts; default ignores `node_modules`, `.git`, `target`, `build`, `dist`, `venv`, `.venv`, `__pycache__`, caches; read-only access to indexed files; store index under `~/.local/share/ghostmd/` or XDG equivalent, never inside user directories.

## D-012 — File safety (Provisional)

Atomic save: write temp file in the same directory, fsync, copy permissions, rename over target. If the target is a symlink, resolve and write to the real target. On save compare mtime/size/inode against what was loaded; if changed, refuse and offer reload / save as / overwrite explicitly. Preserve line endings and trailing newline; only accept valid UTF-8 on open in v1 and open non-UTF-8 read-only with a warning rather than corrupting it. Watch open files with `notify`, but debounce and re-check on focus.

## D-013 — Scope guard (Provisional)

No plugins, graph, sync, collaboration, AI, general code editing, or default shell. Any addition needs a new decision entry here.

## D-014 — Config (Provisional)

TOML via `serde` in `~/.config/ghostmd/config.toml`. Deferred to M7; not on Saturday.

## Owner decisions of 21 Nov 2026 (decided)

- **D-015 Name and licence:** project name `ghostmd`, MIT licence, `LICENSE` reads "Copyright (c) 2026 Cole Rodney Migisha". Decided 21 Nov 2026.
- **D-003 / BUILD_PLAN 8.1 Language:** Rust confirmed. Decided 21 Nov 2026.
- **D-010 Rust source:** apt rustc/cargo 1.93.1. It built gtk4 0.11.5, sourceview5 0.11.3 and pulldown-cmark 0.13.6 without needing rustup. Decided 21 Nov 2026.
- **Dependencies:** installed by the owner (BUILD_PLAN 8.3). Decided 21 Nov 2026.
- **Disk:** `target/` on this disk is fine (8.4). Decided 21 Nov 2026.
- **Font:** JetBrains Mono installed user-level in `~/.local/share/fonts/JetBrainsMono` (8.5); CSS falls back to `monospace`. Decided 21 Nov 2026.
- **Saturday scope:** M0 + M1 + start of M2 (8.6). Decided 21 Nov 2026.
- **D-006 Reading mode:** separate rendered view built with pulldown-cmark, toggled with Ctrl+E (8.7). Decided 21 Nov 2026.

## Outcomes of the build (21 Nov 2026)

- **D-004 (Spike A): cairo chosen.** Idle RSS 64 MB (RssAnon 14 MB) under cairo vs 181 MB (RssAnon 80 MB) under ngl; idle CPU about 0% vs about 2.4%. The app sets `GSK_RENDERER=cairo` itself unless the user set one.
- **D-009 (Spike B): decided.** Tables are monospace box-drawn text (the UI is all monospace, so columns align; wrap off per table). Local images are `GtkPicture` widgets in `GtkTextChildAnchor`, scaled to at most 720 px wide; remote or missing images show `[image: alt]`. Limitations: wide CJK/emoji cells misalign tables; no inline formatting inside table cells; remote images not fetched.
- **D-012 implemented:** temp file + fsync + rename, permissions copied, symlinks resolved, stamp (mtime, size, inode) compared before save; conflict dialog offers Cancel / Overwrite / Reload. Non-UTF-8 files open read-only (lossy view, never saved). Not yet: `notify` watcher. Buffer text is written back byte-for-byte, so CRLF is preserved.
- Cursor blink is off (steady cursor) to avoid idle redraws.

## Session 2 decisions (21 Nov 2026)

- **D-016 Links (M2):** clicks in reading mode resolve through `links.rs`. Relative `.md/.markdown` links replace the document in the same pane (after the unsaved guard); Alt+Left goes back through a stack of visited files. Other local files, `http(s)`, `mailto` go to the default handler via `gtk::UriLauncher`. `#anchor` links are ignored (not implemented). Links inside table cells are not clickable (cells are plain text, D-009). Click is ignored when text is selected so drag-selecting does not open links.
- **D-017 Watcher (M3):** `notify` 6 watches the parent directory of the file (and of its symlink target), non-recursive, so atomic renames, deletes and moves are all seen. Events are filtered by file name, debounced 150 ms on the watcher thread, then sent through an `async-channel` to a `spawn_future_local` task on the GTK main loop. No widget is touched off-thread. The disk is also re-checked when the window gains focus.
- **D-018 External change policy (M3):** the buffer's stamp (mtime, size, inode) is compared with the disk. Our own saves update the stamp, so they never trigger a reload. Clean buffer: reload within about 0.2 s (150 ms debounce), keeping cursor line/column and scroll. Dirty buffer: a non-modal bar "File changed on disk: Reload / Keep mine". "Keep mine" adopts the current disk stamp as the baseline, so the next save overwrites the disk version, and a later change asks again. Deleted or moved: buffer kept, status line says so, Ctrl+S asks "Recreate" before writing (the old path is used; the file is not recreated if the parent directory is gone, the error is shown).
- **D-019 Scroll mapping (M3):** the renderer records anchors (source line, buffer line) at block starts and ends (`scrollmap.rs`, linear interpolation between anchors). Toggling Ctrl+E and reloading restore the top source line. GtkTextView validates line heights lazily, so positions far down a long document are estimates at first; the pane re-applies the target every 80 ms until position and total height stop changing for 1.2 s, and stops at once on wheel or key input. In edit mode the mapping is exact (source line = buffer line), in read mode it is approximate.
- **Dependencies added:** `notify` 6, `async-channel`, `serde`, `toml`.
- **D-020 Config (M7):** TOML at `$GHOSTMD_CONFIG` (testing aid), else `$XDG_CONFIG_HOME/ghostmd/config.toml`, else `~/.config/ghostmd/config.toml`. Keys: `font_family`, `font_size` (pt, 6-72), `theme` ("dark"|"light"), `line_height` (multiple of font size, 0.8-3.0, default 1.3), `padding` (horizontal px, vertical is half, 0-200), `cursor_blink` (default false), and a `[colors]` table of 17 optional `#rgb`/`#rrggbb` overrides. Unknown keys are errors (typos are reported). Any error (syntax, type, range, bad colour, unreadable file) gives a status-line message "config error: ... (using defaults)" and the whole default config; the app keeps running. A missing file is written once with commented documentation. The file is watched with the same `FileWatcher` (200 ms debounce) and re-applied live: CSS provider contents replaced, read-view tag colours updated in place, editor scheme switched (Adwaita-dark / Adwaita). Font family is restricted to plain names (no quotes, braces, semicolons) so it cannot break the generated CSS.
- **D-021 Themes:** dark is default. The headerbar is themed with the status-line colours so title text stays readable in the light theme when the system is dark.

## M8 packaging decisions (22 Nov 2026)

- **D-022 Release profile:** `lto = true`, `codegen-units = 1`, `strip = true`. Stripped binary 1.42 MB (target under 15 MB).
- **D-023 Install:** `Makefile` installs to `$(PREFIX)` (default `~/.local`), no sudo: `bin/ghostmd`, `share/applications/ghostmd.desktop` (Exec rewritten to the absolute binary path, quoted only if it has spaces), `share/icons/hicolor/scalable/apps/ghostmd.svg`. Runs `update-desktop-database` and `gtk-update-icon-cache -f -t` if present. `uninstall` removes the three files. `install` is tested in a temporary prefix containing a space (`tests/install.rs`).
- **D-024 Default Markdown app (owner request):** `make set-default` runs `scripts/mime-default.sh set`: records the previous explicit entries from `~/.config/mimeapps.list` in `~/.local/state/ghostmd/previous-defaults`, then `xdg-mime default ghostmd.desktop text/markdown text/x-markdown`. `make unset-default` restores them, only if ghostmd is still the default. `xdg-mime query default` prints nothing on this GNOME session, so the script reads `mimeapps.list` directly.
  **Defaults before the change (recorded 22 Nov 2026):** `xdg-mime query default text/markdown` and `text/x-markdown`: both empty (no explicit entry in `~/.config/mimeapps.list`). `gio mime text/markdown`: `org.gnome.TextEditor.desktop` (implied default; registered also: libreoffice-writer.desktop). After `make install` alone, `gio mime` already reported ghostmd.desktop (the MimeType line registers it). After `make set-default`: `xdg-mime query default` and `gio mime` both give ghostmd.desktop for both types; `~/.config/mimeapps.list` lines 13-14 are the new entries. Undo: `make unset-default`, or delete those two lines (then the desktop falls back to its implied default, which `gio mime` reported as TextEditor before ghostmd was installed; `make uninstall` removes ghostmd's registration).
- **D-025 CLI:** zero, one or several file arguments; the first is opened and a status message says how many were ignored. Each argument is one path, so spaces are safe; `file://` URIs are decoded; `--` ends options. `--version`, `--help`.
- **D-026 Icon:** `assets/ghostmd.svg`: "md" drawn as stroked paths (no font dependency) in #e8e8f0 at 0.88 opacity with a blurred glow, on a #0b0b0f rounded square with a faint radial mist from the top-right corner. Preview `assets/icon-preview.png` (256 px). Checked by eye at 16, 32, 48 px.
- **D-027 Desktop file name (22 Nov 2026):** the launcher entry is renamed `dev.ghostmd.app.desktop` to match the GTK application id. On Wayland, GNOME links a running window to its launcher entry by app id, so the old name `ghostmd.desktop` would show a generic icon in the dock. `StartupWMClass` is dropped as no longer needed. `make set-default` and the recorded previous defaults (both empty) are unchanged.

## Session 3 decisions (22 Nov 2026)

- **D-028 Dark theme from Ghostty (feature 3):** the built-in dark theme is the owner's Ghostty theme Synthwave, stored as Ghostty text (`ghostty::SYNTHWAVE`) and mapped by one function, so the built-in colours and a derived theme go through the same code. Mapping: background and foreground as in the theme; accent and cursor = cursor colour; headings = palette 9 (#f841a0); links = palette 14 (#19cde6); inline code text = palette 11 (#fdf454) on a lift of the background 6% towards the foreground; code block text = foreground on a 4% lift; quotes, muted text and status text = palette 8 (#7f7094); list markers = palette 13 (#f97137); rules = palette 4 (#2186ec); warnings = palette 3; selection = theme selection colours. The status line background is the plain background (a 1 px rule-coloured line separates it), because #7f7094 reaches 4.5:1 only on a background that is almost black (4.64:1 on #000000).
  **Contrast:** foreground on background and block text on block background must reach 7:1, every other text colour 4.5:1 on its own background. For Synthwave nothing needed adjusting (tests assert this: body text about 14.8:1 on black, quote 4.64:1, the lowest). For derived themes a colour under its target is moved towards white in 5% steps until it passes (`contrast::ensure`).
  **Optional derivation, built:** `ghostty_theme` in config.toml (a name, or `"none"` to ignore Ghostty), else the theme named in `~/.config/ghostty/config.ghostty` or `config`. Theme file search: `~/.config/ghostty/themes/NAME`, `/usr/share/ghostty/themes/NAME`, `/usr/local/share/ghostty/themes/NAME`. Absolute paths are accepted; names with `/` or a leading `.` are not. Files over 64 KB, non-UTF-8 files, light themes (background luminance 0.4 or more), and themes without background or foreground fall back to built-in Synthwave; a note is shown only when the owner named the theme in config.toml. Missing palette entries come from Synthwave. Tests never read the machine's Ghostty config (`Source::from_env` is empty under `cfg(test)`).
  **Editor scheme:** generated from the theme into `$XDG_CACHE_HOME/ghostmd/styles/ghostmd-dark.xml` (rewritten only when changed), registered with `StyleSchemeManager`, so overrides and derived themes reach the Markdown highlighting. Light theme keeps Adwaita.
  **Font hint:** if `config.toml` has no `font_size` key, the Ghostty `font-size` (6 to 72) is used. The default file now has `font_size` commented out; an existing file that already sets it (the author's does: 13.0) is left alone and wins.
- **D-029 Zoom and state file (feature 2):** effective font size = configured `font_size` + zoom offset, in whole points, clamped to 6..48 (a configured size outside that range is left alone until the first zoom step). Ctrl+plus, Ctrl+=, Ctrl+Shift+= and keypad plus grow; Ctrl+minus, Ctrl+underscore and keypad minus shrink; Ctrl+0 and keypad 0 reset; Ctrl+wheel (capture phase on the window, smooth deltas accumulated to whole steps) does the same. Several accelerators per action because the shifted and unshifted keys for plus differ by layout. Zoom applies to the whole style sheet, so the edit view, the reading view and the status line all change; the side panel scales with the status line (same size, proportional to the text: status size is 10/13 of the text size, as before). The top source line is re-anchored through the existing scroll settling (`scroll_to_source_line`), which is exact in edit mode and approximate in reading mode (D-019). The status line shows "N pt" for 2 s.
  **State file:** `$GHOSTMD_STATE` (testing aid), else `$XDG_STATE_HOME/ghostmd/state.toml`, else `~/.local/state/ghostmd/state.toml`. TOML with `zoom_delta`, `zoom_base`, and (feature 1) `sidebar_visible`, `sidebar_width`, `last_root`. Missing, garbage or out-of-range content gives defaults or clamped values and is never an error. Saved through temp file plus rename by a worker thread that debounces 400 ms; one synchronous write on quit. `previous-defaults` in the same directory is a different file and is never touched.
  **Reload rule:** the zoom is an offset against the `font_size` it was made with (`zoom_base` in the state). If a config reload (or the next start) finds a different `font_size` (including a Ghostty hint change), the zoom is dropped and the new size shows; if `font_size` is unchanged, any other change (theme, colours, padding) keeps the zoom.
- **D-030 Side panel (feature 1):** `browse.rs` (pure listing, filter, sort, skip rules), `sidebar.rs` (GTK widget), `watch::DirWatcher`, wired in `window.rs`.
  **A list, not an expandable tree.** The panel shows one folder at a time (Enter goes in, Up and Backspace go out, the path row shows where you are). A real tree would need lazy children from a `GtkTreeListModel`, whose child-model callback is synchronous; that would put directory reads on the main thread, which the brief forbids. Trade-off: no side-by-side view of two folders.
  **Rules:** listed = folders (unless named in the skip list or hidden) and files ending `.md`, `.markdown`, `.mdown` (case-insensitive); the skip list `.git node_modules target .venv venv __pycache__ .cache` applies even when `show_hidden = true`; hidden = name starts with a dot; sorted folders first then by name ignoring case. Symlinks are followed to decide file or folder; broken links are left out. Cap: 2,000 entries, then a last row "… N more"; at most 50,000 matching entries are kept in memory for sorting (beyond that the order of the first 2,000 is not guaranteed but the count is still right). Listing runs on a worker thread; answers from superseded requests are dropped (sequence number). The folder is watched non-recursively with `notify` (create, remove, rename only; content changes do not alter a listing), debounced 250 ms, then relisted on the worker.
  **Start folder:** the folder of the file given on the command line (made absolute); with no file, the last browsed folder from the state file if it still exists, else `$HOME`, else `/`. The panel is shown when there is no file argument (even if it was hidden last time; that does not overwrite the saved choice), otherwise as last left, hidden the first time. Width and visibility are saved in the state file; a drag of the divider updates the width.
  **Opening:** one function (`open_md` in `window.rs`) serves links and the panel: unsaved-changes guard, `Pane::load` (so the file watcher, scroll reset and read mode behave as always), push onto the Alt+Left history. Choosing the file already open just focuses it. `Pane::load` and `save_as` tell the panel which file is current (highlight, selection).
  **Keys:** Ctrl+B and Ctrl+P are window actions. Alt+Up, Backspace, `/` and Esc are handled by the panel only while it has focus: a global Alt+Up would shadow GtkSourceView's "move line" in the editor. The Up button is the mouse route. GTK 4.12 is now the minimum (for `ListView::scroll_to` and `CssProvider::load_from_string`).
  **Look:** same monospace font and the status line's size (so it zooms with the text), background = status background, 1 px rule-coloured divider, folders in the accent colour, the open file in the heading colour with a left bar, selection in the theme's selection colours, no frames on the buttons.
- **D-031 Code blocks look like an editor (feature 4, step 1 of 3):** `highlight.rs`, `readview.rs`, code panels in `render.rs`.
  **Highlighter:** GtkSourceView's own language definitions, already a dependency, not `syntect` (2-4 MB more, a second set of grammars and colours). It has no API that returns highlight classes, so each block's code goes into a hidden source buffer whose "probe" scheme (`ghostmd-probe`, written next to the editor scheme) gives every class a sentinel colour (`#0b0c01`..`#0b0c08`); the runs are read back by colour and coloured in the read buffer with `syn-*` tags. Those tags are updated in place on a theme change like the others. One probe buffer per language is kept: a fresh buffer per block cost 11 ms (300 blocks: 3.2 s), a reused one 0.3 ms (124 ms).
  **Classes and colours:** eight classes from the `def:*` styles (comment, string, keyword, type, function, number/constant, built-in/preprocessor, special char), mapped onto existing palette keys so `[colors]` and Ghostty themes apply without new keys; each is raised to 4.5:1 on `block_background` (`contrast::ensure`), because the light theme's `rule` is a pale divider.
  **Languages:** first word of the info string, lower case, aliases resolved (`language_id`), then the id, then the language whose file globs match `x.<word>`. No content guessing: unknown means plain text in the same panel. The fence word is shown as the label even when unknown.
  **Panel:** one buffer paragraph per source line with exactly the source text, so a copy is the code unchanged; the fence word is no longer a text line. The background (gutter included), the label, the line numbers and the `↪` wrap sign are painted by `ReadView` (a `TextView` subclass, `snapshot_layer`), never inserted. Layout in character widths (`render::geom`): gutter, wrap-sign slot, code. Wrapped rows hang under the line's indentation with a per-indent tag (left margin = code x, negative indent = indentation; Pango's negative indent hangs the rows after the first). Tabs count to the next multiple of 8, indentation is capped at 64 columns. Code inside quotes or lists uses the list/quote margin as the panel's left edge and is neither italic nor quote-coloured.
  **Re-render:** margins are pixels, so the panel depends on the character width of the current font. `Pane::apply_look` measures it on every config or zoom change and re-renders the read buffer (without taking focus) when it or `code_line_numbers` changes; colour-only changes still need no re-render.
  **Wrapping:** code wraps (owner's choice) instead of being clipped. Tables keep `WrapMode::None` until step 2 (sideways-scrolling tables). Step 3 is highlighting inside fences in the editor.
- **D-032 Tables scroll sideways (feature 4, step 2 of 3):** a table is no longer text in the read buffer but one anchored widget: a selectable, monospace `Label` with the same box-drawn text inside a `ScrolledWindow` (horizontal automatic, vertical never, overlay scrollbar). `ReadView` sizes each one to the text-area width minus its list/quote offset, on idle after every allocation (size requests cannot change during one), so only the table scrolls and the page never grows wider than the window.
  **Look:** unchanged on purpose (owner: keep the terminal look). `.md-table` takes the same font, size, line height and colour as the text; no frame, viewport background or undershoot shadow; the slider is `quote`-coloured and 3 px; 6 px below the last row so the hover scrollbar does not cover it. The small gaps in vertical box lines come from `line_height` and were there before.
  **Wheel:** a capture-phase scroll controller on the table sends vertical movement to the page (so scrolling the document never sticks on a table) and Shift+wheel or horizontal deltas to the table. Ctrl+wheel is taken by the window first (zoom).
  **Accepted costs (owner, Q9):** no selection across the table boundary; Ctrl+E keeps its place at table level (the table is one buffer line in the scroll map). Edit mode is unchanged: table source wraps like any other text (Q10).
