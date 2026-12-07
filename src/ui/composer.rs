use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::{
    Align, Align2, Area, Color32, ColorImage, CornerRadius, FontId, Frame, Id, Key, Layout, Margin,
    Order, RichText, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2,
    vec2,
};

use crate::theme::{self, Icon};

const MAX_TEXTURE_SIDE: u32 = 2048;
const MAX_COMPOSER_HISTORY: usize = 100;
static CLIPBOARD_IMAGE_COUNTER: AtomicU64 = AtomicU64::new(1);

fn is_paste_modifier(modifiers: egui::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.mac_cmd && !modifiers.ctrl && !modifiers.alt
    } else {
        modifiers.ctrl && !modifiers.alt
    }
}

fn is_paste_event(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Paste(_) | egui::Event::PasteImage(_)
    )
        || matches!(
            event,
            egui::Event::Key {
                key: Key::V,
                pressed: true,
                modifiers,
                ..
            } if is_paste_modifier(*modifiers)
        )
}

pub(crate) fn consume_paste_events(ctx: &egui::Context) {
    ctx.input_mut(|i| i.events.retain(|event| !is_paste_event(event)));
}

pub(crate) fn next_clipboard_image_temp_path() -> PathBuf {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let sequence = CLIPBOARD_IMAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("copilot-paste-{timestamp}-{sequence}.png"))
}

pub(crate) fn save_egui_image_to_temp_png(
    image: &egui::ColorImage,
) -> Result<PathBuf, String> {
    let [width, height] = image.size;
    let width = u32::try_from(width).map_err(|error| format!("图片宽度超出范围：{error}"))?;
    let height = u32::try_from(height).map_err(|error| format!("图片高度超出范围：{error}"))?;
    if width == 0 || height == 0 {
        return Err("剪贴板图片尺寸为空".to_string());
    }

    let rgba = image
        .pixels
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect();
    let buffer = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "剪贴板图片像素数据不完整".to_string())?;
    let path = next_clipboard_image_temp_path();
    buffer
        .save_with_format(&path, image::ImageFormat::Png)
        .map_err(|error| format!("保存剪贴板图片失败：{error}"))?;
    Ok(path)
}

pub struct SlashCommand {
    pub command: String,
    pub description: String,
    pub takes_args: bool,
    pub is_skill: bool,
}

const BUILTIN_SLASH_COMMANDS: &[(&str, &str, bool)] = &[
    ("/model", "切换当前会话的 AI 模型", true),
    ("/clear", "清空当前会话并重新开始", false),
    ("/compact", "压缩上下文历史，减少 Token 占用", true),
    ("/context", "查看当前模型的上下文窗口占用", false),
    ("/usage", "查看当前会话的用量与 Token 统计", false),
    ("/plan", "切换或进入计划模式", false),
    ("/autopilot", "切换或设置自动驾驶模式", true),
    ("/allow-all", "开启全部工具与路径权限（YOLO）", true),
    ("/permissions", "切换权限审批模式", false),
    ("/review", "运行代码评审代理分析改动", false),
    ("/security-review", "扫描未提交改动或分支差异的安全漏洞", false),
    ("/rubber-duck", "请 Rubber Duck 代理独立审视当前方案", false),
    ("/diff", "查看当前目录的代码改动", false),
    ("/pr", "操作当前分支的 Pull Request", true),
    ("/resume", "切换到历史会话", true),
    ("/rename", "重命名当前会话", true),
    ("/fork", "从当前会话分叉出新会话", true),
    ("/rewind", "回退到之前的对话轮次", false),
    ("/session", "查看和管理会话", true),
    ("/worktree", "创建并切换到新的 Git Worktree", true),
    ("/init", "为当前仓库初始化 Copilot 指令", true),
    ("/instructions", "查看和开关自定义指令文件", false),
    ("/skills", "管理已安装的 Skills", true),
    ("/agent", "浏览和选择自定义 Agent", true),
    ("/mcp", "管理 MCP Server 配置", true),
    ("/plugin", "管理插件与市场", true),
    ("/lsp", "管理语言服务器配置", true),
    ("/memory", "查看或开关跨会话记忆", false),
    ("/tasks", "查看子代理、后台任务和工作流", false),
    ("/fleet", "开启并行子代理模式", true),
    ("/delegate", "将当前会话委派给云端 Agent 创建 PR", true),
    ("/add-dir", "授权访问额外目录", true),
    ("/list-dirs", "查看已授权目录", false),
    ("/cwd", "查看或切换工作目录", true),
    ("/config", "打开或修改 CLI 配置", true),
    ("/theme", "切换颜色主题", false),
    ("/help", "显示所有交互命令帮助", false),
    ("/diagnose", "分析会话日志和权限请求", false),
    ("/changelog", "查看 Copilot CLI 更新日志", false),
    ("/version", "查看版本与更新", false),
    ("/exit", "退出 Copilot CLI", false),
];

