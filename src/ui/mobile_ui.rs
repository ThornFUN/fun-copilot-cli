use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use egui::{
    Align, Area, ClippedPrimitive, Color32, Context, CornerRadius, Event, FontId, Frame, Id, Key,
    Layout, Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit,
    TextureHandle, TextureId, Ui, Vec2, ViewportId, epaint, pos2, vec2,
};

use crate::hook_bridge::{HookApprovalSnapshot, PermissionDecision};
use crate::model::{ActiveView, Project, SessionStatus, ThemeMode, WorkspaceState};
use crate::terminal::TerminalSession;
use crate::theme;
use crate::ui::composer::{self, ComposerState};
use crate::ui::mobile_ime::{self, ImeEvent, MobileImeState};
use crate::ui::terminal_view;

pub const TARGET_PHONE_WIDTH: f32 = 390.0;
pub const MOBILE_HEADER_HEIGHT: f32 = 54.0;
pub const MOBILE_BOTTOM_DOCK_HEIGHT: f32 = 118.0;
pub const MOBILE_FONT_STEP: f32 = 1.0;

pub fn ios_bg() -> Color32 {
    match theme::current_mode() {
        ThemeMode::Light => Color32::from_rgb(0xf2, 0xf2, 0xf7),
        ThemeMode::Dark => Color32::from_rgb(0x00, 0x00, 0x00),
    }
}

pub fn ios_panel() -> Color32 {
    match theme::current_mode() {
        ThemeMode::Light => Color32::from_rgb(0xff, 0xff, 0xff),
        ThemeMode::Dark => Color32::from_rgb(0x1c, 0x1c, 0x1e),
    }
}

pub fn ios_line() -> Color32 {
    match theme::current_mode() {
        ThemeMode::Light => Color32::from_rgb(0xe5, 0xe5, 0xea),
        ThemeMode::Dark => Color32::from_rgb(0x38, 0x38, 0x3a),
    }
}

pub fn ios_text() -> Color32 {
    match theme::current_mode() {
        ThemeMode::Light => Color32::from_rgb(0x1c, 0x1c, 0x1e),
        ThemeMode::Dark => Color32::from_rgb(0xf2, 0xf2, 0xf7),
    }
}

pub fn ios_text_2() -> Color32 {
    match theme::current_mode() {
        ThemeMode::Light => Color32::from_rgb(0x6e, 0x6e, 0x73),
        ThemeMode::Dark => Color32::from_rgb(0x98, 0x98, 0x9f),
    }
}

pub fn ios_text_3() -> Color32 {
    match theme::current_mode() {
        ThemeMode::Light => Color32::from_rgb(0x9a, 0x9a, 0xa0),
        ThemeMode::Dark => Color32::from_rgb(0x63, 0x63, 0x66),
    }
}

pub fn ios_blue() -> Color32 {
    Color32::from_rgb(0x00, 0x7a, 0xff)
}

#[derive(Default)]
pub struct MobileUiState {
    pub drawer_open: bool,
    pub more_menu_open: bool,
    pub input_sheet_open: bool,
    pub composer: ComposerState,
    pub ime: MobileImeState,
    pub focus_input_requested: bool,
    pub dismissed_choice_sig: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedPromptMenu {
    pub title: String,
    pub options: Vec<String>,
    pub selected_index: usize,
    pub signature: String,
}

impl MobileUiState {
    pub fn has_overlay(&self) -> bool {
        self.drawer_open || self.more_menu_open || self.input_sheet_open
    }

    pub fn open_input_sheet(&mut self, prefill_slash: bool) {
        self.drawer_open = false;
        self.more_menu_open = false;
        self.input_sheet_open = true;
        if prefill_slash && self.composer.text.trim().is_empty() {
            self.composer.text = "/".to_string();
        }
        self.composer.slash_dismissed = false;
        self.focus_input_requested = true;
    }

    pub fn close_overlays(&mut self) {
        self.drawer_open = false;
        self.more_menu_open = false;
        self.input_sheet_open = false;
        self.ime.clear_composing();
    }
}

pub enum MobileAction {
    ExitMobileMode,
    ToggleTheme,
    SwitchView(ActiveView),
    SelectSession {
        project_idx: usize,
        session_idx: usize,
    },
    ToggleProjectCollapse(usize),
    OpenNewProjectModal,
    OpenNewSessionModal(Option<usize>),
    AdjustTerminalFont(f32),
    LaunchCopilot,
    SendTerminalBytes(&'static [u8]),
    SendDynamicTerminalBytes(Vec<u8>),
    ResolveHookApproval {
        id: u64,
        decision: PermissionDecision,
    },
    SubmitTerminalPayload(String),
}

struct QuickKeySpec {
    symbol: &'static str,
    caption: &'static str,
    bytes: &'static [u8],
}

const MOBILE_QUICK_KEYS: &[QuickKeySpec] = &[
    QuickKeySpec {
        symbol: "↑",
        caption: "上一项",
        bytes: b"\x1b[A",
    },
    QuickKeySpec {
        symbol: "↓",
        caption: "下一项",
        bytes: b"\x1b[B",
    },
    QuickKeySpec {
        symbol: "✓",
        caption: "确认",
        bytes: b"\r",
    },
    QuickKeySpec {
        symbol: "Esc",
        caption: "取消",
        bytes: b"\x1b",
    },
    QuickKeySpec {
        symbol: "Tab",
        caption: "切换",
        bytes: b"\t",
    },
];

/// iOS-style mobile portrait navbar (`390pt` logical width):
/// Left `≡` (36×36) · Centered title (`Terminal` 16px semibold) & subtitle (`会话 #3 · OsAgent` 12px) · Right `⋯` (36×36).
pub fn render_mobile_header(
    ui: &mut Ui,
    projects: &[Project],
    active_project: usize,
    active_view: ActiveView,
    mobile_ui: &mut MobileUiState,
) {
    let active_proj = projects.get(active_project);
    let proj_name = active_proj.map(|p| p.name.as_str()).unwrap_or("无项目");
    let active_sess = active_proj.and_then(|p| p.active_session());
    let sess_title = active_sess.map(|s| s.title.as_str()).unwrap_or("无会话");
    let main_title = match active_view {
        ActiveView::Terminal => "Terminal",
        ActiveView::Git => "Git",
        ActiveView::Files => "Files",
    };

    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), MOBILE_HEADER_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            Frame::new()
                .fill(ios_bg())
                .inner_margin(Margin {
                    left: 16,
                    right: 16,
                    top: 6,
                    bottom: 10,
                })
                .show(ui, |ui| {
                    let total_w = ui.available_width();
                    let side_btn = 36.0;
                    let gap = 10.0;
                    let center_w = (total_w - side_btn * 2.0 - gap * 2.0).max(80.0);

                    ui.allocate_ui_with_layout(
                        vec2(total_w, 38.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = gap;

                            // Left menu button (`≡`)
                            let menu_fill = if mobile_ui.drawer_open {
                                ios_blue()
                            } else {
                                ios_panel()
                            };
                            let menu_fg = if mobile_ui.drawer_open {
                                Color32::WHITE
                            } else {
                                ios_text()
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("≡").size(19.0).color(menu_fg),
                                    )
                                    .fill(menu_fill)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(10))
                                    .min_size(vec2(side_btn, side_btn)),
                                )
                                .clicked()
                            {
                                mobile_ui.input_sheet_open = false;
                                mobile_ui.more_menu_open = false;
                                mobile_ui.drawer_open = !mobile_ui.drawer_open;
                            }

                            // Centered title + subtitle (tapping also opens drawer)
                            let (center_rect, center_resp) =
                                ui.allocate_exact_size(vec2(center_w, 38.0), Sense::click());
                            if center_resp.clicked() {
                                mobile_ui.input_sheet_open = false;
                                mobile_ui.more_menu_open = false;
                                mobile_ui.drawer_open = true;
                            }
                            ui.scope_builder(egui::UiBuilder::new().max_rect(center_rect), |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(
                                        RichText::new(main_title)
                                            .size(16.0)
                                            .strong()
                                            .color(ios_text()),
                                    );
                                    let subtitle = format!(
                                        "{} · {}",
                                        truncate_chars(sess_title, 12),
                                        truncate_chars(proj_name, 12)
                                    );
                                    ui.label(
                                        RichText::new(subtitle).size(12.0).color(ios_text_2()),
                                    );
                                });
                            });

                            // Right more button (`⋯`)
                            let more_fill = if mobile_ui.more_menu_open {
                                ios_blue()
                            } else {
                                ios_panel()
                            };
                            let more_fg = if mobile_ui.more_menu_open {
                                Color32::WHITE
                            } else {
                                ios_text()
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⋯").size(18.0).strong().color(more_fg),
                                    )
                                    .fill(more_fill)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(10))
                                    .min_size(vec2(side_btn, side_btn)),
                                )
                                .clicked()
                            {
                                mobile_ui.drawer_open = false;
                                mobile_ui.input_sheet_open = false;
                                mobile_ui.more_menu_open = !mobile_ui.more_menu_open;
                            }
                        },
                    );
                });
        },
    );
}

