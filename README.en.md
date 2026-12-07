# fun-copilot-cli

[中文文档](README.md) | **English**

A native Rust (`eframe` / `egui`) desktop & mobile-portrait workbench built around **GitHub Copilot CLI** — combining multi-project PTY sessions, a multimodal composer, Git 3-pane inspection & commits, rich multi-tab file editing/previews, and a dedicated portrait remote-control mode with a built-in macOS-powered Chinese IME.

## Highlights

- **Multi-Project & Session Sidebar**: Collapsible project groups with live 3-state ring indicators (Ready / Processing / Selecting) driven by Copilot CLI `OSC 9;4` terminal progress signals and interactive prompt detection, drag-and-drop session reordering, instant search, collapsible sidebar (`Cmd+B`), and automatic persistence to `~/.config/fun-copilot-cli/workspace.json`.
- **Interactive PTY Terminal & Multimodal Composer**:
  - Real local PTY shell (`portable-pty` + `vt100`) with full ANSI colors, `Cmd+F` search, `Cmd+Click` URL/file jump, right-click clipboard paste (including PNG/TIFF screenshot auto-export), and file drag-and-drop.
  - Bottom multimodal composer with screenshot thumbnails, file chips, Lightbox image preview, and `/` slash-command autocomplete (built-in Copilot CLI commands + automatic `~/.copilot/skills` discovery).
  - Automatically hides Copilot CLI's duplicate input prompt box while keeping repo status and model/context footer rows visible.
- **Git 3-Pane Workbench**:
  - Async background loading for branches/tags, commit log, changed-file tree (with single-child directory compaction), and working-tree status.
  - Fullscreen side-by-side diff modal with inline character-level highlights, hunk navigation, and local staging/unstaging/discarding/committing.
- **Files 2-Pane Editor & Rich Previews**:
  - Lazy collapsible file tree with Git status indicators, multi-tab syntax-highlighted editor, and `Cmd+P` fuzzy Quick Open.
  - Virtualized read-only viewer for very large files, Markdown live preview, built-in **Mermaid** (`mermaid-rs-renderer`) & **SVG** (`resvg`) rendering, headless Chromium HTML preview, and raster image preview (PNG / JPEG / GIF / WebP).
- **Mobile Portrait Remote Mode & Built-in Chinese IME**:
  - One-click switch to a 90° CCW rotated 390pt iOS-style portrait layout designed for remote phone control (e.g. UU Remote / Parsec).
  - Compact conversation line spacing, single-finger touch scrollback, 1/2/3/4 numbered TUI choice picker, and top-right `⋯` quick actions menu.
  - Built-in **9-key T9 / 26-key Pinyin / English / Symbols** soft keyboard backed on macOS by Apple's native `libmecabra.dylib` language model weights for high-frequency word ranking, plus iOS-style press-and-hold rapid backspace.
- **Dark & Light Themes**: Apple-inspired dark and soft light themes with JetBrains Mono / macOS CJK & symbol font fallback.

## Screenshots

### 1. Desktop Dark Mode & Multimodal Terminal Workbench
![Desktop Dark Mode](docs/screenshots/01-desktop-terminal-dark.png)

### 2. Desktop Soft Light Theme
![Desktop Light Theme](docs/screenshots/02-desktop-light-theme.png)

### 3. Git 3-Pane Workbench (Branches, Commits, Changed Files & Diff)
![Git 3-Pane Workbench](docs/screenshots/03-git-workbench.png)

### 4. Git Fullscreen Side-by-Side Diff (Inline Character Highlights)
![Git Side-by-Side Diff](docs/screenshots/04-git-side-by-side-diff.png)

### 5. Files 2-Pane Code Editor (Syntax Highlighting & Multi-Tab)
![Files Code Editor](docs/screenshots/05-files-code-editor.png)

### 6. Files Markdown Live Preview
![Files Markdown Preview](docs/screenshots/06-files-markdown-preview.png)

### 7. `Cmd+P` Quick Open Fuzzy File Search
![Quick Open Fuzzy Search](docs/screenshots/07-quick-open.png)

### 8. Mobile Portrait Remote Mode & Built-in macOS-Backed Chinese 9-Key IME
<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/08-mobile-portrait.png" alt="Mobile Portrait Remote Mode" width="320" /><br />
      <sub><b>Mobile Portrait Remote Mode (Compact Line Spacing)</b></sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/09-mobile-ime-9key.png" alt="Built-in Chinese 9-Key IME" width="320" /><br />
      <sub><b>Built-in Chinese 9-Key IME (macOS LM Weights + Rapid Delete)</b></sub>
    </td>
  </tr>
</table>

## Requirements

- Rust `1.95+` (Edition 2024)
- `git` on `PATH` (for the Git view)
- Optional: `copilot` CLI on `PATH` for one-click Copilot launch (`--autopilot` / `--allow-all`)
- Optional: macOS `libmecabra.dylib` (system built-in) for native Chinese IME ranking; falls back to the built-in offline dictionary on other platforms

## Build, Run & Test

```sh
# Run in development mode
cargo run

# Run unit & headless UI tests
cargo test

# Lint with Clippy
cargo clippy --all-targets -- -D warnings

# Build optimized release binary
cargo build --release
```

## macOS Packaging (`.app` & `.dmg`)

```sh
# Build dist/fun-copilot-cli.app and dist/fun-copilot-cli-0.1.2-macos.dmg
./scripts/package-macos.sh

# Build and install directly to /Applications/fun-copilot-cli.app
./scripts/package-macos.sh --install
```

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Cmd+B` | Toggle left sidebar |
| `Cmd+P` | Quick Open file (fuzzy search) |
| `Cmd+F` | Search inside terminal |
| `Cmd+T` / `Cmd+W` | New / close session |
| `Cmd+[` / `Cmd+]` | Previous / next session |
| `Cmd+Shift+T` / `Cmd+Shift+G` / `Cmd+Shift+E` | Switch to Terminal / Git / Files view |
| `Cmd++` / `Cmd+-` / `Cmd+0` | Zoom terminal font size / reset |
| `Cmd+S` | Save active file in Files view |

## Project Structure

- `src/app.rs` & `src/main.rs` — Top-level `AgentConsoleApp`, global shortcuts, view linkage, and entry point.
- `src/model.rs` — `Project`, `Session`, `PanelLayout`, `WorkspaceState`, and atomic JSON persistence.
- `src/theme.rs` — Dark/Light design tokens, font loading (JetBrains Mono / CJK / Symbols), and splitters.
- `src/terminal.rs` — PTY session lifecycle (`portable-pty` + `vt100`), activity detection, and Copilot launch commands.
- `src/git.rs` — Async Git repository inspection, commit graph, side-by-side diff, and working-tree actions.
- `src/files/` — File tree (`mod.rs`), syntax highlighting (`highlight.rs`), Markdown (`markdown.rs`), and Mermaid/SVG/HTML rendering (`diagram.rs`).
- `src/ui/` — UI views (`sidebar.rs`, `terminal_view.rs`, `composer.rs`, `git_view.rs`, `files_view.rs`, `modals.rs`, `mobile_ui.rs`, `mobile_ime.rs`, `macos_ime.rs`).
- `scripts/package-macos.sh` — Release build, icon generation, ad-hoc signing, `.app` & `.dmg` packaging script.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