fn all_slash_commands() -> &'static [SlashCommand] {
    static COMMANDS: OnceLock<Vec<SlashCommand>> = OnceLock::new();
    COMMANDS.get_or_init(|| {
        let mut list: Vec<SlashCommand> = BUILTIN_SLASH_COMMANDS
            .iter()
            .map(|(cmd, desc, takes_args)| SlashCommand {
                command: (*cmd).to_string(),
                description: (*desc).to_string(),
                takes_args: *takes_args,
                is_skill: false,
            })
            .collect();

        // Also include installed user skills from ~/.copilot/skills
        if let Some(home) = std::env::var_os("HOME") {
            let skills_dir = PathBuf::from(home).join(".copilot").join("skills");
            if let Ok(entries) = std::fs::read_dir(skills_dir) {
                let mut skill_names: Vec<String> = entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|ft| ft.is_dir() || ft.is_symlink()))
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|name| !name.starts_with('.'))
                    .collect();
                skill_names.sort();
                for name in skill_names {
                    let cmd = format!("/{name}");
                    if !list.iter().any(|c| c.command == cmd) {
                        list.push(SlashCommand {
                            command: cmd,
                            description: "用户自定义 Skill".to_string(),
                            takes_args: true,
                            is_skill: true,
                        });
                    }
                }
            }
        }
        list
    })
}

pub fn slash_command_query(text: &str) -> Option<&str> {
    if !text.starts_with('/') {
        return None;
    }
    if text.contains(char::is_whitespace) {
        return None;
    }
    Some(text)
}

pub fn filter_slash_commands(query: &str) -> Vec<&'static SlashCommand> {
    let q = query.to_ascii_lowercase();
    let q_no_slash = q.trim_start_matches('/');
    let commands = all_slash_commands();

    let mut prefix_matches = Vec::new();
    let mut fuzzy_matches = Vec::new();
    for item in commands {
        let cmd_lower = item.command.to_ascii_lowercase();
        if cmd_lower.starts_with(&q) {
            prefix_matches.push(item);
        } else if !q_no_slash.is_empty()
            && (cmd_lower.contains(q_no_slash)
                || item.description.to_ascii_lowercase().contains(q_no_slash))
        {
            fuzzy_matches.push(item);
        }
    }
    prefix_matches.extend(fuzzy_matches);
    prefix_matches
}

fn move_text_edit_cursor_to_end(ctx: &egui::Context, input_id: Id, text: &str) {
    if let Some(mut te_state) = egui::text_edit::TextEditState::load(ctx, input_id) {
        let char_count = text.chars().count();
        let ccursor = egui::text::CCursor::new(char_count);
        te_state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
        te_state.store(ctx, input_id);
    }
}

#[derive(Clone)]
pub enum AttachmentKind {
    Image {
        texture: Option<TextureHandle>,
        dimensions: [usize; 2],
        load_error: Option<String>,
    },
    File,
}

#[derive(Clone)]
pub struct ComposerAttachment {
    pub id: u64,
    pub path: PathBuf,
    pub display_name: String,
    pub kind: AttachmentKind,
}

#[derive(Clone, Default)]
pub struct ComposerState {
    pub collapsed: bool,
    pub text: String,
    history: Vec<String>,
    history_index: Option<usize>,
    history_draft: String,
    pub attachments: Vec<ComposerAttachment>,
    pub lightbox_id: Option<u64>,
    pub focus_requested: bool,
    pub next_id: u64,
    pub hidden_tui_rows: u16,
    pub slash_selected: usize,
    pub slash_dismissed: bool,
    pub last_slash_text: String,
}

pub struct ComposerOutput {
    pub submit_payload: Option<String>,
    pub has_focus: bool,
}

pub fn is_previewable_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
}

impl ComposerState {
    pub fn remember_submitted_text(&mut self) {
        let text = self.text.trim();
        if text.is_empty() {
            return;
        }
        if self.history.last().is_some_and(|last| last == text) {
            self.history_index = None;
            self.history_draft.clear();
            return;
        }
        if self.history.len() == MAX_COMPOSER_HISTORY {
            self.history.remove(0);
        }
        self.history.push(text.to_string());
        self.history_index = None;
        self.history_draft.clear();
    }

    fn navigate_history(&mut self, older: bool) -> bool {
        if older {
            if self.history.is_empty() {
                return false;
            }
            let index = match self.history_index {
                Some(0) => return true,
                Some(index) => index - 1,
                None => {
                    self.history_draft.clone_from(&self.text);
                    self.history.len() - 1
                }
            };
            self.history_index = Some(index);
            self.text.clone_from(&self.history[index]);
        } else if let Some(index) = self.history_index {
            if index + 1 < self.history.len() {
                self.history_index = Some(index + 1);
                self.text.clone_from(&self.history[index + 1]);
            } else {
                self.history_index = None;
                self.text.clone_from(&self.history_draft);
                self.history_draft.clear();
            }
        } else {
            return false;
        }
        true
    }

    pub fn desired_height(&self) -> f32 {
        if self.collapsed {
            return if theme::is_mobile_mode() { 38.0 } else { 32.0 };
        }
        let strip_h = if self.attachments.is_empty() {
            0.0
        } else {
            78.0
        };
        let extra_lines = self.text.lines().count().saturating_sub(2).min(3) as f32;
        let base_h = if theme::is_mobile_mode() { 114.0 } else { 106.0 };
        base_h + strip_h + extra_lines * 18.0
    }

