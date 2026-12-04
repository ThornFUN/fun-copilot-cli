use std::path::Path;

use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea, Sense,
    Stroke, TextFormat, Ui, text::LayoutJob, vec2,
};

use crate::model::Session;
use crate::terminal;
use crate::theme::{self, Icon};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TerminalSelection {
    anchor: (u16, u16),
    head: (u16, u16),
}

impl TerminalSelection {
    fn ordered(self) -> ((u16, u16), (u16, u16)) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SelectionDragState {
    start_pos: egui::Pos2,
    anchor: (u16, u16),
    dragging: bool,
}

pub enum TerminalAction {
    RestartShell,
    LaunchCopilot,
    SendInterrupt,
    SendClear,
    CreateNewSession,
}

struct BoldTextRun {
    start_col: usize,
    text: String,
    style: terminal::TerminalCellStyle,
}

fn append_terminal_run(
    job: &mut LayoutJob,
    bold_runs: &mut Vec<BoldTextRun>,
    style: terminal::TerminalCellStyle,
    start_col: usize,
    text: String,
    font: &FontId,
) {
    job.append(&text, 0.0, terminal_text_format(style, font));
    if style.bold {
        bold_runs.push(BoldTextRun {
            start_col,
            text,
            style,
        });
    }
}

fn terminal_text_format(style: terminal::TerminalCellStyle, font: &FontId) -> TextFormat {
    let color = if style.dim {
        style.foreground.gamma_multiply(0.55)
    } else {
        style.foreground
    };
    TextFormat {
        font_id: font.clone(),
        color,
        background: style.background,
        italics: style.italic,
        underline: if style.underline {
            Stroke::new(1.0, color)
        } else {
            Stroke::new(0.0, Color32::TRANSPARENT)
        },
        ..Default::default()
    }
}

/// Renders compact Terminal-specific controls inside the single unified top toolbar row.
pub fn render_terminal_toolbar_controls(
    ui: &mut Ui,
    project_name: Option<&str>,
    project_dir: Option<&Path>,
    has_session: bool,
) -> Option<TerminalAction> {
    let mut action = None;

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if has_session {
            if theme::toolbar_icon_button(ui, Icon::Refresh, "重启终端") {
                action = Some(TerminalAction::RestartShell);
            }
            ui.add_space(2.0);
            if theme::toolbar_icon_button(ui, Icon::Play, "启动 Copilot") {
                action = Some(TerminalAction::LaunchCopilot);
            }
            ui.add_space(2.0);
            if theme::toolbar_icon_button(ui, Icon::Clear, "清屏 (clear)") {
                action = Some(TerminalAction::SendClear);
            }
            ui.add_space(2.0);
            if theme::toolbar_icon_button(ui, Icon::Stop, "发送 Ctrl+C") {
                action = Some(TerminalAction::SendInterrupt);
            }
            ui.add_space(8.0);
        }

        if let (Some(name), Some(dir)) = (project_name, project_dir) {
            let full_path = theme::abbreviate_home(dir);
            ui.label(
                RichText::new(name)
                    .size(12.0)
                    .color(theme::TEXT_MUTED),
            )
            .on_hover_text(full_path);
        }
    });

    action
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

    let (Some(_project_dir), Some(session)) = (project_dir, session) else {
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
        // Pure full-height terminal output canvas (no second header bar, no bottom bar)
        ui.spacing_mut().item_spacing.y = 0.0;
        let body_height = ui.available_height().max(120.0);
        let inner_height = (body_height - 20.0).max(80.0);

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

                let area_rect = ui.available_rect_before_wrap();
                let canvas_id = ui.scope_id().with(("terminal-canvas", session_salt));
                let response = ui.interact(area_rect, canvas_id, Sense::click());
                let pointer_pressed_in_canvas = !modal_open
                    && ui.ctx().input(|i| {
                        i.pointer.primary_pressed()
                            && i.pointer
                                .interact_pos()
                                .is_some_and(|p| area_rect.contains(p))
                    });
                if response.clicked() || pointer_pressed_in_canvas {
                    *terminal_focused = true;
                    ui.memory_mut(|m| m.request_focus(canvas_id));
                }

                let canvas_has_focus = ui.memory(|m| m.focused() == Some(canvas_id));
                let other_wants_kb = ui.ctx().egui_wants_keyboard_input() && !canvas_has_focus;
                let terminal_active = *terminal_focused && !modal_open && !other_wants_kb;

                if terminal_active {
                    ui.memory_mut(|m| {
                        if m.focused() != Some(canvas_id) {
                            m.request_focus(canvas_id);
                        }
                        m.set_focus_lock_filter(
                            canvas_id,
                            egui::EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                            },
                        );
                    });
                }

                let ime_id = ui.scope_id().with("terminal_ime_preedit");
                let mut ime_preedit = ui
                    .ctx()
                    .data(|d| d.get_temp::<String>(ime_id))
                    .unwrap_or_default();

                let sel_id = ui.scope_id().with(("terminal-selection", session_salt));
                let drag_id = ui.scope_id().with(("terminal-sel-drag", session_salt));
                let mut selection = ui.ctx().data(|d| d.get_temp::<TerminalSelection>(sel_id));
                let mut drag_state = ui.ctx().data(|d| d.get_temp::<SelectionDragState>(drag_id));

                if terminal_active {
                    handle_terminal_input(ui.ctx(), term, &mut ime_preedit, &mut selection);
                } else if !ime_preedit.is_empty() {
                    ime_preedit.clear();
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(ime_id, ime_preedit.clone()));

                let mut grid_origin = area_rect.min;
                let mut suppress_tui_mouse = false;
                let mut auto_copy_selection = false;
                let mut ime_cursor_rect = egui::Rect::from_min_size(
                    egui::pos2(area_rect.min.x, area_rect.max.y - row_height),
                    vec2(char_width, row_height),
                );

                ScrollArea::vertical()
                    .id_salt(("terminal-scroll", session_salt))
                    .max_height(inner_height)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show_viewport(ui, |ui, viewport| {
                        let cols = ((viewport.width() / char_width).floor() as u16).clamp(30, 300);
                        let rows = ((viewport.height() / row_height).floor() as u16).clamp(8, 120);
                        let _ = term.resize(cols, rows);
                        let contents = term.plain_contents();
                        let cursor = term.cursor_position();
                        let pty_cols = term.cols();
                        let pty_rows = term.rows() as usize;
                        let lines: Vec<&str> = contents.split('\n').collect();
                        let total_rows = lines.len().max(pty_rows);
                        let (grid_rect, _) = ui.allocate_exact_size(
                            vec2(viewport.width(), total_rows as f32 * row_height),
                            Sense::hover(),
                        );
                        let origin = grid_rect.min;
                        grid_origin = origin;
                        let painter = ui.painter();

                        // Update text selection from mouse gestures (drag, double-click, triple-click)
                        if !modal_open {
                            let (primary_pressed, primary_down, primary_released, interact_pos) =
                                ui.ctx().input(|i| {
                                    (
                                        i.pointer.primary_pressed(),
                                        i.pointer.primary_down(),
                                        i.pointer.primary_released(),
                                        i.pointer.interact_pos(),
                                    )
                                });

                            if response.triple_clicked() {
                                if let Some(pos) = interact_pos.filter(|p| area_rect.contains(*p)) {
                                    let (row, _) = pos_to_cell_0based(
                                        ui,
                                        &lines,
                                        origin,
                                        pos,
                                        &font,
                                        char_width,
                                        row_height,
                                        pty_cols,
                                        total_rows as u16,
                                    );
                                    selection = Some(TerminalSelection {
                                        anchor: (row, 0),
                                        head: (row, pty_cols.saturating_sub(1)),
                                    });
                                    drag_state = None;
                                    suppress_tui_mouse = true;
                                    auto_copy_selection = true;
                                }
                            } else if response.double_clicked() {
                                if let Some(pos) = interact_pos.filter(|p| area_rect.contains(*p)) {
                                    let (row, col) = pos_to_cell_0based(
                                        ui,
                                        &lines,
                                        origin,
                                        pos,
                                        &font,
                                        char_width,
                                        row_height,
                                        pty_cols,
                                        total_rows as u16,
                                    );
                                    let (c0, c1) = select_word_bounds(
                                        lines.get(row as usize).copied().unwrap_or(""),
                                        col,
                                    );
                                    selection = Some(TerminalSelection {
                                        anchor: (row, c0),
                                        head: (row, c1),
                                    });
                                    drag_state = None;
                                    suppress_tui_mouse = true;
                                    auto_copy_selection = true;
                                }
                            } else if primary_pressed {
                                if let Some(pos) = interact_pos.filter(|p| area_rect.contains(*p)) {
                                    let cell = pos_to_cell_0based(
                                        ui,
                                        &lines,
                                        origin,
                                        pos,
                                        &font,
                                        char_width,
                                        row_height,
                                        pty_cols,
                                        total_rows as u16,
                                    );
                                    drag_state = Some(SelectionDragState {
                                        start_pos: pos,
                                        anchor: cell,
                                        dragging: false,
                                    });
                                } else {
                                    drag_state = None;
                                }
                            } else if primary_down {
                                if let (Some(mut ds), Some(pos)) = (drag_state, interact_pos) {
                                    if ds.dragging || pos.distance(ds.start_pos) >= 4.0 {
                                        ds.dragging = true;
                                        let head = pos_to_cell_0based(
                                            ui,
                                            &lines,
                                            origin,
                                            pos,
                                            &font,
                                            char_width,
                                            row_height,
                                            pty_cols,
                                            total_rows as u16,
                                        );
                                        selection = Some(TerminalSelection {
                                            anchor: ds.anchor,
                                            head,
                                        });
                                        suppress_tui_mouse = true;
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                                    }
                                    drag_state = Some(ds);
                                }
                            } else if primary_released
                                && let Some(ds) = drag_state.take()
                            {
                                if ds.dragging {
                                    suppress_tui_mouse = true;
                                    auto_copy_selection = true;
                                } else {
                                    // Plain single click clears prior text selection
                                    selection = None;
                                }
                            }
                        }

                        // Paint each PTY row at exact y = origin.y + r * row_height
                        // so full-screen TUIs (e.g. Copilot CLI) anchor flush at the bottom
                        // and the cursor aligns 1:1 with the character grid.
                        for r in 0..pty_rows {
                            let mut job = LayoutJob::default();
                            job.wrap.max_width = f32::INFINITY;
                            let mut active_style = None;
                            let mut active_text = String::new();
                            let mut active_start_col = 0;
                            let mut bold_runs = Vec::new();

                            for col in 0..pty_cols {
                                let Some(cell) = term.cell(r as u16, col) else {
                                    break;
                                };
                                if cell.is_wide_continuation() {
                                    continue;
                                }
                                let style = terminal::terminal_cell_style(
                                    cell,
                                    theme::TEXT_PRIMARY,
                                    theme::BG_TERMINAL,
                                );
                                if let Some(previous_style) =
                                    active_style.filter(|active| *active != style)
                                {
                                    append_terminal_run(
                                        &mut job,
                                        &mut bold_runs,
                                        previous_style,
                                        active_start_col,
                                        std::mem::take(&mut active_text),
                                        &font,
                                    );
                                    active_start_col = col as usize;
                                } else if active_style.is_none() {
                                    active_start_col = col as usize;
                                }
                                active_style = Some(style);
                                active_text.push_str(if cell.has_contents() {
                                    cell.contents()
                                } else {
                                    " "
                                });
                            }
                            if let Some(style) = active_style {
                                append_terminal_run(
                                    &mut job,
                                    &mut bold_runs,
                                    style,
                                    active_start_col,
                                    active_text,
                                    &font,
                                );
                            }

                            let galley = ui.fonts_mut(|f| f.layout_job(job));
                            let y = origin.y + r as f32 * row_height;
                            painter.galley(egui::pos2(origin.x, y), galley, theme::TEXT_PRIMARY);

                            for run in bold_runs {
                                let mut bold_job = LayoutJob::default();
                                bold_job.wrap.max_width = f32::INFINITY;
                                let mut format = terminal_text_format(run.style, &font);
                                format.background = Color32::TRANSPARENT;
                                bold_job.append(&run.text, 0.0, format);
                                let bold_galley = ui.fonts_mut(|f| f.layout_job(bold_job));
                                painter.galley(
                                    egui::pos2(
                                        origin.x + run.start_col as f32 * char_width + 0.35,
                                        y,
                                    ),
                                    bold_galley,
                                    theme::TEXT_PRIMARY,
                                );
                            }
                        }

                        // Paint text selection highlight overlay
                        if let Some(sel) = selection {
                            let ((r0, c0), (r1, c1)) = sel.ordered();
                            let sel_fill = theme::ACCENT.gamma_multiply(0.35);
                            for row in r0..=r1 {
                                let row_idx = row as usize;
                                let line = lines.get(row_idx).copied().unwrap_or("");
                                let start_col = if row == r0 { c0 as usize } else { 0 };
                                let end_col = if row == r1 {
                                    (c1 as usize + 1).min(pty_cols as usize)
                                } else {
                                    pty_cols as usize
                                };
                                if end_col <= start_col {
                                    continue;
                                }
                                let x0 = origin.x
                                    + measure_cursor_x(ui, line, start_col, &font, char_width);
                                let x1 = origin.x
                                    + measure_cursor_x(ui, line, end_col, &font, char_width);
                                let y0 = origin.y + f32::from(row) * row_height;
                                let sel_rect = egui::Rect::from_min_max(
                                    egui::pos2(x0, y0),
                                    egui::pos2(x1.max(x0 + char_width * 0.5), y0 + row_height),
                                );
                                painter.rect_filled(sel_rect, 2.0, sel_fill);
                            }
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

                // Auto-copy selected text to clipboard upon completing selection
                let toast_id = ui.scope_id().with(("terminal-copied-toast", session_salt));
                let now = ui.ctx().input(|i| i.time);
                if auto_copy_selection && let Some(sel) = selection {
                    let text = term.selected_text(sel.anchor, sel.head);
                    if !text.is_empty() {
                        ui.ctx().copy_text(text);
                        ui.ctx().data_mut(|d| d.insert_temp(toast_id, now + 1.2));
                    }
                }
                if let Some(until) = ui.ctx().data(|d| d.get_temp::<f64>(toast_id)) {
                    if now < until {
                        let painter = ui.painter();
                        let toast_font = FontId::proportional(11.5);
                        let galley = painter.layout_no_wrap(
                            "✓ 已复制".to_string(),
                            toast_font,
                            theme::GREEN,
                        );
                        let pad = vec2(10.0, 5.0);
                        let size = galley.size() + pad * 2.0;
                        let toast_rect = egui::Rect::from_min_size(
                            egui::pos2(area_rect.max.x - size.x - 8.0, area_rect.min.y + 6.0),
                            size,
                        );
                        painter.rect_filled(toast_rect, CornerRadius::same(6), theme::BG_ELEVATED);
                        painter.rect_stroke(
                            toast_rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0, theme::GREEN.gamma_multiply(0.5)),
                            egui::StrokeKind::Inside,
                        );
                        painter.galley(toast_rect.min + pad, galley, theme::GREEN);
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(200));
                    } else {
                        ui.ctx().data_mut(|d| d.remove::<f64>(toast_id));
                    }
                }

                // Right-click context menu for copying text
                let ctx_for_menu = ui.ctx().clone();
                response.context_menu(|ui| {
                    let copy_sel_btn =
                        ui.add_enabled(selection.is_some(), egui::Button::new("复制选中内容 (⌘C)"));
                    if copy_sel_btn.clicked() {
                        if let Some(sel) = selection {
                            let text = term.selected_text(sel.anchor, sel.head);
                            if !text.is_empty() {
                                ctx_for_menu.copy_text(text);
                            }
                        }
                        ui.close();
                    }
                    if ui.button("复制全部内容").clicked() {
                        let all = term.plain_contents();
                        if !all.is_empty() {
                            ctx_for_menu.copy_text(all);
                        }
                        ui.close();
                    }
                    if selection.is_some() && ui.button("清除选区").clicked() {
                        selection = None;
                        ui.close();
                    }
                });

                ui.ctx().data_mut(|d| {
                    if let Some(sel) = selection {
                        d.insert_temp(sel_id, sel);
                    } else {
                        d.remove::<TerminalSelection>(sel_id);
                    }
                    if let Some(ds) = drag_state {
                        d.insert_temp(drag_id, ds);
                    } else {
                        d.remove::<SelectionDragState>(drag_id);
                    }
                });

                if !modal_open && !suppress_tui_mouse {
                    handle_terminal_mouse(
                        ui.ctx(),
                        term,
                        area_rect,
                        grid_origin,
                        char_width,
                        row_height,
                    );
                }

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
    });

    action
}

