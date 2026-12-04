use std::path::Path;

use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea, Sense,
    Stroke, TextFormat, Ui, text::LayoutJob, vec2,
};

use crate::model::Session;
use crate::terminal;
use crate::theme::{self, Icon};

pub enum TerminalAction {
    RestartShell,
    LaunchCopilot,
    CreateNewSession,
}

pub fn render_terminal_view(
    ui: &mut Ui,
    project_dir: Option<&Path>,
    session: Option<&mut Session>,
    terminal_error: Option<&str>,
    terminal_focused: &mut bool,
    modal_open: bool,
    session_salt: (usize, usize),
) -> Option<TerminalAction> {
    let mut action = None;

    let (Some(project_dir), Some(session)) = (project_dir, session) else {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("当前项目暂无活动会话")
                        .size(15.0)
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(10.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("+ 新建会话").color(Color32::WHITE))
                            .fill(theme::ACCENT)
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                    )
                    .clicked()
                {
                    action = Some(TerminalAction::CreateNewSession);
                }
            });
        });
        return action;
    };

    ui.vertical(|ui| {
        // Terminal titlebar: working dir + shell + mode pills (ONLY place mode pills appear)
        Frame::new()
            .fill(theme::BG_SURFACE)
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    theme::paint_icon(ui.painter(), icon_rect, Icon::Terminal, theme::TEXT_MUTED);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(theme::abbreviate_home(project_dir))
                            .monospace()
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    );

                    if let Some(term) = session.terminal.as_ref() {
                        ui.add_space(6.0);
                        mode_pill(ui, term.shell_name(), theme::TEXT_SECONDARY, theme::BG_INSET);
                    }

                    // Mode pills in Terminal titlebar
                    if session.mode.autopilot {
                        ui.add_space(4.0);
                        mode_pill(ui, "autopilot", theme::BLUE, theme::BLUE_BG);
                    }
                    if session.mode.allow_all {
                        ui.add_space(4.0);
                        mode_pill(ui, "allow-all", theme::GREEN, theme::GREEN_BG);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_action_btn(ui, "重启终端").clicked() {
                            action = Some(TerminalAction::RestartShell);
                        }
                        ui.add_space(6.0);
                        if small_action_btn(ui, "启动 Copilot").clicked() {
                            action = Some(TerminalAction::LaunchCopilot);
                        }
                    });
                });
            });

        // Divider
        ui.painter().hline(
            ui.available_rect_before_wrap().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, theme::BORDER),
        );

        // Terminal output canvas
        ui.spacing_mut().item_spacing.y = 0.0;
        let footer_height = 40.0;
        let body_height = (ui.available_height() - footer_height).max(120.0);
        let inner_height = (body_height - 20.0).max(80.0);

        let mut quick_bytes: Option<Vec<u8>> = None;

        Frame::new()
            .fill(theme::BG_TERMINAL)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_size(vec2(ui.available_width(), inner_height));
                ui.set_max_height(inner_height);

                if let Some(err) = terminal_error {
                    ui.label(RichText::new(err).color(theme::RED).size(12.5));
                    ui.add_space(6.0);
                }

                let Some(term) = session.terminal.as_mut() else {
                    ui.label(
                        RichText::new("正在初始化终端会话...")
                            .monospace()
                            .color(theme::TEXT_MUTED),
                    );
                    return;
                };

                let font = FontId::monospace(13.0);
                let char_width = ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(7.5);
                let row_height = ui.fonts_mut(|f| f.row_height(&font)).max(17.0);
                let avail_w = ui.available_width();
                let cols = ((avail_w / char_width).floor() as u16).clamp(30, 300);
                let rows = ((inner_height / row_height).floor() as u16).clamp(8, 120);
                let _ = term.resize(cols, rows);

                let area_rect = ui.available_rect_before_wrap();
                let response = ui.interact(
                    area_rect,
                    ui.scope_id().with(("terminal-canvas", session_salt)),
                    Sense::click(),
                );
                if response.clicked() {
                    *terminal_focused = true;
                }

                let terminal_active = *terminal_focused
                    && !modal_open
                    && !ui.ctx().egui_wants_keyboard_input();

                let ime_id = ui.scope_id().with("terminal_ime_preedit");
                let mut ime_preedit = ui
                    .ctx()
                    .data(|d| d.get_temp::<String>(ime_id))
                    .unwrap_or_default();

                if terminal_active {
                    handle_terminal_input(ui.ctx(), term, &mut ime_preedit);
                } else if !ime_preedit.is_empty() {
                    ime_preedit.clear();
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(ime_id, ime_preedit.clone()));

                let contents = term.formatted_contents();
                let cursor = term.cursor_position();
                let pty_rows = term.rows() as usize;
                let mut ime_cursor_rect = egui::Rect::from_min_size(
                    egui::pos2(area_rect.min.x, area_rect.max.y - row_height),
                    vec2(char_width, row_height),
                );

                ScrollArea::vertical()
                    .id_salt(("terminal-scroll", session_salt))
                    .max_height(inner_height)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let lines: Vec<&str> = contents.split('\n').collect();
                        let total_rows = lines.len().max(pty_rows);
                        let (grid_rect, _) = ui.allocate_exact_size(
                            vec2(avail_w, total_rows as f32 * row_height),
                            Sense::hover(),
                        );
                        let origin = grid_rect.min;
                        let painter = ui.painter();

                        // Paint each PTY row at exact y = origin.y + r * row_height
                        // so full-screen TUIs (e.g. Copilot CLI) anchor flush at the bottom
                        // and the cursor aligns 1:1 with the character grid.
                        for (r, line) in lines.iter().enumerate() {
                            if line.is_empty() {
                                continue;
                            }
                            let mut job = LayoutJob::default();
                            job.wrap.max_width = f32::INFINITY;
                            for (text, color) in terminal::ansi_segments(line) {
                                job.append(
                                    &text,
                                    0.0,
                                    TextFormat {
                                        font_id: font.clone(),
                                        color,
                                        ..Default::default()
                                    },
                                );
                            }
                            let galley = ui.fonts_mut(|f| f.layout_job(job));
                            let y = origin.y + r as f32 * row_height;
                            painter.galley(egui::pos2(origin.x, y), galley, theme::TEXT_PRIMARY);
                        }

                        if let Some((row, col)) = cursor {
                            let row_idx = row as usize;
                            let cx = origin.x
                                + measure_cursor_x(
                                    ui,
                                    lines.get(row_idx).copied().unwrap_or(""),
                                    col as usize,
                                    &font,
                                    char_width,
                                );
                            let cy = origin.y + f32::from(row) * row_height;
                            let cursor_rect = egui::Rect::from_min_size(
                                egui::pos2(cx, cy),
                                vec2(char_width, row_height),
                            );
                            ime_cursor_rect = cursor_rect;

                            if *terminal_focused {
                                if !ime_preedit.is_empty() {
                                    let preedit_galley = ui.fonts_mut(|f| {
                                        f.layout_no_wrap(
                                            ime_preedit.clone(),
                                            font.clone(),
                                            theme::TEXT_PRIMARY,
                                        )
                                    });
                                    let preedit_w = preedit_galley.size().x.max(char_width);
                                    let preedit_rect = egui::Rect::from_min_size(
                                        egui::pos2(cx, cy),
                                        vec2(preedit_w + 4.0, row_height),
                                    );
                                    painter.rect_filled(preedit_rect, 2.0, theme::BG_INSET);
                                    painter.galley(
                                        egui::pos2(cx + 2.0, cy),
                                        preedit_galley,
                                        theme::TEXT_PRIMARY,
                                    );
                                    painter.hline(
                                        preedit_rect.x_range(),
                                        preedit_rect.max.y - 1.0,
                                        Stroke::new(1.5, theme::ACCENT),
                                    );
                                    ime_cursor_rect = egui::Rect::from_min_size(
                                        egui::pos2(preedit_rect.max.x, cy),
                                        vec2(2.0, row_height),
                                    );
                                } else {
                                    painter.rect_filled(
                                        cursor_rect,
                                        1.0,
                                        theme::ACCENT.gamma_multiply(0.55),
                                    );
                                }
                            }
                        }
                    });

                if terminal_active {
                    ui.ctx().output_mut(|o| {
                        o.ime = Some(egui::output::IMEOutput {
                            purpose: egui::IMEPurpose::Normal,
                            rect: area_rect,
                            cursor_rect: ime_cursor_rect,
                            should_interrupt_composition: false,
                        });
                    });
                }
            });

        // Bottom quick command bar
        ui.painter().hline(
            ui.available_rect_before_wrap().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, theme::BORDER),
        );
        Frame::new()
            .fill(theme::BG_SURFACE)
            .inner_margin(Margin::symmetric(14, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if *terminal_focused {
                            "● 终端已聚焦（可直接键入）"
                        } else {
                            "○ 点击终端区域开始输入"
                        })
                        .size(11.5)
                        .color(if *terminal_focused {
                            theme::GREEN
                        } else {
                            theme::TEXT_MUTED
                        }),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_action_btn(ui, "Clear").clicked() {
                            quick_bytes = Some(b"clear\r".to_vec());
                        }
                        ui.add_space(4.0);
                        if small_action_btn(ui, "Ctrl+C").clicked() {
                            quick_bytes = Some(vec![0x03]);
                        }
                        ui.add_space(4.0);
                        if small_action_btn(ui, "git status").clicked() {
                            quick_bytes = Some(b"git status\r".to_vec());
                        }
                    });
                });
            });

        if let (Some(bytes), Some(term)) = (quick_bytes, session.terminal.as_mut()) {
            let _ = term.send(&bytes);
        }
    });

    action
}