    pub fn add_path(&mut self, ctx: &egui::Context, path: PathBuf, is_temp_paste: bool) {
        if !is_temp_paste && self.attachments.iter().any(|a| a.path == path) {
            self.collapsed = false;
            self.focus_requested = true;
            return;
        }
        self.next_id += 1;
        let id = self.next_id;
        let display_name = if is_temp_paste {
            format!("截图 #{id}.png")
        } else {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| path.display().to_string())
        };

        let kind = if is_previewable_image(&path) {
            match decode_image_for_composer(&path) {
                Ok((color_img, dims)) => {
                    let tex = ctx.load_texture(
                        format!("composer-att-{id}"),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    AttachmentKind::Image {
                        texture: Some(tex),
                        dimensions: dims,
                        load_error: None,
                    }
                }
                Err(err) => AttachmentKind::Image {
                    texture: None,
                    dimensions: [0, 0],
                    load_error: Some(err),
                },
            }
        } else {
            AttachmentKind::File
        };

        self.attachments.push(ComposerAttachment {
            id,
            path,
            display_name,
            kind,
        });
        self.collapsed = false;
        self.focus_requested = true;
    }

    pub fn remove_attachment(&mut self, id: u64) {
        self.attachments.retain(|a| a.id != id);
        if self.lightbox_id == Some(id) {
            self.lightbox_id = None;
        }
    }

    pub fn build_payload(&self, format_path: impl Fn(&Path) -> String) -> Option<String> {
        let paths: Vec<String> = self
            .attachments
            .iter()
            .map(|a| format_path(&a.path))
            .filter(|s| !s.is_empty())
            .collect();
        let text = self.text.trim();
        match (paths.is_empty(), text.is_empty()) {
            (true, true) => None,
            (false, true) => Some(paths.join(" ")),
            (true, false) => Some(text.to_string()),
            (false, false) => Some(format!("{} {text}", paths.join(" "))),
        }
    }

    pub fn clear_draft(&mut self) {
        self.text.clear();
        self.attachments.clear();
        self.lightbox_id = None;
        self.slash_selected = 0;
        self.slash_dismissed = false;
        self.last_slash_text.clear();
        self.history_index = None;
        self.history_draft.clear();
    }
}

fn cursor_is_on_first_line(ctx: &egui::Context, input_id: Id, text: &str) -> bool {
    let Some(state) = egui::text_edit::TextEditState::load(ctx, input_id) else {
        return text.is_empty();
    };
    let Some(cursor) = state.cursor.char_range() else {
        return text.is_empty();
    };
    !text
        .chars()
        .take(cursor.primary.index.into())
        .any(|character| character == '\n')
}

pub(super) fn handle_history_navigation(
    ctx: &egui::Context,
    state: &mut ComposerState,
    input_id: Id,
    input_focused: bool,
    slash_popup_open: bool,
) {
    if !input_focused || slash_popup_open {
        return;
    }
    let at_first_line = cursor_is_on_first_line(ctx, input_id, &state.text);
    let direction = ctx.input_mut(|input| {
        if input.events.iter().any(|event| matches!(event, egui::Event::Ime(_))) {
            return None;
        }
        if at_first_line && input.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
            Some(true)
        } else if state.history_index.is_some()
            && input.consume_key(egui::Modifiers::NONE, Key::ArrowDown)
        {
            Some(false)
        } else {
            None
        }
    });
    if let Some(older) = direction
        && state.navigate_history(older)
    {
        state.slash_dismissed = false;
        state.last_slash_text = state.text.clone();
        move_text_edit_cursor_to_end(ctx, input_id, &state.text);
    }
}

