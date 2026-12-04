# Agent Console (`wave-native`)

A native Rust (`eframe` / `egui`) dark-mode desktop workbench built around projects, interactive local PTY sessions, Git inspection, and multi-tab file editing.

## Run & Verify

```sh
cargo run
cargo test
cargo clippy --all-targets
```

The Git view requires `git` on `PATH`. Each session spawns a real local PTY shell from `$SHELL` (or `/bin/zsh`) in the active project directory, with optional automatic `copilot` CLI launch (`--autopilot` / `--allow-all`).

## Features

- **Project & Session Sidebar**: Collapsible project groups (name, abbreviated monospace path, session count), single-line session rows with live ready/processing status badges & progress bars, instant search filtering, context menus (new/rename/delete), and bottom Git/Files quick-switch dock.
- **Terminal View**: Interactive PTY shell (`portable-pty` + `vt100`) with ANSI colors, cursor rendering, keyboard forwarding, shell restart, and `autopilot` / `allow-all` mode indicators.
- **Git 3-Pane View**: Branch/tag filter, search bar, two draggable clamped splitters (`160–360px` / `240–620px`), vertical indented reference tree (HEAD / Local / Remote / Tags), commit graph list, vertical indented changed-file tree with directory file counts, structured `[Key]:{Value}` + `Co-authored-by` metadata, and inline diff viewer.
- **Files 2-Pane View**: Project breadcrumb, draggable clamped splitter (`180–480px`), lazy collapsible file tree with Git working-tree status badges, multi-tab code/text editor with dirty indicators and `Cmd+S` / button save, Markdown rendered preview/edit toggle, and image preview (PNG, JPEG, GIF, WebP).
- **Unified Project Linkage & Persistence**: Switching projects or sessions keeps Terminal, Git, and Files strictly synchronized with lazy per-project caches. Projects, sessions, collapse state, and panel widths persist automatically to `~/.config/agent-console/workspace.json`.

## Module Architecture

- `src/theme.rs` — Apple-style dark design tokens, macOS CJK + monospace font setup, vector icons, and draggable `vertical_splitter()`.
- `src/model.rs` — `Project`, `Session`, `PanelLayout`, `WorkspaceState`, and atomic JSON `WorkspaceStore`.
- `src/terminal.rs` — PTY session runtime, activity status tracking, ANSI segment parsing, and `copilot` launch command builder.
- `src/git.rs` — Local Git inspection, vertical reference/file trees, structured commit body parser, and working-tree status overlay.
- `src/files.rs` — Lazy collapsible file tree, multi-tab `OpenDocument` editing/saving, and `pulldown-cmark` Markdown renderer.
- `src/ui/` — Modular views (`sidebar.rs`, `modals.rs`, `terminal_view.rs`, `git_view.rs`, `files_view.rs`).
- `src/app.rs` & `src/main.rs` — `AgentConsoleApp` top-level state, unified `set_active_project()` linkage, and entry point.