fn handle_terminal_input(
    ctx: &egui::Context,
    term: &mut terminal::TerminalSession,
    ime_preedit: &mut String,
) {
    let events = ctx.input(|input| input.events.clone());
    let mut ime_handled_in_frame = false;

    for event in events {
        match event {
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                *ime_preedit = text;
                ime_handled_in_frame = true;
            }
            egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                ime_preedit.clear();
                ime_handled_in_frame = true;
                if !text.is_empty() {
                    let _ = term.send(text.as_bytes());
                }
            }
            egui::Event::Ime(_) => {
                ime_handled_in_frame = true;
            }
            egui::Event::Text(text) => {
                if ime_preedit.is_empty() && !text.is_empty() {
                    let _ = term.send(text.as_bytes());
                }
            }
            egui::Event::Paste(text) => {
                if !text.is_empty() {
                    let _ = term.send(text.as_bytes());
                }
            }
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if !ime_preedit.is_empty() || ime_handled_in_frame || modifiers.command {
                    continue;
                }
                if let Some(bytes) = terminal::terminal_key_bytes(key, modifiers) {
                    let _ = term.send(&bytes);
                }
            }
            _ => {}
        }
    }
}

/// Computes the exact pixel X offset of terminal column `target_col` on `ansi_line`,
/// accounting for wide CJK glyphs whose rendered advance may differ from `2 * char_width`.
fn measure_cursor_x(
    ui: &Ui,
    ansi_line: &str,
    target_col: usize,
    font: &FontId,
    char_width: f32,
) -> f32 {
    if target_col == 0 {
        return 0.0;
    }
    let mut prefix = String::new();
    let mut cols_used = 0usize;
    'outer: for (segment, _) in terminal::ansi_segments(ansi_line) {
        for ch in segment.chars() {
            let w = char_display_width(ch);
            if cols_used + w > target_col {
                break 'outer;
            }
            prefix.push(ch);
            cols_used += w;
            if cols_used == target_col {
                break 'outer;
            }
        }
    }
    let prefix_w = if prefix.is_empty() {
        0.0
    } else {
        ui.fonts_mut(|f| f.layout_no_wrap(prefix, font.clone(), Color32::WHITE).size().x)
    };
    let remaining = target_col.saturating_sub(cols_used);
    prefix_w + remaining as f32 * char_width
}

fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    let is_wide = matches!(
        cp,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    );
    if is_wide { 2 } else { 1 }
}

fn mode_pill(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).monospace().size(11.0).color(fg));
        });
}

fn small_action_btn(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).color(theme::TEXT_SECONDARY))
            .fill(theme::BG_INSET)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .min_size(vec2(0.0, 22.0)),
    )
}