/// Compact iOS-style action popover opened by the navbar `⋯` button.
pub fn render_mobile_more_menu(
    ctx: &Context,
    base_id: Id,
    top_pad: f32,
    active_project: usize,
    mobile_font_size: f32,
    mobile_ui: &mut MobileUiState,
    actions: &mut Vec<MobileAction>,
) {
    if !mobile_ui.more_menu_open {
        return;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        mobile_ui.more_menu_open = false;
        return;
    }

    let screen = ctx.content_rect();

    // Tap-outside scrim
    Area::new(base_id.with("mobile_more_scrim"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(60));
            if resp.clicked() {
                mobile_ui.more_menu_open = false;
            }
        });

    let menu_w = 228.0_f32.min(screen.width() - 32.0);
    let menu_pos = pos2(screen.right() - menu_w - 16.0, screen.top() + top_pad + 50.0);

    Area::new(base_id.with("mobile_more_popover"))
        .order(Order::Foreground)
        .fixed_pos(menu_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(ios_panel())
                .corner_radius(CornerRadius::same(14))
                .stroke(Stroke::new(1.0, ios_line()))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(55),
                })
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(menu_w - 24.0);
                    ui.spacing_mut().item_spacing.y = 8.0;

                    // Font size row
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("终端字号").size(13.5).color(ios_text()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("A+").size(13.0).color(ios_text()))
                                        .fill(ios_bg())
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(vec2(34.0, 30.0)),
                                )
                                .clicked()
                            {
                                actions.push(MobileAction::AdjustTerminalFont(MOBILE_FONT_STEP));
                            }
                            ui.label(
                                RichText::new(format!("{}", mobile_font_size.round() as i32))
                                    .size(13.0)
                                    .strong()
                                    .color(ios_text_2()),
                            );
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("A-").size(13.0).color(ios_text()))
                                        .fill(ios_bg())
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(vec2(34.0, 30.0)),
                                )
                                .clicked()
                            {
                                actions.push(MobileAction::AdjustTerminalFont(-MOBILE_FONT_STEP));
                            }
                        });
                    });

                    // Extra terminal keys row (← → S-Tab / Ctrl+C)
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let extra: &[(&str, &[u8], bool)] = &[
                            ("←", b"\x1b[D", false),
                            ("→", b"\x1b[C", false),
                            ("S-Tab", b"\x1b[Z", false),
                            ("^C", b"\x03", true),
                        ];
                        for &(label, bytes, danger) in extra {
                            let fg = if danger { theme::red() } else { ios_text() };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(label).size(12.0).color(fg))
                                        .fill(ios_bg())
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(vec2(44.0, 30.0)),
                                )
                                .clicked()
                            {
                                actions.push(MobileAction::SendTerminalBytes(bytes));
                                mobile_ui.more_menu_open = false;
                            }
                        }
                    });

                    ui.separator();

                    let full_w = ui.available_width();
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("▶  启动 Copilot CLI")
                                    .size(14.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(ios_blue())
                            .corner_radius(CornerRadius::same(10))
                            .min_size(vec2(full_w, 38.0)),
                        )
                        .clicked()
                    {
                        mobile_ui.more_menu_open = false;
                        actions.push(MobileAction::LaunchCopilot);
                    }

                    let select_active = terminal_view::is_mobile_select_mode();
                    let select_label = if select_active {
                        "✓  退出文字选择"
                    } else {
                        "选择终端文字"
                    };
                    let select_fg = if select_active {
                        ios_blue()
                    } else {
                        ios_text()
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(select_label).size(14.0).color(select_fg))
                                .fill(ios_bg())
                                .corner_radius(CornerRadius::same(10))
                                .min_size(vec2(full_w, 36.0)),
                        )
                        .clicked()
                    {
                        terminal_view::set_mobile_select_mode(!select_active);
                        mobile_ui.more_menu_open = false;
                    }

                    if ui
                        .add(
                            egui::Button::new(RichText::new("/  斜杠命令").size(14.0).color(ios_text()))
                                .fill(ios_bg())
                                .corner_radius(CornerRadius::same(10))
                                .min_size(vec2(full_w, 36.0)),
                        )
                        .clicked()
                    {
                        mobile_ui.open_input_sheet(true);
                    }

                    if ui
                        .add(
                            egui::Button::new(RichText::new("+  新建会话").size(14.0).color(ios_blue()))
                                .fill(ios_bg())
                                .corner_radius(CornerRadius::same(10))
                                .min_size(vec2(full_w, 36.0)),
                        )
                        .clicked()
                    {
                        mobile_ui.more_menu_open = false;
                        actions.push(MobileAction::OpenNewSessionModal(Some(active_project)));
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("切换深浅主题").size(14.0).color(ios_text()),
                            )
                            .fill(ios_bg())
                            .corner_radius(CornerRadius::same(10))
                            .min_size(vec2(full_w, 36.0)),
                        )
                        .clicked()
                    {
                        mobile_ui.more_menu_open = false;
                        actions.push(MobileAction::ToggleTheme);
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("退出手机模式（桌面）")
                                    .size(14.0)
                                    .color(theme::red()),
                            )
                            .fill(ios_bg())
                            .corner_radius(CornerRadius::same(10))
                            .min_size(vec2(full_w, 36.0)),
                        )
                        .clicked()
                    {
                        mobile_ui.close_overlays();
                        actions.push(MobileAction::ExitMobileMode);
                    }
                });
        });
}

/// iOS-style bottom input area (`118pt` tall in `390pt` portrait space):
/// Row 1 = white rounded-16 input pill (`输入命令或消息...`) + blue `38×38` rounded-12 paper-plane send button.
/// Row 2 = 5 equal-width rounded-12 quick keys (`↑ 上一项` / `↓ 下一项` / `✓ 确认` / `Esc 取消` / `Tab 切换`).
pub fn render_mobile_bottom_dock(
    ui: &mut Ui,
    mobile_ui: &mut MobileUiState,
    actions: &mut Vec<MobileAction>,
) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), MOBILE_BOTTOM_DOCK_HEIGHT),
        Layout::top_down(Align::Min),
        |ui| {
            Frame::new()
                .fill(ios_bg())
                .inner_margin(Margin {
                    left: 16,
                    right: 16,
                    top: 8,
                    bottom: 12,
                })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;

                    // Row 1: `.input-row` (white rounded-16 pill + `#007aff` 38×38 paper-plane send button)
                    Frame::new()
                        .fill(ios_panel())
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin {
                            left: 14,
                            right: 6,
                            top: 6,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            let row_w = ui.available_width();
                            let send_w = 38.0;
                            let field_w = (row_w - send_w - 10.0).max(100.0);

                            ui.allocate_ui_with_layout(
                                vec2(row_w, send_w),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;

                                    let has_draft = !mobile_ui.composer.text.trim().is_empty()
                                        || !mobile_ui.composer.attachments.is_empty();
                                    let display_text = if !mobile_ui.composer.text.trim().is_empty()
                                    {
                                        truncate_chars(mobile_ui.composer.text.trim(), 22)
                                    } else if !mobile_ui.composer.attachments.is_empty() {
                                        format!(
                                            "已选 {} 个附件...",
                                            mobile_ui.composer.attachments.len()
                                        )
                                    } else {
                                        "输入命令或消息...".to_string()
                                    };
                                    let text_color = if has_draft {
                                        ios_text()
                                    } else {
                                        ios_text_3()
                                    };

                                    let (field_rect, field_resp) =
                                        ui.allocate_exact_size(vec2(field_w, 34.0), Sense::click());
                                    ui.painter().text(
                                        pos2(field_rect.left(), field_rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        display_text,
                                        FontId::proportional(15.0),
                                        text_color,
                                    );
                                    if field_resp.clicked() {
                                        mobile_ui.open_input_sheet(false);
                                    }

                                    // Paper-plane send button (`38×38`, `#007aff`, radius `12`)
                                    let (send_rect, send_resp) = ui
                                        .allocate_exact_size(vec2(send_w, send_w), Sense::click());
                                    ui.painter().rect_filled(
                                        send_rect,
                                        CornerRadius::same(12),
                                        ios_blue(),
                                    );
                                    paint_paper_plane(
                                        ui.painter(),
                                        send_rect.center(),
                                        Color32::WHITE,
                                    );
                                    if send_resp.clicked() {
                                        if has_draft {
                                            if let Some(payload) = mobile_ui
                                                .composer
                                                .build_payload(
                                                    terminal_view::format_terminal_file_path,
                                                )
                                            {
                                                actions.push(MobileAction::SubmitTerminalPayload(
                                                    payload,
                                                ));
                                                mobile_ui.composer.text.clear();
                                                mobile_ui.composer.attachments.clear();
                                                mobile_ui.composer.slash_dismissed = false;
                                                mobile_ui.ime.clear_composing();
                                            }
                                        } else {
                                            mobile_ui.open_input_sheet(false);
                                        }
                                    }
                                },
                            );
                        });

                    // Row 2: `.quick` (5 equal-width buttons, gap 8px, height 38px, radius 12px)
                    let total_w = ui.available_width();
                    let gap = 8.0;
                    let count = MOBILE_QUICK_KEYS.len() as f32;
                    let key_w = ((total_w - gap * (count - 1.0)) / count).max(40.0);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for spec in MOBILE_QUICK_KEYS {
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(key_w, 38.0), Sense::click());
                            let bg = if resp.is_pointer_button_down_on() {
                                ios_line()
                            } else {
                                ios_panel()
                            };
                            ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
                            ui.painter().text(
                                pos2(rect.center().x, rect.top() + 13.0),
                                egui::Align2::CENTER_CENTER,
                                spec.symbol,
                                FontId::proportional(12.5),
                                ios_text(),
                            );
                            ui.painter().text(
                                pos2(rect.center().x, rect.bottom() - 9.5),
                                egui::Align2::CENTER_CENTER,
                                spec.caption,
                                FontId::proportional(10.0),
                                ios_text_3(),
                            );
                            if resp.clicked() {
                                actions.push(MobileAction::SendTerminalBytes(spec.bytes));
                            }
                        }
                    });
                });
        },
    );
}