fn handle_terminal_mouse(
    ctx: &egui::Context,
    term: &mut terminal::TerminalSession,
    area_rect: egui::Rect,
    grid_origin: egui::Pos2,
    char_width: f32,
    row_height: f32,
) {
    let (mode, encoding) = term.mouse_protocol();
    if mode == vt100::MouseProtocolMode::None {
        return;
    }

    let max_cols = i32::from(term.cols().max(1));
    let max_rows = i32::from(term.rows().max(1));
    let pos_to_cell = |pos: egui::Pos2| -> (u16, u16) {
        let col = (((pos.x - grid_origin.x) / char_width).floor() as i32 + 1).clamp(1, max_cols);
        let row = (((pos.y - grid_origin.y) / row_height).floor() as i32 + 1).clamp(1, max_rows);
        (col as u16, row as u16)
    };

    let modifier_bits = |m: egui::Modifiers| -> u8 {
        let mut bits = 0u8;
        if m.shift {
            bits |= 4;
        }
        if m.alt {
            bits |= 8;
        }
        if m.ctrl {
            bits |= 16;
        }
        bits
    };

    let (events, hover_pos) = ctx.input(|input| (input.events.clone(), input.pointer.hover_pos()));

    for event in events {
        match event {
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } if area_rect.contains(pos) => {
                let base_btn = match button {
                    egui::PointerButton::Primary => 0u8,
                    egui::PointerButton::Middle => 1u8,
                    egui::PointerButton::Secondary => 2u8,
                    _ => continue,
                };
                let (col, row) = pos_to_cell(pos);
                let cb = base_btn | modifier_bits(modifiers);
                if let Some(bytes) =
                    terminal::encode_mouse_event(mode, encoding, cb, col, row, pressed)
                {
                    let _ = term.send(&bytes);
                }
            }
            egui::Event::MouseWheel {
                delta, modifiers, ..
            } => {
                let Some(pos) = hover_pos.filter(|p| area_rect.contains(*p)) else {
                    continue;
                };
                let wheel_btn = if delta.y > 0.0 {
                    64u8
                } else if delta.y < 0.0 {
                    65u8
                } else {
                    continue;
                };
                let (col, row) = pos_to_cell(pos);
                let cb = wheel_btn | modifier_bits(modifiers);
                if let Some(bytes) =
                    terminal::encode_mouse_event(mode, encoding, cb, col, row, true)
                {
                    let _ = term.send(&bytes);
                }
            }
            _ => {}
        }
    }
}