fn decode_image_for_composer(path: &Path) -> Result<(ColorImage, [usize; 2]), String> {
    let img = image::open(path).map_err(|e| format!("图片解码失败：{e}"))?;
    let orig_dims = [img.width() as usize, img.height() as usize];
    let resized = if img.width() > MAX_TEXTURE_SIDE || img.height() > MAX_TEXTURE_SIDE {
        img.resize(
            MAX_TEXTURE_SIDE,
            MAX_TEXTURE_SIDE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Ok((color_image, orig_dims))
}

#[allow(clippy::too_many_arguments)]
pub fn render_composer(
    ui: &mut Ui,
    state: &mut ComposerState,
    session_salt: (usize, usize),
    input_id: Id,
    modal_open: bool,
    format_path: impl Fn(&Path) -> String,
    read_clipboard_text: impl Fn() -> Option<String>,
    save_clipboard_image: impl Fn() -> Option<PathBuf>,
) -> ComposerOutput {
    let mut output = ComposerOutput {
        submit_payload: None,
        has_focus: false,
    };

    if state.collapsed {
        let mobile = theme::is_mobile_mode();
        Frame::new()
            .fill(theme::bg_surface())
            .inner_margin(Margin::symmetric(12, if mobile { 7 } else { 4 }))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let badge = if state.attachments.is_empty() {
                        String::new()
                    } else {
                        format!(" · {} 个待发附件", state.attachments.len())
                    };
                    let btn = ui.add(
                        egui::Button::new(
                            RichText::new(format!(
                                "⌃ 展开输入栏（支持截图预览与文件拖拽）{badge}"
                            ))
                            .size(if mobile { 12.5 } else { 11.5 })
                            .color(theme::text_secondary()),
                        )
                        .fill(Color32::TRANSPARENT)
                        .frame(false),
                    );
                    if btn.clicked() {
                        state.collapsed = false;
                        state.focus_requested = true;
                    }
                });
            });
        return output;
    }

    let input_had_focus = ui.ctx().memory(|m| m.has_focus(input_id));
    let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

    // Reset slash-dismissed state whenever the input text changes
    if state.text != state.last_slash_text {
        state.slash_dismissed = false;
        state.slash_selected = 0;
        state.last_slash_text = state.text.clone();
    }

    let slash_matches: Vec<&'static SlashCommand> = if !modal_open && !state.slash_dismissed {
        slash_command_query(&state.text)
            .map(filter_slash_commands)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let slash_popup_open = !slash_matches.is_empty() && (input_had_focus || state.focus_requested);
    if !slash_matches.is_empty() && state.slash_selected >= slash_matches.len() {
        state.slash_selected = slash_matches.len() - 1;
    }

    // Intercept slash-menu navigation & Enter (without Shift) before TextEdit consumes them
    let mut trigger_submit = false;
    let mut trigger_paste_image = false;
    let mut apply_slash_completion: Option<&'static SlashCommand> = None;
    if !modal_open && input_had_focus {
        ui.ctx().input_mut(|i| {
            let ime_active = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Ime(_)));

            if slash_popup_open && !ime_active {
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                    state.slash_selected = (state.slash_selected + 1) % slash_matches.len();
                } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                    state.slash_selected = if state.slash_selected == 0 {
                        slash_matches.len() - 1
                    } else {
                        state.slash_selected - 1
                    };
                } else if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                    state.slash_dismissed = true;
                } else if i.consume_key(egui::Modifiers::NONE, Key::Tab) {
                    apply_slash_completion = Some(slash_matches[state.slash_selected]);
                }
            }

            if !ime_active
                && !i.modifiers.shift
                && !i.modifiers.ctrl
                && !i.modifiers.mac_cmd
                && !i.modifiers.alt
                && i.consume_key(egui::Modifiers::NONE, Key::Enter)
            {
                if slash_popup_open {
                    let chosen = slash_matches[state.slash_selected];
                    if state.text == chosen.command {
                        trigger_submit = true;
                    } else {
                        apply_slash_completion = Some(chosen);
                    }
                } else {
                    trigger_submit = true;
                }
            }
        });
    }
    handle_history_navigation(
        ui.ctx(),
        state,
        input_id,
        input_had_focus,
        slash_popup_open,
    );

    let paste_image = (!modal_open)
        .then(|| {
            ui.ctx().input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::PasteImage(image) => Some(image.clone()),
                    _ => None,
                })
            })
        })
        .flatten();
    let paste_shortcut_pressed = !modal_open
        && ui
            .ctx()
            .input(|i| {
                (i.key_pressed(Key::V) && is_paste_modifier(i.modifiers))
                    || i.events.iter().any(is_paste_event)
            });
    if let Some(image) = paste_image {
        match save_egui_image_to_temp_png(&image) {
            Ok(img_path) => state.add_path(ui.ctx(), img_path, true),
            Err(error) => eprintln!("{error}"),
        }
        consume_paste_events(ui.ctx());
    } else if paste_shortcut_pressed && let Some(img_path) = save_clipboard_image() {
        state.add_path(ui.ctx(), img_path, true);
        consume_paste_events(ui.ctx());
    }

    if let Some(chosen) = apply_slash_completion {
        state.text = if chosen.takes_args {
            format!("{} ", chosen.command)
        } else {
            chosen.command.clone()
        };
        state.last_slash_text = state.text.clone();
        state.slash_dismissed = true;
        state.focus_requested = true;
        move_text_edit_cursor_to_end(ui.ctx(), input_id, &state.text);
    }

    let border_color = if hovering_files || input_had_focus {
        theme::accent()
    } else {
        theme::border_strong()
    };

    let composer_frame = Frame::new()
        .fill(theme::bg_terminal())
        .inner_margin(Margin {
            left: 12,
            right: 12,
            top: 4,
            bottom: 8,
        })
        .show(ui, |ui| {
            Frame::new()
                .fill(theme::bg_elevated())
                .stroke(Stroke::new(1.0, border_color))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());

                    // 1. Attachment preview strip (thumbnails + file chips)
                    if !state.attachments.is_empty() {
                        render_attachment_strip(ui, state, session_salt);
                        ui.add_space(6.0);
                    }

                    // 2. Multiline text input
                    let mut resp_opt = None;
                    ScrollArea::vertical()
                        .id_salt(("composer-text-scroll", session_salt))
                        .max_height(88.0)
                        .show(ui, |ui| {
                            let resp = ui.add(
                                TextEdit::multiline(&mut state.text)
                                    .id(input_id)
                                    .frame(Frame::NONE)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .font(FontId::proportional(13.0))
                                    .hint_text(
                                        "输入消息、粘贴截图 (⌘V / 右键) 或拖入文件... (Enter 发送，Shift+Enter 换行)",
                                    ),
                            );
                            if state.focus_requested {
                                resp.request_focus();
                                state.focus_requested = false;
                            }
                            if resp.secondary_clicked() {
                                if let Some(text) = read_clipboard_text().filter(|t| !t.is_empty())
                                {
                                    state.text.push_str(&text);
                                } else {
                                    trigger_paste_image = true;
                                }
                                resp.request_focus();
                            }
                            resp_opt = Some(resp);
                        });

                    if let Some(resp) = resp_opt {
                        output.has_focus = resp.has_focus();
                    }

                    ui.add_space(4.0);

                    // 3. Bottom action bar
                    let mobile = theme::is_mobile_mode();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("+ 图片/文件")
                                        .size(if mobile { 12.0 } else { 11.5 })
                                        .color(theme::text_primary()),
                                )
                                .min_size(vec2(0.0, if mobile { 28.0 } else { 22.0 }))
                                .fill(theme::bg_surface())
                                .stroke(Stroke::new(1.0, theme::border()))
                                .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                            )
                            .on_hover_text("选择本地图片或文件加入预览栏")
                            .clicked()
                            && let Some(files) = rfd::FileDialog::new().pick_files()
                        {
                            for path in files {
                                state.add_path(ui.ctx(), path, false);
                            }
                        }

                        if !mobile
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("粘贴截图")
                                            .size(11.5)
                                            .color(theme::text_primary()),
                                    )
                                    .fill(theme::bg_surface())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                )
                                .on_hover_text("将剪贴板中的截图加入预览栏")
                                .clicked()
                        {
                            trigger_paste_image = true;
                        }

                        if !state.attachments.is_empty() {
                            ui.label(
                                RichText::new(format!("{} 个附件", state.attachments.len()))
                                    .size(11.0)
                                    .color(theme::accent()),
                            );
                        } else if !mobile {
                            ui.label(
                                RichText::new("Enter 发送 · Shift+Enter 换行")
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let can_send = !state.text.trim().is_empty()
                                || !state.attachments.is_empty();
                            let send_text_color = if can_send {
                                Color32::WHITE
                            } else {
                                theme::text_secondary()
                            };
                            let send_fill = if can_send {
                                theme::accent()
                            } else {
                                theme::bg_inset()
                            };
                            let send_stroke = if can_send {
                                Stroke::NONE
                            } else {
                                Stroke::new(1.0, theme::border())
                            };
                            if ui
                                .add_enabled(
                                    can_send,
                                    egui::Button::new(
                                        RichText::new("发送 ↑")
                                            .size(if mobile { 13.0 } else { 12.0 })
                                            .strong()
                                            .color(send_text_color),
                                    )
                                    .min_size(vec2(
                                        if mobile { 68.0 } else { 0.0 },
                                        if mobile { 28.0 } else { 22.0 },
                                    ))
                                    .fill(send_fill)
                                    .stroke(send_stroke)
                                    .corner_radius(CornerRadius::same(8)),
                                )
                                .clicked()
                            {
                                trigger_submit = true;
                            }

                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⌄ 收起")
                                            .size(if mobile { 12.0 } else { 11.5 })
                                            .color(theme::text_muted()),
                                    )
                                    .min_size(vec2(0.0, if mobile { 28.0 } else { 22.0 }))
                                    .fill(Color32::TRANSPARENT)
                                    .frame(false),
                                )
                                .on_hover_text("收起输入栏，扩大终端可视区域")
                                .clicked()
                            {
                                state.collapsed = true;
                            }
                        });
                    });
                });
        });

    // Floating slash-command autocomplete popup anchored right above the composer
    let active_slash_matches: Vec<&'static SlashCommand> =
        if !modal_open && !state.slash_dismissed && (output.has_focus || input_had_focus) {
            slash_command_query(&state.text)
                .map(filter_slash_commands)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
    if !active_slash_matches.is_empty()
        && let Some(clicked_cmd) = render_slash_command_popup(
            ui.ctx(),
            ui.scope_id(),
            session_salt,
            composer_frame.response.rect,
            &active_slash_matches,
            state.slash_selected.min(active_slash_matches.len() - 1),
        )
    {
        state.text = if clicked_cmd.takes_args {
            format!("{} ", clicked_cmd.command)
        } else {
            clicked_cmd.command.clone()
        };
        state.last_slash_text = state.text.clone();
        state.slash_dismissed = true;
        state.focus_requested = true;
        move_text_edit_cursor_to_end(ui.ctx(), input_id, &state.text);
    }

    if trigger_paste_image && let Some(img_path) = save_clipboard_image() {
        state.add_path(ui.ctx(), img_path, true);
    }

    if trigger_submit && let Some(payload) = state.build_payload(format_path) {
        state.remember_submitted_text();
        output.submit_payload = Some(payload);
        state.clear_draft();
    }

    if state.lightbox_id.is_some() {
        render_lightbox_modal(ui.ctx(), ui.scope_id(), state, session_salt);
    }

    output
}