fn paint_paper_plane(painter: &egui::Painter, center: Pos2, color: Color32) {
    // Matches the HTML spec SVG `<path d="m4 12 16-8-5 16-3.5-6.5L4 12z"/>` scaled to ~17×17
    let scale = 17.0 / 24.0;
    let pt = |x: f32, y: f32| {
        pos2(
            center.x + (x - 12.0) * scale,
            center.y + (y - 12.0) * scale,
        )
    };
    let pts = vec![
        pt(4.0, 12.0),
        pt(20.0, 4.0),
        pt(15.0, 20.0),
        pt(11.5, 13.5),
    ];
    painter.add(Shape::closed_line(pts, Stroke::new(1.8, color)));
}

/// Docked mobile input panel + built-in portrait soft keyboard (Chinese Pinyin + English + Symbols).
/// Keeps the upper portion of the terminal visible so the user can read Copilot output while typing.
pub fn render_mobile_input_sheet(
    ctx: &egui::Context,
    base_id: Id,
    mobile_ui: &mut MobileUiState,
    actions: &mut Vec<MobileAction>,
) {
    if !mobile_ui.input_sheet_open {
        return;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        mobile_ui.input_sheet_open = false;
        mobile_ui.ime.clear_composing();
        return;
    }

    let screen = ctx.content_rect();
    let mut close_sheet = false;

    let slash_matches = composer::slash_command_query(mobile_ui.composer.text.trim())
        .map(composer::filter_slash_commands)
        .unwrap_or_default();
    let slash_list_h = if !slash_matches.is_empty() && !mobile_ui.composer.slash_dismissed {
        (slash_matches.len().min(3) as f32 * 36.0) + 10.0
    } else {
        0.0
    };
    let attach_h = if mobile_ui.composer.attachments.is_empty() {
        0.0
    } else {
        34.0
    };
    let keyboard_h = 228.0;
    let composer_h = 116.0 + slash_list_h + attach_h;
    let total_dock_h = (composer_h + keyboard_h).min(screen.height() - MOBILE_HEADER_HEIGHT);
    let dock_top = (screen.bottom() - total_dock_h).max(MOBILE_HEADER_HEIGHT);

    // Subtle tap-to-dismiss zone over the visible upper terminal (keeps terminal readable!)
    let upper_h = (dock_top - screen.top()).max(0.0);
    if upper_h > 0.0 {
        Area::new(base_id.with("mobile-input-backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(screen.width(), upper_h), Sense::click());
                ui.painter()
                    .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(45));
                if resp.clicked() {
                    close_sheet = true;
                }
            });
    }

    let input_id = base_id.with("mobile-sheet-text-input");
    let mut submit_now = false;
    let mut pick_files = false;
    let mut remove_attach_id: Option<u64> = None;

    Area::new(base_id.with("mobile-input-sheet"))
        .order(Order::Tooltip)
        .fixed_pos(pos2(screen.left(), dock_top))
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_surface())
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .shadow(egui::Shadow {
                    offset: [0, -4],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(95),
                })
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(screen.width());
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // Composer card above the built-in keyboard
                    Frame::new()
                        .fill(theme::bg_surface())
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(screen.width() - 16.0);
                            ui.spacing_mut().item_spacing.y = 6.0;

                            // Action header row
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("+ 文件")
                                                .size(12.5)
                                                .color(theme::text_primary()),
                                        )
                                        .fill(theme::bg_inset())
                                        .stroke(Stroke::new(1.0, theme::border_strong()))
                                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                        .min_size(vec2(54.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    pick_files = true;
                                }

                                let has_text = !mobile_ui.composer.text.is_empty()
                                    || !mobile_ui.composer.attachments.is_empty()
                                    || !mobile_ui.ime.pinyin.is_empty();
                                if ui
                                    .add_enabled(
                                        has_text,
                                        egui::Button::new(
                                            RichText::new("清空")
                                                .size(12.5)
                                                .color(theme::text_secondary()),
                                        )
                                        .fill(theme::bg_inset())
                                        .stroke(Stroke::new(1.0, theme::border()))
                                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                        .min_size(vec2(46.0, 30.0)),
                                    )
                                    .clicked()
                                {
                                    mobile_ui.composer.text.clear();
                                    mobile_ui.composer.attachments.clear();
                                    mobile_ui.ime.clear_composing();
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let can_send = !mobile_ui.composer.text.trim().is_empty()
                                        || !mobile_ui.composer.attachments.is_empty()
                                        || !mobile_ui.ime.pinyin.is_empty();
                                    let send_fill = if can_send {
                                        theme::accent()
                                    } else {
                                        theme::bg_inset()
                                    };
                                    let send_fg = if can_send {
                                        Color32::WHITE
                                    } else {
                                        theme::text_muted()
                                    };
                                    if ui
                                        .add_enabled(
                                            can_send,
                                            egui::Button::new(
                                                RichText::new("发送 ↑")
                                                    .size(13.5)
                                                    .strong()
                                                    .color(send_fg),
                                            )
                                            .fill(send_fill)
                                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                            .min_size(vec2(68.0, 30.0)),
                                        )
                                        .clicked()
                                    {
                                        if let Some(raw) = mobile_ui.ime.flush_raw_pinyin() {
                                            mobile_ui.composer.text.push_str(&raw);
                                        }
                                        submit_now = true;
                                    }

                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("收起")
                                                    .size(12.5)
                                                    .color(theme::text_secondary()),
                                            )
                                            .fill(theme::bg_inset())
                                            .stroke(Stroke::new(1.0, theme::border()))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                            .min_size(vec2(46.0, 30.0)),
                                        )
                                        .clicked()
                                    {
                                        close_sheet = true;
                                    }
                                });
                            });

                            // Slash command quick picker
                            if !slash_matches.is_empty() && !mobile_ui.composer.slash_dismissed {
                                Frame::new()
                                    .fill(theme::bg_inset())
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .inner_margin(Margin::same(4))
                                    .show(ui, |ui| {
                                        ScrollArea::vertical()
                                            .id_salt("mobile-slash-list")
                                            .max_height((slash_list_h - 10.0).max(36.0))
                                            .show(ui, |ui| {
                                                for item in slash_matches.iter().take(10) {
                                                    let mut job = egui::text::LayoutJob::default();
                                                    job.append(
                                                        &item.command,
                                                        0.0,
                                                        egui::TextFormat::simple(
                                                            FontId::monospace(13.5),
                                                            theme::accent(),
                                                        ),
                                                    );
                                                    job.append(
                                                        &format!("  {}", item.description),
                                                        0.0,
                                                        egui::TextFormat::simple(
                                                            FontId::proportional(12.0),
                                                            theme::text_secondary(),
                                                        ),
                                                    );
                                                    if ui
                                                        .add(
                                                            egui::Button::new(job)
                                                                .fill(theme::bg_surface())
                                                                .stroke(Stroke::new(
                                                                    1.0,
                                                                    theme::border(),
                                                                ))
                                                                .corner_radius(CornerRadius::same(
                                                                    theme::RADIUS_SM,
                                                                ))
                                                                .min_size(vec2(
                                                                    ui.available_width(),
                                                                    32.0,
                                                                )),
                                                        )
                                                        .clicked()
                                                    {
                                                        if item.takes_args {
                                                            mobile_ui.composer.text =
                                                                format!("{} ", item.command);
                                                            mobile_ui.composer.slash_dismissed =
                                                                true;
                                                        } else {
                                                            mobile_ui.composer.text =
                                                                item.command.clone();
                                                            submit_now = true;
                                                        }
                                                    }
                                                }
                                            });
                                    });
                            }

                            // Attachment chips
                            if !mobile_ui.composer.attachments.is_empty() {
                                ScrollArea::horizontal()
                                    .id_salt("mobile-attach-strip")
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            for att in &mobile_ui.composer.attachments {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(format!(
                                                                "{} ×",
                                                                att.display_name
                                                            ))
                                                            .size(12.0)
                                                            .color(theme::text_primary()),
                                                        )
                                                        .fill(theme::bg_inset())
                                                        .stroke(Stroke::new(
                                                            1.0,
                                                            theme::border_strong(),
                                                        ))
                                                        .corner_radius(CornerRadius::same(
                                                            theme::RADIUS_SM,
                                                        ))
                                                        .min_size(vec2(0.0, 26.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    remove_attach_id = Some(att.id);
                                                }
                                            }
                                        });
                                    });
                            }

                            // Multiline text input (also editable via built-in soft keyboard)
                            let input_resp = ui.add(
                                TextEdit::multiline(&mut mobile_ui.composer.text)
                                    .id(input_id)
                                    .font(FontId::proportional(15.0))
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(2)
                                    .hint_text("使用下方内置键盘输入中文/英文/命令...")
                                    .margin(Margin::same(8)),
                            );
                            if mobile_ui.focus_input_requested {
                                input_resp.request_focus();
                                mobile_ui.focus_input_requested = false;
                            }
                            if input_resp.has_focus()
                                && ui.input(|i| {
                                    (i.modifiers.command || i.modifiers.ctrl)
                                        && i.key_pressed(Key::Enter)
                                })
                            {
                                submit_now = true;
                            }
                        });

                    // Docked built-in portrait soft keyboard (rotates 90° CCW with UI!)
                    let ime_events =
                        mobile_ime::render_mobile_keyboard(ui, &mut mobile_ui.ime, "发送");
                    for ev in ime_events {
                        match ev {
                            ImeEvent::InsertText(s) => {
                                mobile_ui.composer.text.push_str(&s);
                                if !mobile_ui.composer.text.starts_with('/') {
                                    mobile_ui.composer.slash_dismissed = false;
                                }
                            }
                            ImeEvent::Backspace => {
                                mobile_ui.composer.text.pop();
                            }
                            ImeEvent::Newline => {
                                mobile_ui.composer.text.push('\n');
                            }
                            ImeEvent::Submit => {
                                submit_now = true;
                            }
                            ImeEvent::HideKeyboard => {
                                close_sheet = true;
                            }
                        }
                    }
                });
        });

    if let Some(id) = remove_attach_id {
        mobile_ui.composer.attachments.retain(|a| a.id != id);
    }

    if pick_files && let Some(paths) = rfd::FileDialog::new().pick_files() {
        for path in paths {
            add_mobile_attachment(&mut mobile_ui.composer, path);
        }
    }

    if submit_now {
        if let Some(raw) = mobile_ui.ime.flush_raw_pinyin() {
            mobile_ui.composer.text.push_str(&raw);
        }
        if let Some(payload) = mobile_ui
            .composer
            .build_payload(terminal_view::format_terminal_file_path)
        {
            actions.push(MobileAction::SubmitTerminalPayload(payload));
            mobile_ui.composer.text.clear();
            mobile_ui.composer.attachments.clear();
            mobile_ui.composer.slash_dismissed = false;
            mobile_ui.ime.clear_composing();
            mobile_ui.input_sheet_open = false;
        }
    } else if close_sheet {
        mobile_ui.ime.clear_composing();
        mobile_ui.input_sheet_open = false;
    }
}

