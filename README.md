# fun-copilot-cli

**中文** | [English](README.en.md)

一款使用原生 Rust（`eframe` / `egui`）打造的桌面与手机竖屏双模 AI 研发工作台，围绕 **GitHub Copilot CLI** 构建，集成多项目 PTY 终端、多模态输入栏、Git 三栏审查与提交、多标签代码编辑/富文档预览，以及面向远程控屏场景的手机竖屏模式与 macOS 原生中文输入法引擎。

---

## 核心特性

- **多项目与多会话工作台**：左侧可折叠项目分组（支持 `⌘B` 折叠、拖拽排序、实时搜索、基于 Copilot CLI `OSC 9;4` 进度信号与交互菜单检测的三态圆环状态指示：就绪 / 处理中 / 选择中），切换项目自动同步 Terminal / Git / Files，状态持久化至 `~/.config/fun-copilot-cli/workspace.json`。
- **交互式 PTY 终端与多模态输入栏**：
  - 基于 `portable-pty` + `vt100` 的真实本地 Shell，完整支持 ANSI 色彩、`⌘F` 终端内搜索、`⌘+Click` 链接与文件路径跳转、右键智能粘贴（自动导出剪贴板 PNG/TIFF 截图）及文件拖放。
  - 底部豆包风格多模态输入栏，支持截图缩略图预览、文件标签 Chip、Lightbox 放大查看，以及 `/` 斜杠指令自动补全（内置 41 个 Copilot CLI 常用命令并自动发现 `~/.copilot/skills` 自定义 Skills）。
  - 自动检测并隐藏 Copilot CLI 重复的底部输入框行，同时保留原生的仓库状态行与底部模型/上下文状态栏。
- **Git 三栏工作台与左右对比**：
  - 异步后台加载分支/标签树、提交图谱、单子目录自动折叠的变更文件树与工作区本地变更，避免大仓库卡顿。
  - 支持双击全屏左右文本对比弹窗（增删分色 + 行内字符级差异高亮 + Hunk 上下跳转）以及本地 Stage / Unstage / Discard / Commit 全流程。
- **Files 双栏编辑器与富文档预览**：
  - 懒加载目录树（带 Git 状态角标）、多标签语法高亮编辑器与 `⌘P` 模糊快速跳转（Quick Open）。
  - 支持超大文件虚拟化只读浏览、Markdown 实时渲染预览、内置 **Mermaid**（`mermaid-rs-renderer`）与 **SVG**（`resvg`）图表渲染、HTML 无头浏览器预览及常见位图预览（PNG / JPEG / GIF / WebP）。
- **手机竖屏远程模式与内置中文输入法**：
  - 一键切换为逆时针旋转 90° 的 390pt iOS 极简风竖屏界面，适配 UU 远程 / Parsec 等手机远控 Mac 场景。
  - 紧凑对话行间距（同屏多显示约 25% 内容）、单指触控滚屏、1/2/3/4 编号选项快捷选择器与右上角 `⋯` 菜单。
  - 内置 **中文 9 键 / 26 键 / 英文 / 数字符号** 软键盘：macOS 下动态桥接系统原生 `libmecabra.dylib` 语言模型权重实现高频字词与整句精准联想，支持长按 `⌫` 两段加速快删；非 macOS 自动回退离线词库。
- **深色 / 浅色双主题**：苹果风格深色与柔和浅色主题一键切换，支持 JetBrains Mono 及 macOS 中文/符号字体回退。

---

## 界面预览

### 1. 桌面端深色主题与多模态终端工作台
![桌面端深色主题主界面](docs/screenshots/01-desktop-terminal-dark.png)

### 2. 桌面端柔和浅色主题
![桌面端浅色主题](docs/screenshots/02-desktop-light-theme.png)

### 3. Git 三栏工作台（分支 / 提交历史 / 变更文件树 / Diff）
![Git 三栏工作台](docs/screenshots/03-git-workbench.png)

### 4. Git 全屏左右文本对比视图（行内字符级差异高亮）
![Git 左右文本对比](docs/screenshots/04-git-side-by-side-diff.png)