fn render_slash_command_popup(
    ctx: &egui::Context,
    scope_id: Id,
    session_salt: (usize, usize),
    composer_rect: egui::Rect,
    matches: &[&'static SlashCommand],
    selected_idx: usize,
) -> Option<&'static SlashCommand> {
    let row_h = 26.0;
    let header_h = 22.0;
    let visible_rows = matches.len().min(8) as f32;
    let list_h = visible_rows * row_h;
    let popup_h = list_h + header_h + 14.0;
    let popup_w = (composer_rect.width() - 24.0).clamp(280.0, 520.0);
    let pos = pos2(
        composer_rect.min.x + 12.0,
        (composer_rect.min.y - popup_h - 4.0).max(8.0),
    );

    let mut chosen: Option<&'static SlashCommand> = None;

    Area::new(scope_id.with(("composer-slash-popup", session_salt)))
        .fixed_pos(pos)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_elevated())
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width(popup_w - 16.0);
                    ScrollArea::vertical()
                        .id_salt(("composer-slash-scroll", session_salt))
                        .max_height(list_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                            for (idx, item) in matches.iter().enumerate() {
                                let is_selected = idx == selected_idx;
                                let (row_rect, resp) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), row_h),
                                    Sense::click(),
                                );
                                if is_selected {
                                    resp.scroll_to_me(None);
                                }
                                let bg = if is_selected {
                                    theme::accent_bg()
                                } else if resp.hovered() {
                                    theme::bg_hover()
                                } else {
                                    Color32::TRANSPARENT
                                };
                                if bg != Color32::TRANSPARENT {
                                    ui.painter().rect_filled(
                                        row_rect,
                                        CornerRadius::same(6),
                                        bg,
                                    );
                                }
                                let cmd_color = if is_selected {
                                    theme::accent()
                                } else {
                                    theme::text_primary()
                                };
                                ui.painter().text(
                                    pos2(row_rect.min.x + 8.0, row_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    &item.command,
                                    FontId::monospace(12.0),
                                    cmd_color,
                                );
                                let desc_x = row_rect.min.x + 158.0;
                                let desc_label = if item.is_skill {
                                    format!("[Skill] {}", item.description)
                                } else {
                                    item.description.clone()
                                };
                                ui.painter().text(
                                    pos2(desc_x, row_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    desc_label,
                                    FontId::proportional(11.5),
                                    theme::text_secondary(),
                                );
                                if resp.clicked() {
                                    chosen = Some(*item);
                                }
                            }
                        });

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "共 {} 个指令 · ↑↓ 选择 · Tab / Enter 补全 · Esc 关闭",
                            matches.len()
                        ))
                        .size(10.5)
                        .color(theme::text_muted()),
                    );
                });
        });

    chosen
}

