# ghostmd

A lightweight, keyboard-first Markdown workspace for Linux (Ubuntu first).

**Status: first increment built (viewer/editor, one pane).** Run `cargo build --release` then `./target/release/ghostmd file.md`. Ctrl+E toggles read/edit, Ctrl+S saves, Ctrl+O opens, Ctrl+Q quits. Licence: MIT. See `BUILD_PLAN.md`.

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