### 5. Files 双栏代码编辑器（语法高亮与多标签）
![Files 代码编辑器](docs/screenshots/05-files-code-editor.png)

### 6. Files Markdown 实时渲染预览
![Files Markdown 预览](docs/screenshots/06-files-markdown-preview.png)

### 7. `⌘P` Quick Open 文件模糊搜索
![Quick Open 文件模糊搜索](docs/screenshots/07-quick-open.png)

### 8. 手机竖屏远程模式 & 内置 macOS 词库中文 9 键输入法
<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/08-mobile-portrait.png" alt="手机竖屏远程模式" width="320" /><br />
      <sub><b>手机竖屏远程模式（紧凑行间距与快捷操作栏）</b></sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/09-mobile-ime-9key.png" alt="手机竖屏内置中文 9 键输入法" width="320" /><br />
      <sub><b>内置中文 9 键输入法（macOS 高频词库 + 长按快删）</b></sub>
    </td>
  </tr>
</table>

---

## 环境要求

- Rust `1.95+`（Edition 2024）
- `git` 位于 `PATH` 中（Git 视图依赖）
- 可选：`copilot` CLI 位于 `PATH` 中，用于一键启动 Copilot 会话（支持 `--autopilot` / `--allow-all`）
- 可选：macOS 系统自带 `/usr/lib/libmecabra.dylib`（手机输入法原生高频词库，其他平台自动回退内置词库）

## 编译、运行与测试

```sh
# 开发模式运行
cargo run

# 运行全部单元测试与无头 UI 测试
cargo test

# Clippy 静态检查
cargo clippy --all-targets -- -D warnings

# 编译 Release 优化版本
cargo build --release
```

## macOS 打包（`.app` 与 `.dmg`）

```sh
# 生成 dist/fun-copilot-cli.app 与 dist/fun-copilot-cli-0.1.2-macos.dmg
./scripts/package-macos.sh

# 打包并直接安装至 /Applications/fun-copilot-cli.app
./scripts/package-macos.sh --install
```

## 常用快捷键

| 快捷键 | 功能 |
| --- | --- |
| `⌘B` | 折叠 / 展开左侧导航栏 |
| `⌘P` | Quick Open 文件模糊搜索 |
| `⌘F` | 终端内文本搜索 |
| `⌘T` / `⌘W` | 新建 / 关闭当前会话 |
| `⌘[` / `⌘]` | 切换到上一个 / 下一个会话 |
| `⌘⇧T` / `⌘⇧G` / `⌘⇧E` | 切换 Terminal / Git / Files 视图 |
| `⌘+` / `⌘-` / `⌘0` | 放大 / 缩小 / 重置终端字号 |
| `⌘S` | 保存 Files 视图当前打开的文件 |

## 项目结构

- `src/app.rs` & `src/main.rs` — 顶层 `AgentConsoleApp` 状态管理、全局快捷键、视图联动与程序入口
- `src/model.rs` — `Project`、`Session`、`PanelLayout`、`WorkspaceState` 及原子 JSON 持久化
- `src/theme.rs` — 深/浅色设计 Token、字体加载（JetBrains Mono / 中文 / 符号字体回退）与分割线组件
- `src/terminal.rs` — PTY 会话生命周期（`portable-pty` + `vt100`）、活跃态检测与 Copilot 启动命令构建
- `src/git.rs` — 异步 Git 仓库读取、分支/提交树、左右 Diff 解析与本地工作区操作
- `src/files/` — 懒加载文件树（`mod.rs`）、语法高亮（`highlight.rs`）、Markdown 渲染（`markdown.rs`）与 Mermaid/SVG/HTML 预览（`diagram.rs`）
- `src/ui/` — 模块化界面视图（`sidebar.rs`、`terminal_view.rs`、`composer.rs`、`git_view.rs`、`files_view.rs`、`modals.rs`、`mobile_ui.rs`、`mobile_ime.rs`、`macos_ime.rs`）
- `scripts/package-macos.sh` — Release 构建、应用图标生成、ad-hoc 签名及 `.app` / `.dmg` 打包脚本

## 开源协议

本项目基于 [Apache License 2.0](LICENSE) 开源。