fn add_mobile_attachment(state: &mut ComposerState, path: PathBuf) {
    if state.attachments.iter().any(|a| a.path == path) {
        return;
    }
    state.next_id += 1;
    let display_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    state.attachments.push(composer::ComposerAttachment {
        id: state.next_id,
        path,
        display_name,
        kind: composer::AttachmentKind::File,
    });
}

/// Full-height touch-friendly Mobile Overlay Drawer for switching projects, sessions, views & theme.
pub fn render_mobile_drawer(
    ctx: &egui::Context,
    base_id: Id,
    top_pad: f32,
    state: &WorkspaceState,
    mobile_ui: &mut MobileUiState,
    actions: &mut Vec<MobileAction>,
) {
    let projects = &state.projects;
    let active_project = state.active_project;
    let active_view = state.active_view;
    let theme_mode = state.theme;
    if !mobile_ui.drawer_open {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        mobile_ui.drawer_open = false;
        return;
    }

    let screen = ctx.content_rect();
    let drawer_w = (screen.width() * 0.84).clamp(280.0, 380.0);
    let drawer_h = (screen.height() - top_pad).max(240.0);
    let mut close_drawer = false;

    Area::new(base_id.with("mobile-shell-drawer-backdrop"))
        .order(Order::Foreground)
        .fixed_pos(pos2(0.0, top_pad))
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(screen.width(), drawer_h), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(130));
            if resp.clicked() {
                close_drawer = true;
            }
        });

    Area::new(base_id.with("mobile-shell-drawer-panel"))
        .order(Order::Tooltip)
        .fixed_pos(pos2(0.0, top_pad))
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_surface())
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_min_size(vec2(drawer_w - 28.0, drawer_h - 28.0));
                    ui.set_max_size(vec2(drawer_w - 28.0, drawer_h - 28.0));

                    // Drawer header
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("项目与会话")
                                .size(19.0)
                                .strong()
                                .color(theme::text_primary()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("关闭")
                                            .size(15.0)
                                            .color(theme::text_secondary()),
                                    )
                                    .fill(theme::bg_inset())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                    .min_size(vec2(64.0, 40.0)),
                                )
                                .clicked()
                            {
                                close_drawer = true;
                            }
                            let theme_label = match theme_mode {
                                ThemeMode::Dark => "浅色",
                                ThemeMode::Light => "深色",
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(theme_label)
                                            .size(15.0)
                                            .color(theme::text_primary()),
                                    )
                                    .fill(theme::bg_inset())
                                    .stroke(Stroke::new(1.0, theme::border_strong()))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                    .min_size(vec2(64.0, 40.0)),
                                )
                                .clicked()
                            {
                                actions.push(MobileAction::ToggleTheme);
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // View switcher row (Terminal / Git / Files)
                    let tab_w = ((ui.available_width() - 16.0) / 3.0).max(80.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (view, label) in [
                            (ActiveView::Terminal, "Terminal"),
                            (ActiveView::Git, "Git"),
                            (ActiveView::Files, "Files"),
                        ] {
                            let active = active_view == view;
                            let fill = if active {
                                theme::accent()
                            } else {
                                theme::bg_inset()
                            };
                            let fg = if active {
                                Color32::WHITE
                            } else {
                                theme::text_primary()
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(label).size(15.0).strong().color(fg))
                                        .fill(fill)
                                        .stroke(Stroke::new(1.0, theme::border()))
                                        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                        .min_size(vec2(tab_w, 42.0)),
                                )
                                .clicked()
                            {
                                actions.push(MobileAction::SwitchView(view));
                                close_drawer = true;
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // Action buttons: + 新建项目 / + 新建会话
                    let half_w = ((ui.available_width() - 8.0) / 2.0).max(110.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("+ 新建项目")
                                        .size(15.5)
                                        .strong()
                                        .color(theme::text_primary()),
                                )
                                .fill(theme::bg_inset())
                                .stroke(Stroke::new(1.0, theme::border_strong()))
                                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                .min_size(vec2(half_w, 44.0)),
                            )
                            .clicked()
                        {
                            actions.push(MobileAction::OpenNewProjectModal);
                            close_drawer = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("+ 新建会话")
                                        .size(15.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(theme::accent())
                                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                .min_size(vec2(half_w, 44.0)),
                            )
                            .clicked()
                        {
                            actions.push(MobileAction::OpenNewSessionModal(Some(active_project)));
                            close_drawer = true;
                        }
                    });

                    ui.add_space(12.0);

                    // Scrollable project & session tree with large touch rows
                    ScrollArea::vertical()
                        .id_salt("mobile-drawer-tree")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            for (p_idx, project) in projects.iter().enumerate() {
                                let is_active_proj = p_idx == active_project;
                                let arrow = if project.collapsed { "▸" } else { "▾" };
                                let row_w = ui.available_width();
                                let add_btn_w = 48.0;
                                let proj_btn_w = (row_w - add_btn_w - 6.0).max(160.0);

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let proj_fill = if is_active_proj {
                                        theme::accent_bg()
                                    } else {
                                        theme::bg_inset()
                                    };
                                    let proj_stroke = if is_active_proj {
                                        theme::accent_border()
                                    } else {
                                        theme::border()
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!("{arrow}  {}", project.name))
                                                    .size(16.5)
                                                    .strong()
                                                    .color(theme::text_primary()),
                                            )
                                            .fill(proj_fill)
                                            .stroke(Stroke::new(1.0, proj_stroke))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                            .min_size(vec2(proj_btn_w, 48.0)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(MobileAction::ToggleProjectCollapse(p_idx));
                                    }

                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("+")
                                                    .size(20.0)
                                                    .strong()
                                                    .color(theme::accent()),
                                            )
                                            .fill(theme::accent_bg())
                                            .stroke(Stroke::new(1.0, theme::accent_border()))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                            .min_size(vec2(add_btn_w, 48.0)),
                                        )
                                        .on_hover_text("在此项目中新建会话")
                                        .clicked()
                                    {
                                        actions.push(MobileAction::OpenNewSessionModal(Some(p_idx)));
                                        close_drawer = true;
                                    }
                                });

                                if !project.collapsed {
                                    for (s_idx, session) in project.sessions.iter().enumerate() {
                                        let is_active_sess =
                                            is_active_proj && project.active_session == s_idx;
                                        let (dot_color, status_text) =
                                            match session.effective_status() {
                                                SessionStatus::Ready => (theme::green(), "就绪"),
                                                SessionStatus::Processing { progress } => {
                                                    (theme::orange(), if progress > 0 { "处理中" } else { "运行中" })
                                                }
                                            };

                                        ui.horizontal(|ui| {
                                            ui.add_space(16.0);
                                            let sess_w = (row_w - 16.0).max(160.0);
                                            let fill = if is_active_sess {
                                                theme::accent()
                                            } else {
                                                theme::bg_surface()
                                            };
                                            let fg = if is_active_sess {
                                                Color32::WHITE
                                            } else {
                                                theme::text_primary()
                                            };
                                            let sub_fg = if is_active_sess {
                                                Color32::from_white_alpha(210)
                                            } else {
                                                theme::text_muted()
                                            };
                                            let mut job = egui::text::LayoutJob::default();
                                            job.append(
                                                "● ",
                                                0.0,
                                                egui::TextFormat::simple(
                                                    FontId::proportional(13.0),
                                                    if is_active_sess {
                                                        Color32::WHITE
                                                    } else {
                                                        dot_color
                                                    },
                                                ),
                                            );
                                            job.append(
                                                &session.title,
                                                0.0,
                                                egui::TextFormat::simple(
                                                    FontId::proportional(16.0),
                                                    fg,
                                                ),
                                            );
                                            job.append(
                                                &format!("   {status_text}"),
                                                0.0,
                                                egui::TextFormat::simple(
                                                    FontId::proportional(13.5),
                                                    sub_fg,
                                                ),
                                            );
                                            if ui
                                                .add(
                                                    egui::Button::new(job)
                                                        .fill(fill)
                                                        .stroke(Stroke::new(
                                                            1.0,
                                                            if is_active_sess {
                                                                theme::accent()
                                                            } else {
                                                                theme::border()
                                                            },
                                                        ))
                                                        .corner_radius(CornerRadius::same(
                                                            theme::RADIUS_MD,
                                                        ))
                                                        .min_size(vec2(sess_w, 46.0)),
                                                )
                                                .clicked()
                                            {
                                                actions.push(MobileAction::SelectSession {
                                                    project_idx: p_idx,
                                                    session_idx: s_idx,
                                                });
                                                close_drawer = true;
                                            }
                                        });
                                    }
                                }
                            }
                        });
                });
        });

    if close_drawer {
        mobile_ui.drawer_open = false;
    }
}