fn handle_terminal_input(
    ctx: &egui::Context,
    term: &mut terminal::TerminalSession,
    ime_preedit: &mut String,
    selection: &mut Option<TerminalSelection>,
) {
    let events = ctx.input(|input| input.events.clone());
    let mut ime_handled_in_frame = false;

    for event in events {
        match event {
            egui::Event::Copy => {
                if let Some(sel) = *selection {
                    let text = term.selected_text(sel.anchor, sel.head);
                    if !text.is_empty() {
                        ctx.copy_text(text);
                    }
                }
            }
            egui::Event::Cut => {
                if let Some(sel) = selection.take() {
                    let text = term.selected_text(sel.anchor, sel.head);
                    if !text.is_empty() {
                        ctx.copy_text(text);
                    }
                    if let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head) {
                        let _ = term.send(&bytes);
                    }
                }
            }
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                *ime_preedit = text;
                ime_handled_in_frame = true;
            }
            egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                ime_preedit.clear();
                ime_handled_in_frame = true;
                if !text.is_empty() {
                    if let Some(sel) = selection.take()
                        && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
                    {
                        let _ = term.send(&bytes);
                    }
                    let _ = term.send(text.as_bytes());
                }
            }
            egui::Event::Ime(_) => {
                ime_handled_in_frame = true;
            }
            egui::Event::Text(text) => {
                if ime_preedit.is_empty() && !text.is_empty() {
                    if let Some(sel) = selection.take()
                        && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
                    {
                        let _ = term.send(&bytes);
                    }
                    let _ = term.send(text.as_bytes());
                }
            }
            egui::Event::Paste(text) => {
                if !text.is_empty() {
                    if let Some(sel) = selection.take()
                        && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
                    {
                        let _ = term.send(&bytes);
                    }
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
                if matches!(key, egui::Key::Backspace | egui::Key::Delete)
                    && !modifiers.ctrl
                    && let Some(sel) = selection.take()
                    && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
                {
                    let _ = term.send(&bytes);
                    continue;
                }
                if let Some(bytes) = terminal::terminal_key_bytes(key, modifiers) {
                    *selection = None;
                    let _ = term.send(&bytes);
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pos_to_cell_0based(
    ui: &Ui,
    lines: &[&str],
    origin: egui::Pos2,
    pos: egui::Pos2,
    font: &FontId,
    char_width: f32,
    row_height: f32,
    max_cols: u16,
    max_rows: u16,
) -> (u16, u16) {
    let row = ((pos.y - origin.y) / row_height)
        .floor()
        .clamp(0.0, f32::from(max_rows.saturating_sub(1))) as u16;
    let rel_x = (pos.x - origin.x).max(0.0);
    let line = lines.get(row as usize).copied().unwrap_or("");
    let max_c = max_cols.saturating_sub(1) as usize;

    let mut prefix = String::new();
    let mut prev_x = 0.0f32;
    let mut col = 0usize;

    for ch in line.chars() {
        let w = char_display_width(ch);
        prefix.push(ch);
        let next_x = ui.fonts_mut(|f| {
            f.layout_no_wrap(prefix.clone(), font.clone(), Color32::WHITE)
                .size()
                .x
        });
        if rel_x < (prev_x + next_x) * 0.5 {
            return (row, col.min(max_c) as u16);
        }
        prev_x = next_x;
        col += w;
        if col >= max_c {
            return (row, max_c as u16);
        }
    }

    let extra = ((rel_x - prev_x).max(0.0) / char_width).floor() as usize;
    (row, (col + extra).min(max_c) as u16)
}

fn select_word_bounds(line: &str, target_col: u16) -> (u16, u16) {
    let mut cells: Vec<(usize, usize, char)> = Vec::new();
    let mut col = 0usize;
    for ch in line.chars() {
        let w = char_display_width(ch).max(1);
        cells.push((col, col + w - 1, ch));
        col += w;
    }
    let target = target_col as usize;
    let Some(hit) = cells.iter().position(|(s, e, _)| target >= *s && target <= *e) else {
        return (target_col, target_col);
    };
    let is_word = |ch: char| !ch.is_whitespace();
    if !is_word(cells[hit].2) {
        return (cells[hit].0 as u16, cells[hit].1 as u16);
    }
    let mut start = hit;
    while start > 0 && is_word(cells[start - 1].2) {
        start -= 1;
    }
    let mut end = hit;
    while end + 1 < cells.len() && is_word(cells[end + 1].2) {
        end += 1;
    }
    (cells[start].0 as u16, cells[end].1 as u16)
}

/// Computes the exact pixel X offset of terminal column `target_col` on `line`,
/// accounting for wide CJK glyphs whose rendered advance may differ from `2 * char_width`.
fn measure_cursor_x(
    ui: &Ui,
    line: &str,
    target_col: usize,
    font: &FontId,
    char_width: f32,
) -> f32 {
    if target_col == 0 {
        return 0.0;
    }
    let mut prefix = String::new();
    let mut cols_used = 0usize;
    for ch in line.chars() {
        let w = char_display_width(ch);
        if cols_used + w > target_col {
            break;
        }
        prefix.push(ch);
        cols_used += w;
        if cols_used == target_col {
            break;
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