fn render_attachment_strip(ui: &mut Ui, state: &mut ComposerState, session_salt: (usize, usize)) {
    let mut remove_id: Option<u64> = None;
    let mut open_lightbox: Option<u64> = None;

    ScrollArea::horizontal()
        .id_salt(("composer-att-strip", session_salt))
        .max_height(72.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                for att in &state.attachments {
                    match &att.kind {
                        AttachmentKind::Image {
                            texture,
                            dimensions,
                            load_error,
                        } => {
                            let card_size = vec2(64.0, 64.0);
                            let (rect, resp) = ui.allocate_exact_size(card_size, Sense::click());
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(8),
                                theme::bg_inset(),
                            );
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(8),
                                Stroke::new(
                                    1.0,
                                    if resp.hovered() {
                                        theme::accent()
                                    } else {
                                        theme::border()
                                    },
                                ),
                                egui::StrokeKind::Inside,
                            );

                            if let Some(tex) = texture {
                                let inner = rect.shrink(2.0);
                                let tex_size = tex.size_vec2();
                                let aspect = if tex_size.y > 0.0 {
                                    tex_size.x / tex_size.y
                                } else {
                                    1.0
                                };
                                let draw_rect = if aspect >= 1.0 {
                                    let h = (inner.width() / aspect).min(inner.height());
                                    egui::Rect::from_center_size(
                                        inner.center(),
                                        vec2(inner.width(), h),
                                    )
                                } else {
                                    let w = (inner.height() * aspect).min(inner.width());
                                    egui::Rect::from_center_size(
                                        inner.center(),
                                        vec2(w, inner.height()),
                                    )
                                };
                                ui.painter().image(
                                    tex.id(),
                                    draw_rect,
                                    egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    "IMG",
                                    FontId::monospace(11.0),
                                    theme::text_muted(),
                                );
                            }

                            // Top-right close badge
                            let close_center = pos2(rect.max.x - 10.0, rect.min.y + 10.0);
                            let close_rect =
                                egui::Rect::from_center_size(close_center, vec2(16.0, 16.0));
                            let close_resp = ui.interact(
                                close_rect,
                                ui.scope_id().with(("att-close", session_salt, att.id)),
                                Sense::click(),
                            );
                            ui.painter().circle_filled(
                                close_center,
                                8.0,
                                if close_resp.hovered() {
                                    theme::red()
                                } else {
                                    Color32::from_rgba_unmultiplied(20, 22, 28, 210)
                                },
                            );
                            ui.painter().text(
                                close_center,
                                Align2::CENTER_CENTER,
                                "×",
                                FontId::proportional(11.5),
                                Color32::WHITE,
                            );

                            if close_resp.clicked() {
                                remove_id = Some(att.id);
                            } else if resp.clicked() && texture.is_some() {
                                open_lightbox = Some(att.id);
                            }

                            let tip = if let Some(err) = load_error {
                                format!("{}\n{err}", att.display_name)
                            } else {
                                format!(
                                    "{} ({}×{})\n点击查看大图",
                                    att.display_name, dimensions[0], dimensions[1]
                                )
                            };
                            resp.on_hover_text(tip);
                        }
                        AttachmentKind::File => {
                            Frame::new()
                                .fill(theme::bg_surface())
                                .stroke(Stroke::new(1.0, theme::border()))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                                        let (icon_rect, _) =
                                            ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                                        theme::paint_icon(
                                            ui.painter(),
                                            icon_rect,
                                            Icon::File,
                                            theme::accent(),
                                        );
                                        let name = if att.display_name.chars().count() > 24 {
                                            let prefix: String =
                                                att.display_name.chars().take(22).collect();
                                            format!("{prefix}…")
                                        } else {
                                            att.display_name.clone()
                                        };
                                        ui.label(
                                            RichText::new(name)
                                                .size(11.5)
                                                .color(theme::text_primary()),
                                        )
                                        .on_hover_text(att.path.display().to_string());
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("×")
                                                        .size(12.0)
                                                        .color(theme::text_muted()),
                                                )
                                                .fill(Color32::TRANSPARENT)
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            remove_id = Some(att.id);
                                        }
                                    });
                                });
                        }
                    }
                }
            });
        });

    if let Some(id) = remove_id {
        state.remove_attachment(id);
    } else if let Some(id) = open_lightbox {
        state.lightbox_id = Some(id);
    }
}