/// Hosts a dedicated portrait `egui::Context` and renders its entire output rotated
/// 90 degrees counter-clockwise onto the landscape host window, with exact inverse
/// pointer, touch, and scroll coordinate mapping.
pub struct RotatedMobileHost {
    pub ctx: Context,
    textures: HashMap<TextureId, TextureHandle>,
}

impl RotatedMobileHost {
    pub fn new(theme_mode: ThemeMode) -> Self {
        let ctx = Context::default();
        let _ = theme::install_system_cjk_font(&ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ctx.set_zoom_factor(1.0);
        theme::apply_theme(&ctx, theme_mode);
        Self {
            ctx,
            textures: HashMap::new(),
        }
    }

    pub fn apply_theme(&self, theme_mode: ThemeMode) {
        theme::apply_theme(&self.ctx, theme_mode);
    }

    /// Runs `build_ui` in a true phone-scaled portrait viewport (`width ≈ 430pt`,
    /// `height = host_rect.width() / scale`) and paints every tessellated mesh rotated
    /// 90° CCW directly onto `host_ui` with crisp native HiDPI precision.
    pub fn render_rotated_ccw(
        &mut self,
        host_ui: &mut Ui,
        host_rect: Rect,
        build_ui: impl FnMut(&mut Ui),
    ) {
        if !host_rect.is_positive() {
            return;
        }

        let host_ctx = host_ui.ctx().clone();
        let scale = phone_scale_for_host(host_rect);
        let effective_ppp = (host_ctx.pixels_per_point() * scale).min(4.0);

        let mut raw = host_ctx.input(|i| i.raw.clone());
        let portrait_rect = Rect::from_min_size(
            Pos2::ZERO,
            vec2(host_rect.height() / scale, host_rect.width() / scale),
        );
        raw.screen_rect = Some(portrait_rect);
        raw.safe_area_insets = None;
        for vp in raw.viewports.values_mut() {
            vp.native_pixels_per_point = Some(effective_ppp);
        }
        for ev in &mut raw.events {
            transform_event_host_to_portrait_ccw(ev, host_rect, scale);
        }

        let mut full_output = self.ctx.run_ui(raw, build_ui);

        // 1. Mirror new/updated textures from mobile_ctx into host_ctx before painting
        let set_deltas = std::mem::take(&mut full_output.textures_delta.set);
        let free_deltas = std::mem::take(&mut full_output.textures_delta.free);
        for (tex_id, deltas) in set_deltas {
            for delta in deltas {
                if let Some(pos) = delta.pos {
                    if let Some(handle) = self.textures.get_mut(&tex_id) {
                        handle.set_partial(pos, delta.image, delta.options);
                    }
                } else if let Some(handle) = self.textures.get_mut(&tex_id) {
                    handle.set(delta.image, delta.options);
                } else {
                    let name = format!("mobile-ccw-{tex_id:?}");
                    let handle = host_ctx.load_texture(name, delta.image, delta.options);
                    self.textures.insert(tex_id, handle);
                }
            }
        }

        // 2. Tessellate & paint all meshes rotated 90° counter-clockwise onto host_ui
        let primitives = self.ctx.tessellate(full_output.shapes, effective_ppp);
        let painter = host_ui.painter();
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in primitives
        {
            let rot_clip = portrait_to_host_rect_ccw(clip_rect, host_rect, scale);
            if !rot_clip.is_positive() {
                continue;
            }
            if let epaint::Primitive::Mesh(mut mesh) = primitive {
                if let Some(handle) = self.textures.get(&mesh.texture_id) {
                    mesh.texture_id = handle.id();
                }
                for v in &mut mesh.vertices {
                    v.pos = portrait_to_host_pos_ccw(v.pos, host_rect, scale);
                }
                painter
                    .with_clip_rect(rot_clip)
                    .add(Shape::Mesh(Arc::new(mesh)));
            }
        }

        // 3. Free expired textures after painting
        for tex_id in free_deltas {
            self.textures.remove(&tex_id);
        }

        // 4. Forward platform outputs (clipboard, URLs, cursor, IME, repaints) to host_ctx
        for cmd in full_output.platform_output.commands {
            host_ctx.output_mut(|o| o.commands.push(cmd));
        }
        host_ctx.set_cursor_icon(full_output.platform_output.cursor_icon);
        if let Some(mut ime) = full_output.platform_output.ime {
            ime.rect = portrait_to_host_rect_ccw(ime.rect, host_rect, scale);
            ime.cursor_rect = portrait_to_host_rect_ccw(ime.cursor_rect, host_rect, scale);
            host_ctx.output_mut(|o| o.ime = Some(ime));
        }
        if let Some(vp_out) = full_output.viewport_output.get(&ViewportId::ROOT)
            && vp_out.repaint_delay < Duration::from_secs(1)
        {
            host_ctx.request_repaint_after(vp_out.repaint_delay);
        }
    }
}

/// Detects an active Copilot CLI / TUI interactive option menu from the live terminal screen.
pub fn detect_terminal_prompt_menu(term: &TerminalSession) -> Option<DetectedPromptMenu> {
    if term.scrollback_offset() > 0 {
        return None;
    }
    let rows = term.rows();
    if rows < 4 {
        return None;
    }
    let lines: Vec<String> = (0..rows).map(|r| term.row_text(r)).collect();
    detect_prompt_menu_from_lines(&lines)
}

/// Pure line-based detector for TUI interactive option menus (testable without a PTY).
pub fn detect_prompt_menu_from_lines(lines: &[String]) -> Option<DetectedPromptMenu> {
    let cleaned: Vec<String> = lines.iter().map(|l| strip_box_borders(l)).collect();

    // Scan from bottom upward for a highlighted pointer option line (❯, ›, ▸, ▶, ●, ◉)
    let mut selected_row = None;
    for (idx, line) in cleaned.iter().enumerate().rev() {
        if let Some((_, text)) = parse_pointer_line(line) {
            if is_normal_prompt_placeholder(text) {
                continue;
            }
            selected_row = Some(idx);
            break;
        }
    }
    let sel_row = selected_row?;
    let (_, sel_text) = parse_pointer_line(&cleaned[sel_row])?;

    // Strict numbered interactive menu only (e.g. `❯ 1. Yes`, `  2. Yes, and approve...`).
    // Unnumbered TUI lists/search boxes (such as `/model` "Search models...") are intentionally
    // excluded so we never pop up false modals over arbitrary terminal widgets; tool approvals
    // are handled via the structured `permissionRequest` hook instead.
    if let Some((sel_num, sel_body)) = parse_numbered_option(sel_text) {
        let mut items: Vec<(usize, usize, String)> = vec![(sel_row, sel_num, sel_body.to_string())];

        // Scan upward for preceding numbered items
        let mut expected = sel_num;
        let mut gap = 0usize;
        for row in (0..sel_row).rev() {
            let trimmed = cleaned[row].trim();
            if trimmed.is_empty() || is_horizontal_rule(trimmed) {
                gap += 1;
                if gap > 1 {
                    break;
                }
                continue;
            }
            let candidate = parse_pointer_line(trimmed).map(|(_, t)| t).unwrap_or(trimmed);
            if let Some((n, body)) = parse_numbered_option(candidate)
                && expected > 1
                && n + 1 == expected
            {
                items.push((row, n, body.to_string()));
                expected = n;
                gap = 0;
            } else {
                // Allow up to 2 description lines under an option before stopping
                gap += 1;
                if gap > 2 {
                    break;
                }
            }
        }

        // Scan downward for following numbered items
        let mut expected_next = sel_num + 1;
        let mut gap = 0usize;
        for (row, line) in cleaned.iter().enumerate().skip(sel_row + 1) {
            let trimmed = line.trim();
            if trimmed.is_empty() || is_horizontal_rule(trimmed) || is_tui_navigation_hint(trimmed) {
                gap += 1;
                if gap > 1 || is_tui_navigation_hint(trimmed) {
                    break;
                }
                continue;
            }
            let candidate = parse_pointer_line(trimmed).map(|(_, t)| t).unwrap_or(trimmed);
            if let Some((n, body)) = parse_numbered_option(candidate)
                && n == expected_next
            {
                items.push((row, n, body.to_string()));
                expected_next += 1;
                gap = 0;
            } else {
                gap += 1;
                if gap > 2 {
                    break;
                }
            }
        }

        items.sort_by_key(|(row, _, _)| *row);
        if items.len() >= 2 {
            let first_row = items[0].0;
            let selected_index = items
                .iter()
                .position(|(row, _, _)| *row == sel_row)
                .unwrap_or(0);
            let options: Vec<String> = items.into_iter().map(|(_, _, b)| b).collect();
            let title = extract_menu_title(&cleaned, first_row);
            let signature = format!("{title}|{}", options.join("|"));
            return Some(DetectedPromptMenu {
                title,
                options,
                selected_index,
                signature,
            });
        }
    }

    None
}

/// Builds the exact PTY arrow-key navigation + Enter byte sequence to select `target_index`
/// starting from `current_index`.
pub fn build_choice_selection_bytes(current_index: usize, target_index: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    if target_index > current_index {
        for _ in 0..(target_index - current_index) {
            bytes.extend_from_slice(b"\x1b[B");
        }
    } else if target_index < current_index {
        for _ in 0..(current_index - target_index) {
            bytes.extend_from_slice(b"\x1b[A");
        }
    }
    bytes.push(b'\r');
    bytes
}

fn strip_box_borders(line: &str) -> String {
    let trimmed = line.trim();
    let trimmed = trimmed
        .strip_prefix('│')
        .or_else(|| trimmed.strip_prefix('┃'))
        .or_else(|| trimmed.strip_prefix('║'))
        .unwrap_or(trimmed);
    let trimmed = trimmed
        .strip_suffix('│')
        .or_else(|| trimmed.strip_suffix('┃'))
        .or_else(|| trimmed.strip_suffix('║'))
        .unwrap_or(trimmed);
    trimmed.trim().to_string()
}

fn parse_pointer_line(line: &str) -> Option<(char, &str)> {
    let trimmed = line.trim_start();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if matches!(first, '❯' | '›' | '▸' | '▶' | '●' | '◉') {
        let rest = chars.as_str();
        if let Some(after_space) = rest.strip_prefix(' ') {
            let body = after_space.trim();
            if !body.is_empty() {
                return Some((first, body));
            }
        }
    }
    None
}

fn parse_numbered_option(text: &str) -> Option<(usize, &str)> {
    let trimmed = text.trim_start();
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len == 0 || digit_len > 2 {
        return None;
    }
    let num: usize = trimmed[..digit_len].parse().ok()?;
    let rest = &trimmed[digit_len..];
    let after_sep = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))
        .or_else(|| rest.strip_prefix("、"))
        .or_else(|| rest.strip_prefix('.'))
        .or_else(|| rest.strip_prefix(')'))?;
    let body = after_sep.trim();
    if body.is_empty() {
        return None;
    }
    Some((num, body))
}

fn is_horizontal_rule(text: &str) -> bool {
    let non_ws: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if non_ws.is_empty() {
        return false;
    }
    let rule_chars = non_ws
        .iter()
        .filter(|&&c| {
            matches!(
                c,
                '\u{2500}'..='\u{257F}'
                    | '\u{2580}'..='\u{259F}'
                    | '-'
                    | '='
                    | '_'
                    | '~'
                    | '▬'
                    | '▭'
            )
        })
        .count();
    rule_chars * 4 >= non_ws.len() * 3
}

fn is_tui_navigation_hint(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.contains("enter") && (lower.contains("select") || lower.contains("confirm") || lower.contains("submit")))
        || (lower.contains("esc") && (lower.contains("cancel") || lower.contains("reject") || lower.contains("dismiss")))
        || ((text.contains('↑') || text.contains('↓')) && (lower.contains("nav") || lower.contains("move") || lower.contains("select") || text.contains("选择")))
}

fn is_normal_prompt_placeholder(text: &str) -> bool {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("type @ to mention")
        || lower.contains("enter @ to mention")
        || lower.contains("ask copilot")
        || lower.contains("send a message")
        || lower.contains("type to search")
        || lower.contains("type to filter")
        || ((lower.starts_with("search ") || lower.starts_with("filter "))
            && (lower.ends_with("...") || lower.ends_with('…')))
        || (trimmed.starts_with("搜索") && (trimmed.ends_with("...") || trimmed.ends_with('…')))
}

fn extract_menu_title(cleaned: &[String], first_option_row: usize) -> String {
    let mut parts = Vec::new();
    let mut empty_gap = 0usize;
    for row in (0..first_option_row).rev() {
        let t = cleaned[row].trim();
        if t.is_empty() {
            empty_gap += 1;
            if empty_gap > 1 || !parts.is_empty() {
                break;
            }
            continue;
        }
        if is_horizontal_rule(t) {
            if !parts.is_empty() {
                break;
            }
            continue;
        }
        parts.push(t.to_string());
        if parts.len() >= 3 {
            break;
        }
    }
    parts.reverse();
    if parts.is_empty() {
        "请选择一项操作".to_string()
    } else {
        parts.join("\n")
    }
}