fn render_lightbox_modal(
    ctx: &egui::Context,
    scope_id: Id,
    state: &mut ComposerState,
    session_salt: (usize, usize),
) {
    let Some(target_id) = state.lightbox_id else {
        return;
    };
    let Some(att) = state.attachments.iter().find(|a| a.id == target_id).cloned() else {
        state.lightbox_id = None;
        return;
    };
    let AttachmentKind::Image {
        texture: Some(tex),
        dimensions,
        ..
    } = att.kind
    else {
        state.lightbox_id = None;
        return;
    };

    let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
    let mut remove = false;
    let screen = ctx.content_rect();

    // Backdrop
    Area::new(scope_id.with(("composer-lightbox-backdrop", session_salt)))
        .fixed_pos(screen.min)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(10, 12, 16, 195));
            if resp.clicked() {
                close = true;
            }
        });

    let max_w = (screen.width() * 0.82).max(280.0);
    let max_h = (screen.height() * 0.78).max(220.0);
    let tex_size = tex.size_vec2();
    let scale = (max_w / tex_size.x.max(1.0))
        .min((max_h - 46.0) / tex_size.y.max(1.0))
        .min(1.0);
    let img_size = vec2(
        (tex_size.x * scale).max(120.0),
        (tex_size.y * scale).max(80.0),
    );

    Area::new(scope_id.with(("composer-lightbox-card", session_salt)))
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .order(Order::Tooltip)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_elevated())
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_max_width(img_size.x + 8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  ({}×{})",
                                att.display_name, dimensions[0], dimensions[1]
                            ))
                            .size(12.5)
                            .strong()
                            .color(theme::text_primary()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("× 关闭").clicked() {
                                close = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("移除附件")
                                            .size(11.5)
                                            .color(theme::red()),
                                    )
                                    .fill(theme::red_bg())
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                )
                                .clicked()
                            {
                                remove = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.image((tex.id(), img_size));
                });
        });

    if remove {
        state.remove_attachment(target_id);
    } else if close {
        state.lightbox_id = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_platform_paste_modifier() {
        let paste_modifiers = if cfg!(target_os = "macos") {
            egui::Modifiers {
                mac_cmd: true,
                ..Default::default()
            }
        } else {
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            }
        };
        assert!(is_paste_modifier(paste_modifiers));
        assert!(!is_paste_modifier(egui::Modifiers::NONE));
        assert!(is_paste_event(&egui::Event::Paste(String::new())));
    }

    #[test]
    fn command_v_routes_image_clipboard_to_composer_without_text_edit_focus() {
        use std::cell::Cell;

        let ctx = egui::Context::default();
        let mut state = ComposerState::default();
        let paste_modifiers = if cfg!(target_os = "macos") {
            egui::Modifiers {
                mac_cmd: true,
                ..Default::default()
            }
        } else {
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            }
        };
        let mut raw_input = egui::RawInput::default();
        raw_input.events.push(egui::Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed: true,
            repeat: false,
            modifiers: paste_modifiers,
        });
        let save_calls = Cell::new(0);

        let mut output = ctx.run_ui(raw_input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let input_id = ui.next_auto_id();
                render_composer(
                    ui,
                    &mut state,
                    (0, 0),
                    input_id,
                    false,
                    |path| path.display().to_string(),
                    || None,
                    || {
                        save_calls.set(save_calls.get() + 1);
                        Some(PathBuf::from("/tmp/composer-command-v-test.png"))
                    },
                );
            });
        });
        output.textures_delta.clear();

        assert_eq!(save_calls.get(), 1);
        assert_eq!(state.attachments.len(), 1);
        assert_eq!(
            state.attachments[0].path,
            PathBuf::from("/tmp/composer-command-v-test.png")
        );
        assert!(state.text.is_empty());
    }

    #[test]
    fn paste_image_event_is_saved_and_added_as_composer_attachment() {
        let ctx = egui::Context::default();
        let mut state = ComposerState::default();
        let image = egui::ColorImage::filled([2, 2], egui::Color32::from_rgb(10, 20, 30));
        let mut raw_input = egui::RawInput::default();
        raw_input
            .events
            .push(egui::Event::PasteImage(std::sync::Arc::new(image)));

        let mut output = ctx.run_ui(raw_input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let input_id = ui.next_auto_id();
                render_composer(
                    ui,
                    &mut state,
                    (0, 0),
                    input_id,
                    false,
                    |path| path.display().to_string(),
                    || None,
                    || None,
                );
            });
        });
        output.textures_delta.clear();

        assert_eq!(state.attachments.len(), 1);
        let path = &state.attachments[0].path;
        let decoded = image::open(path).expect("pasted image should be written as PNG");
        assert_eq!((decoded.width(), decoded.height()), (2, 2));
        std::fs::remove_file(path).expect("remove temporary pasted test image");
    }

    #[test]
    fn detects_previewable_image_extensions() {
        assert!(is_previewable_image(Path::new("shot.PNG")));
        assert!(is_previewable_image(Path::new("/tmp/a/b.jpeg")));
        assert!(is_previewable_image(Path::new("demo.webp")));
        assert!(!is_previewable_image(Path::new("README.md")));
        assert!(!is_previewable_image(Path::new("main.rs")));
    }

    #[test]
    fn builds_combined_payload_from_attachments_and_text() {
        let mut state = ComposerState::default();
        assert_eq!(state.build_payload(|p| p.display().to_string()), None);

        state.text = "  分析这两张截图  ".to_string();
        assert_eq!(
            state.build_payload(|p| p.display().to_string()),
            Some("分析这两张截图".to_string())
        );

        state.attachments.push(ComposerAttachment {
            id: 1,
            path: PathBuf::from("/tmp/a b.png"),
            display_name: "a b.png".to_string(),
            kind: AttachmentKind::File,
        });
        assert_eq!(
            state.build_payload(|p| format!("'{}'", p.display())),
            Some("'/tmp/a b.png' 分析这两张截图".to_string())
        );

        state.text.clear();
        assert_eq!(
            state.build_payload(|p| format!("'{}'", p.display())),
            Some("'/tmp/a b.png'".to_string())
        );

        state.clear_draft();
        assert!(state.attachments.is_empty());
        assert!(state.text.is_empty());
    }

    #[test]
    fn filters_slash_commands_with_prefix_priority() {
        assert_eq!(slash_command_query("/"), Some("/"));
        assert_eq!(slash_command_query("/mod"), Some("/mod"));
        assert_eq!(slash_command_query("/model gpt"), None);
        assert_eq!(slash_command_query("hello /model"), None);

        let all = filter_slash_commands("/");
        assert!(all.len() >= 30);

        let mod_matches = filter_slash_commands("/mod");
        assert_eq!(mod_matches.first().map(|c| c.command.as_str()), Some("/model"));

        let rev_matches = filter_slash_commands("/review");
        assert_eq!(rev_matches.first().map(|c| c.command.as_str()), Some("/review"));
        assert!(rev_matches.iter().any(|c| c.command == "/security-review"));
    }

    #[test]
    fn composer_history_restores_the_draft_after_browsing() {
        let mut state = ComposerState {
            history: vec!["first message".to_string(), "second message".to_string()],
            text: "unsent draft".to_string(),
            ..Default::default()
        };

        assert!(state.navigate_history(true));
        assert_eq!(state.text, "second message");
        assert!(state.navigate_history(true));
        assert_eq!(state.text, "first message");
        assert!(state.navigate_history(true));
        assert_eq!(state.text, "first message");
        assert!(state.navigate_history(false));
        assert_eq!(state.text, "second message");
        assert!(state.navigate_history(false));
        assert_eq!(state.text, "unsent draft");
        assert!(!state.navigate_history(false));
    }

    #[test]
    fn arrow_keys_navigate_composer_history() {
        let ctx = egui::Context::default();
        let mut state = ComposerState {
            history: vec!["previous prompt".to_string()],
            ..Default::default()
        };
        let input_id = Id::NULL.with("composer-history-test");
        let run_key = |state: &mut ComposerState, key| {
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 200.0),
                )),
                events: vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw_input, |ui| {
                handle_history_navigation(&ctx, state, input_id, true, false);
                ui.label("history test");
            });
            output.textures_delta.clear();
        };

        run_key(&mut state, Key::ArrowUp);
        assert_eq!(state.text, "previous prompt");
        run_key(&mut state, Key::ArrowDown);
        assert!(state.text.is_empty());
        assert_eq!(state.history_index, None);
    }
}