/// Renders a native, 100% structured tool-permission approval modal driven directly by
/// Copilot CLI's `permissionRequest` hook (zero screen-scraping).
pub fn render_mobile_hook_approval_dialog(
    ctx: &Context,
    base_id: Id,
    req: &HookApprovalSnapshot,
    pending_count: usize,
    actions: &mut Vec<MobileAction>,
) {
    let screen = ctx.content_rect();

    // Scrim backdrop
    Area::new(base_id.with("mobile_hook_scrim"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(145));
        });

    let dialog_width = (screen.width() - 28.0).clamp(260.0, 410.0);
    let max_dialog_height = (screen.height() - 110.0).max(260.0);

    Area::new(base_id.with("mobile_hook_dialog"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, -10.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_surface())
                .corner_radius(CornerRadius::same(18))
                .stroke(Stroke::new(1.2, theme::accent()))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(80),
                })
                .inner_margin(Margin::symmetric(16, 16))
                .show(ui, |ui| {
                    ui.set_width(dialog_width);
                    ui.set_max_height(max_dialog_height);

                    // Header row: Hook badge + tool pill + queue counter
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("✦ 工具权限审批")
                                .size(16.0)
                                .strong()
                                .color(theme::accent()),
                        );
                        Frame::new()
                            .fill(theme::accent_bg())
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&req.tool_name)
                                        .size(12.0)
                                        .strong()
                                        .color(theme::accent()),
                                );
                            });
                        if pending_count > 1 {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("待处理 {pending_count}"))
                                        .size(11.5)
                                        .color(theme::text_muted()),
                                );
                            });
                        }
                    });

                    ui.add_space(8.0);

                    // Headline + optional cwd
                    Frame::new()
                        .fill(theme::bg_inset())
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(&req.headline)
                                    .size(14.5)
                                    .strong()
                                    .color(theme::text_primary()),
                            );
                            if !req.cwd.is_empty() {
                                ui.add_space(3.0);
                                let short_cwd = std::path::Path::new(&req.cwd)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(&req.cwd);
                                ui.label(
                                    RichText::new(format!("目录: {short_cwd}"))
                                        .size(11.5)
                                        .color(theme::text_muted()),
                                );
                            }
                        });

                    if !req.details.is_empty() {
                        ui.add_space(10.0);
                        Frame::new()
                            .fill(theme::bg_inset())
                            .corner_radius(CornerRadius::same(10))
                            .stroke(Stroke::new(1.0, theme::border()))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ScrollArea::vertical()
                                    .id_salt(base_id.with("mobile_hook_details_scroll"))
                                    .max_height((max_dialog_height - 230.0).clamp(80.0, 220.0))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&req.details)
                                                    .size(12.5)
                                                    .monospace()
                                                    .color(theme::text_secondary()),
                                            )
                                            .wrap(),
                                        );
                                    });
                            });
                    }

                    ui.add_space(14.0);

                    // Primary Allow button (full width, large thumb target)
                    let allow_btn = egui::Button::new(
                        RichText::new("✓ 允许执行")
                            .size(15.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(theme::accent())
                    .corner_radius(CornerRadius::same(12))
                    .min_size(vec2(ui.available_width(), 48.0));
                    if ui.add(allow_btn).clicked() {
                        actions.push(MobileAction::ResolveHookApproval {
                            id: req.id,
                            decision: PermissionDecision::Allow,
                        });
                    }

                    ui.add_space(8.0);

                    // Secondary row: Deny + Passthrough to terminal
                    ui.columns(2, |cols| {
                        let deny_btn = egui::Button::new(
                            RichText::new("✕ 拒绝")
                                .size(14.0)
                                .strong()
                                .color(theme::red()),
                        )
                        .fill(theme::bg_inset())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(CornerRadius::same(11))
                        .min_size(vec2(cols[0].available_width(), 44.0));
                        if cols[0].add(deny_btn).clicked() {
                            actions.push(MobileAction::ResolveHookApproval {
                                id: req.id,
                                decision: PermissionDecision::Deny(
                                    "用户在手机端拒绝了该工具调用".to_string(),
                                ),
                            });
                        }

                        let pass_btn = egui::Button::new(
                            RichText::new("交回终端")
                                .size(13.5)
                                .color(theme::text_secondary()),
                        )
                        .fill(theme::bg_inset())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(CornerRadius::same(11))
                        .min_size(vec2(cols[1].available_width(), 44.0));
                        if cols[1].add(pass_btn).clicked() {
                            actions.push(MobileAction::ResolveHookApproval {
                                id: req.id,
                                decision: PermissionDecision::Passthrough,
                            });
                        }
                    });
                });
        });
}

/// Renders a thumb-friendly mobile choice dialog whenever Copilot CLI shows an
/// interactive option menu in the terminal.
pub fn render_mobile_choice_dialog(
    ctx: &Context,
    base_id: Id,
    detected: Option<&DetectedPromptMenu>,
    mobile_ui: &mut MobileUiState,
    actions: &mut Vec<MobileAction>,
) {
    let Some(menu) = detected else {
        mobile_ui.dismissed_choice_sig = None;
        return;
    };

    if mobile_ui.drawer_open || mobile_ui.input_sheet_open {
        return;
    }

    let screen = ctx.content_rect();

    // If user dismissed this specific menu, show a non-intrusive floating pill to re-open it
    if mobile_ui.dismissed_choice_sig.as_deref() == Some(menu.signature.as_str()) {
        let pill_w = 210.0_f32.min(screen.width() - 24.0);
        let pill_pos = pos2(
            screen.center().x - pill_w * 0.5,
            screen.bottom() - MOBILE_BOTTOM_DOCK_HEIGHT - 48.0,
        );
        Area::new(base_id.with("mobile-choice-reopen"))
            .order(Order::Foreground)
            .fixed_pos(pill_pos)
            .show(ctx, |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("✦ 检测到 {} 个选项 · 点击选择", menu.options.len()))
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(theme::accent())
                        .stroke(Stroke::new(1.0, theme::accent()))
                        .corner_radius(CornerRadius::same(18))
                        .min_size(vec2(pill_w, 36.0)),
                    )
                    .clicked()
                {
                    mobile_ui.dismissed_choice_sig = None;
                }
            });
        return;
    }

    // Dimmed backdrop
    Area::new(base_id.with("mobile-choice-backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(128));
            if resp.clicked() {
                mobile_ui.dismissed_choice_sig = Some(menu.signature.clone());
            }
        });

    let dialog_w = (screen.width() - 24.0).clamp(280.0, 410.0);
    let max_dialog_h = (screen.height() - 120.0).max(260.0);

    Area::new(base_id.with("mobile-choice-dialog"))
        .order(Order::Tooltip)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, -16.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_surface())
                .stroke(Stroke::new(1.2, theme::accent_border()))
                .corner_radius(CornerRadius::same(theme::RADIUS_XL))
                .inner_margin(Margin::same(14))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 2,
                    color: Color32::from_black_alpha(72),
                })
                .show(ui, |ui| {
                    ui.set_width(dialog_w - 28.0);
                    ui.set_max_height(max_dialog_h);
                    ui.spacing_mut().item_spacing.y = 10.0;

                    // Header
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("✦ 模型选项确认")
                                .size(15.5)
                                .strong()
                                .color(theme::accent()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("×")
                                            .size(16.0)
                                            .strong()
                                            .color(theme::text_secondary()),
                                    )
                                    .fill(theme::bg_inset())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                    .min_size(vec2(32.0, 30.0)),
                                )
                                .clicked()
                            {
                                mobile_ui.dismissed_choice_sig = Some(menu.signature.clone());
                            }
                        });
                    });

                    // Question / prompt title
                    Frame::new()
                        .fill(theme::bg_inset())
                        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ScrollArea::vertical()
                                .id_salt("mobile-choice-title-scroll")
                                .max_height(96.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&menu.title)
                                                .size(13.5)
                                                .color(theme::text_primary()),
                                        )
                                        .wrap(),
                                    );
                                });
                        });

                    // Option buttons
                    let list_max_h = (max_dialog_h - 210.0).max(130.0);
                    ScrollArea::vertical()
                        .id_salt("mobile-choice-options-scroll")
                        .max_height(list_max_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            for (idx, opt) in menu.options.iter().enumerate() {
                                let is_cur = idx == menu.selected_index;
                                let fill = if is_cur {
                                    theme::accent_bg()
                                } else {
                                    theme::bg_inset()
                                };
                                let border = if is_cur {
                                    theme::accent()
                                } else {
                                    theme::border_strong()
                                };
                                let label_text = format!("{}. {}", idx + 1, opt);
                                let resp = ui.add(
                                    egui::Button::new(
                                        RichText::new(label_text)
                                            .size(14.5)
                                            .strong()
                                            .color(if is_cur {
                                                theme::accent()
                                            } else {
                                                theme::text_primary()
                                            }),
                                    )
                                    .wrap()
                                    .fill(fill)
                                    .stroke(Stroke::new(if is_cur { 1.5 } else { 1.0 }, border))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                    .min_size(vec2(ui.available_width(), 46.0)),
                                );
                                if resp.clicked() {
                                    let bytes =
                                        build_choice_selection_bytes(menu.selected_index, idx);
                                    actions.push(MobileAction::SendDynamicTerminalBytes(bytes));
                                }
                            }
                        });

                    // Footer utility row: Esc / 自定义输入 / 看终端
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let avail = ui.available_width();
                        let bw = ((avail - 12.0) / 3.0).max(76.0);

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Esc 取消")
                                        .size(13.0)
                                        .color(theme::red()),
                                )
                                .fill(theme::bg_inset())
                                .stroke(Stroke::new(1.0, theme::border()))
                                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                .min_size(vec2(bw, 38.0)),
                            )
                            .clicked()
                        {
                            actions.push(MobileAction::SendTerminalBytes(b"\x1b"));
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("⌨ 输入回复")
                                        .size(13.0)
                                        .color(theme::accent()),
                                )
                                .fill(theme::accent_bg())
                                .stroke(Stroke::new(1.0, theme::accent_border()))
                                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                .min_size(vec2(bw, 38.0)),
                            )
                            .clicked()
                        {
                            mobile_ui.dismissed_choice_sig = Some(menu.signature.clone());
                            mobile_ui.open_input_sheet(false);
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("看终端")
                                        .size(13.0)
                                        .color(theme::text_secondary()),
                                )
                                .fill(theme::bg_inset())
                                .stroke(Stroke::new(1.0, theme::border()))
                                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                .min_size(vec2(bw, 38.0)),
                            )
                            .clicked()
                        {
                            mobile_ui.dismissed_choice_sig = Some(menu.signature.clone());
                        }
                    });
                });
        });
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// Computes the scale factor that maps the landscape host height to a standard
/// ~430pt portrait phone logical width.
pub fn phone_scale_for_host(host_rect: Rect) -> f32 {
    (host_rect.height() / TARGET_PHONE_WIDTH).clamp(1.0, 2.6)
}

/// Maps a point `(u, v)` in phone portrait space (`[0..H/scale] x [0..W/scale]`) to
/// landscape host space rotated 90° counter-clockwise.
pub fn portrait_to_host_pos_ccw(p: Pos2, host_rect: Rect, scale: f32) -> Pos2 {
    pos2(
        host_rect.min.x + p.y * scale,
        host_rect.min.y + (host_rect.height() - p.x * scale),
    )
}

/// Inverse of `portrait_to_host_pos_ccw`: maps landscape host point `(x, y)` to phone portrait `(u, v)`.
pub fn host_to_portrait_pos_ccw(p: Pos2, host_rect: Rect, scale: f32) -> Pos2 {
    pos2(
        (host_rect.height() - (p.y - host_rect.min.y)) / scale,
        (p.x - host_rect.min.x) / scale,
    )
}

/// Maps a 2D delta vector `(dx, dy)` in landscape host space to phone portrait `(du, dv)`.
pub fn host_to_portrait_vec_ccw(v: Vec2, scale: f32) -> Vec2 {
    vec2(-v.y / scale, v.x / scale)
}

/// Maps an axis-aligned rectangle in phone portrait space to its exact axis-aligned rectangle
/// in landscape host space rotated 90° counter-clockwise, clamped to `host_rect`.
pub fn portrait_to_host_rect_ccw(r: Rect, host_rect: Rect, scale: f32) -> Rect {
    if !r.is_finite() {
        return host_rect;
    }
    let min_x = host_rect.min.x + r.min.y * scale;
    let max_x = host_rect.min.x + r.max.y * scale;
    let min_y = host_rect.min.y + (host_rect.height() - r.max.x * scale);
    let max_y = host_rect.min.y + (host_rect.height() - r.min.x * scale);
    Rect::from_min_max(pos2(min_x, min_y), pos2(max_x, max_y)).intersect(host_rect)
}

fn transform_event_host_to_portrait_ccw(ev: &mut Event, host_rect: Rect, scale: f32) {
    match ev {
        Event::PointerMoved(pos) => {
            *pos = host_to_portrait_pos_ccw(*pos, host_rect, scale);
        }
        Event::MouseMoved(delta) => {
            *delta = host_to_portrait_vec_ccw(*delta, scale);
        }
        Event::PointerButton { pos, .. }
        | Event::MiddleClickPaste { pos, .. }
        | Event::Touch { pos, .. } => {
            *pos = host_to_portrait_pos_ccw(*pos, host_rect, scale);
        }
        Event::MouseWheel { delta, .. } => {
            *delta = host_to_portrait_vec_ccw(*delta, scale);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ccw_90_pos_transform_maps_corners_and_roundtrips() {
        let host = Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0));
        let scale = phone_scale_for_host(host);
        let pw = host.height() / scale;
        let ph = host.width() / scale;
        assert!((pw - TARGET_PHONE_WIDTH).abs() < 1e-3);

        // Portrait top-left (0, 0) -> Host bottom-left (0, 900)
        assert_eq!(
            portrait_to_host_pos_ccw(pos2(0.0, 0.0), host, scale),
            pos2(0.0, 900.0)
        );
        // Portrait top-right (pw, 0) -> Host top-left (0, 0)
        let tr = portrait_to_host_pos_ccw(pos2(pw, 0.0), host, scale);
        assert!(tr.x.abs() < 1e-3 && tr.y.abs() < 1e-3);
        // Portrait bottom-right (pw, ph) -> Host top-right (1440, 0)
        let br = portrait_to_host_pos_ccw(pos2(pw, ph), host, scale);
        assert!((br.x - 1440.0).abs() < 1e-3 && br.y.abs() < 1e-3);

        let sample = pos2(180.5, 412.25);
        let mapped = portrait_to_host_pos_ccw(sample, host, scale);
        let restored = host_to_portrait_pos_ccw(mapped, host, scale);
        assert!((restored.x - sample.x).abs() < 1e-3);
        assert!((restored.y - sample.y).abs() < 1e-3);
    }

    #[test]
    fn ccw_90_rect_and_scroll_transform_preserve_orientation() {
        let host = Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0));
        let scale = 2.0;
        let top_bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(450.0, 48.0));
        let rot = portrait_to_host_rect_ccw(top_bar, host, scale);
        // Top bar of portrait sits along the left edge of the landscape host window (48 * 2 = 96)
        assert_eq!(rot, Rect::from_min_max(pos2(0.0, 0.0), pos2(96.0, 900.0)));

        // Infinite clip rect clamps cleanly to host rect
        assert_eq!(portrait_to_host_rect_ccw(Rect::EVERYTHING, host, scale), host);

        // Scroll delta along host +x maps to portrait +y (downward), divided by scale
        assert_eq!(
            host_to_portrait_vec_ccw(vec2(12.0, 0.0), scale),
            vec2(0.0, 6.0)
        );
        // Scroll delta along host -y maps to portrait +x (rightward), divided by scale
        assert_eq!(
            host_to_portrait_vec_ccw(vec2(0.0, -8.0), scale),
            vec2(4.0, 0.0)
        );
    }

    #[test]
    fn detects_numbered_copilot_choice_menu_and_computes_selection_bytes() {
        let lines: Vec<String> = vec![
            "╭──────────────────────────────────────────╮",
            "│ Do you want to run cargo test?           │",
            "│ ❯ 1. Yes                                 │",
            "│   2. Yes, and approve for this session   │",
            "│   3. No, and tell Copilot what to do     │",
            "│ ↑↓ to navigate · Enter to select · Esc   │",
            "╰──────────────────────────────────────────╯",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let menu = detect_prompt_menu_from_lines(&lines).expect("should detect numbered menu");
        assert_eq!(menu.title, "Do you want to run cargo test?");
        assert_eq!(menu.selected_index, 0);
        assert_eq!(
            menu.options,
            vec![
                "Yes",
                "Yes, and approve for this session",
                "No, and tell Copilot what to do"
            ]
        );

        assert_eq!(build_choice_selection_bytes(0, 0), b"\r");
        assert_eq!(build_choice_selection_bytes(0, 2), b"\x1b[B\x1b[B\r");
        assert_eq!(build_choice_selection_bytes(2, 1), b"\x1b[A\r");
    }

    #[test]
    fn ignores_model_search_box_and_normal_prompt() {
        let model_search_screen: Vec<String> = vec![
            "☰ Copilot Fusion ✓ ...",
            "▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄",
            "❯ Search models...",
            "▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀",
            "providers · ctrl+x → a add · enter to select · esc to cancel",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert!(detect_prompt_menu_from_lines(&model_search_screen).is_none());

        let normal_prompt: Vec<String> = vec![
            "Copilot is ready.",
            "────────────────────────────────────────",
            "❯ Type @ to mention files, # for issues",
            "────────────────────────────────────────",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert!(detect_prompt_menu_from_lines(&normal_prompt).is_none());
    }
}

