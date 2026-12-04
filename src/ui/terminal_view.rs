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

fn terminal_foreground_color(style: terminal::TerminalCellStyle) -> Color32 {
    if style.dim {
        style.foreground.gamma_multiply(0.55)
    } else {
        style.foreground
    }
}

fn terminal_glyph_format(style: terminal::TerminalCellStyle, font: &FontId) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color: terminal_foreground_color(style),
        background: Color32::TRANSPARENT,
        italics: style.italic,
        underline: Stroke::NONE,
        ..Default::default()
    }
}

fn same_glyph_style(a: terminal::TerminalCellStyle, b: terminal::TerminalCellStyle) -> bool {
    a.foreground == b.foreground && a.bold == b.bold && a.dim == b.dim && a.italic == b.italic
}

fn paint_terminal_run(
    ui: &mut Ui,
    painter: &egui::Painter,
    pos: egui::Pos2,
    text: &str,
    style: terminal::TerminalCellStyle,
    font: &FontId,
) {
    if text.is_empty() {
        return;
    }
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.append(text, 0.0, terminal_glyph_format(style, font));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    if style.bold {
        painter.galley(pos, galley.clone(), theme::text_primary());
        painter.galley(egui::pos2(pos.x + 0.45, pos.y), galley, theme::text_primary());
    } else {
        painter.galley(pos, galley, theme::text_primary());
    }
}

fn paint_block_element(painter: &egui::Painter, rect: egui::Rect, ch: char, color: Color32) -> bool {
    let w = rect.width();
    let h = rect.height();
    let mid_x = rect.min.x + w * 0.5;
    let mid_y = rect.min.y + h * 0.5;

    let fill = |r: egui::Rect, c: Color32| {
        painter.rect_filled(r, 0.0, c);
    };
    let q_tl = egui::Rect::from_min_max(rect.min, egui::pos2(mid_x, mid_y));
    let q_tr = egui::Rect::from_min_max(egui::pos2(mid_x, rect.min.y), egui::pos2(rect.max.x, mid_y));
    let q_bl = egui::Rect::from_min_max(egui::pos2(rect.min.x, mid_y), egui::pos2(mid_x, rect.max.y));
    let q_br = egui::Rect::from_min_max(egui::pos2(mid_x, mid_y), rect.max);

    match ch {
        '\u{2580}' => fill(
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, mid_y)),
            color,
        ),
        '\u{2581}'..='\u{2587}' => {
            let eighths = (ch as u32 - 0x2580) as f32;
            let top = rect.max.y - h * (eighths / 8.0);
            fill(
                egui::Rect::from_min_max(egui::pos2(rect.min.x, top), rect.max),
                color,
            );
        }
        '\u{2588}' => fill(rect, color),
        '\u{2589}'..='\u{258F}' => {
            let eighths = (0x2590 - ch as u32) as f32;
            let right = rect.min.x + w * (eighths / 8.0);
            fill(
                egui::Rect::from_min_max(rect.min, egui::pos2(right, rect.max.y)),
                color,
            );
        }
        '\u{2590}' => fill(
            egui::Rect::from_min_max(egui::pos2(mid_x, rect.min.y), rect.max),
            color,
        ),
        '\u{2591}' => fill(rect, color.gamma_multiply(0.25)),
        '\u{2592}' => fill(rect, color.gamma_multiply(0.50)),
        '\u{2593}' => fill(rect, color.gamma_multiply(0.75)),
        '\u{2594}' => fill(
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.min.y + h / 8.0)),
            color,
        ),
        '\u{2595}' => fill(
            egui::Rect::from_min_max(egui::pos2(rect.max.x - w / 8.0, rect.min.y), rect.max),
            color,
        ),
        '\u{2596}' => fill(q_bl, color),
        '\u{2597}' => fill(q_br, color),
        '\u{2598}' => fill(q_tl, color),
        '\u{2599}' => {
            fill(q_tl, color);
            fill(q_bl, color);
            fill(q_br, color);
        }
        '\u{259A}' => {
            fill(q_tl, color);
            fill(q_br, color);
        }
        '\u{259B}' => {
            fill(q_tl, color);
            fill(q_tr, color);
            fill(q_bl, color);
        }
        '\u{259C}' => {
            fill(q_tl, color);
            fill(q_tr, color);
            fill(q_br, color);
        }
        '\u{259D}' => fill(q_tr, color),
        '\u{259E}' => {
            fill(q_tr, color);
            fill(q_bl, color);
        }
        '\u{259F}' => {
            fill(q_tr, color);
            fill(q_bl, color);
            fill(q_br, color);
        }
        _ => return false,
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn paint_terminal_row(
    ui: &mut Ui,
    term: &terminal::TerminalSession,
    row: u16,
    pty_cols: u16,
    origin: egui::Pos2,
    char_width: f32,
    row_height: f32,
    font: &FontId,
) {
    let painter = ui.painter().clone();
    let y = origin.y + f32::from(row) * row_height;
    let y_next = origin.y + f32::from(row + 1) * row_height;

    // Pass 1: paint merged cell background rectangles on the exact terminal grid.
    let mut bg_run: Option<(u16, u16, Color32)> = None;
    for col in 0..pty_cols {
        let Some(cell) = term.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let span = if cell.is_wide() { 2u16 } else { 1u16 }.min(pty_cols.saturating_sub(col));
        let style = terminal::terminal_cell_style(cell, theme::text_primary(), theme::bg_terminal());
        if style.background != theme::bg_terminal() {
            match bg_run {
                Some((start, end, color)) if end == col && color == style.background => {
                    bg_run = Some((start, col + span, color));
                }
                Some((start, end, color)) => {
                    painter.rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(origin.x + f32::from(start) * char_width, y),
                            egui::pos2(origin.x + f32::from(end) * char_width, y_next),
                        ),
                        0.0,
                        color,
                    );
                    bg_run = Some((col, col + span, style.background));
                }
                None => {
                    bg_run = Some((col, col + span, style.background));
                }
            }
        } else if let Some((start, end, color)) = bg_run.take() {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(origin.x + f32::from(start) * char_width, y),
                    egui::pos2(origin.x + f32::from(end) * char_width, y_next),
                ),
                0.0,
                color,
            );
        }
    }
    if let Some((start, end, color)) = bg_run {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(origin.x + f32::from(start) * char_width, y),
                egui::pos2(origin.x + f32::from(end) * char_width, y_next),
            ),
            0.0,
            color,
        );
    }

    // Pass 2: paint foreground glyphs and underlines locked to exact grid columns.
    let mut ascii_run: Option<(u16, terminal::TerminalCellStyle, String)> = None;
    let mut ul_run: Option<(u16, u16, Color32)> = None;
    let underline_y = y + row_height - 1.5;

    let flush_ascii =
        |ui: &mut Ui, run: &mut Option<(u16, terminal::TerminalCellStyle, String)>| {
            if let Some((start_col, style, text)) = run.take() {
                let trimmed = text.trim_end_matches(' ');
                if !trimmed.is_empty() {
                    paint_terminal_run(
                        ui,
                        &painter,
                        egui::pos2(origin.x + f32::from(start_col) * char_width, y),
                        trimmed,
                        style,
                        font,
                    );
                }
            }
        };

    for col in 0..pty_cols {
        let Some(cell) = term.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let span = if cell.is_wide() { 2u16 } else { 1u16 }.min(pty_cols.saturating_sub(col));
        let style = terminal::terminal_cell_style(cell, theme::text_primary(), theme::bg_terminal());

        if style.underline {
            let fg = terminal_foreground_color(style);
            match ul_run {
                Some((start, end, color)) if end == col && color == fg => {
                    ul_run = Some((start, col + span, color));
                }
                Some((start, end, color)) => {
                    painter.hline(
                        (origin.x + f32::from(start) * char_width)
                            ..=(origin.x + f32::from(end) * char_width),
                        underline_y,
                        Stroke::new(1.0, color),
                    );
                    ul_run = Some((col, col + span, fg));
                }
                None => {
                    ul_run = Some((col, col + span, fg));
                }
            }
        } else if let Some((start, end, color)) = ul_run.take() {
            painter.hline(
                (origin.x + f32::from(start) * char_width)
                    ..=(origin.x + f32::from(end) * char_width),
                underline_y,
                Stroke::new(1.0, color),
            );
        }

        let contents = if cell.has_contents() {
            cell.contents()
        } else {
            ""
        };
        if contents.is_empty() || contents == " " {
            if let Some((_, run_style, ref mut text)) = ascii_run {
                if same_glyph_style(run_style, style) {
                    text.push(' ');
                } else {
                    flush_ascii(ui, &mut ascii_run);
                }
            }
            continue;
        }

        let is_ascii_graphic =
            !cell.is_wide() && contents.len() == 1 && contents.as_bytes()[0].is_ascii_graphic();
        if is_ascii_graphic {
            match &mut ascii_run {
                Some((_, run_style, text)) if same_glyph_style(*run_style, style) => {
                    text.push_str(contents);
                }
                _ => {
                    flush_ascii(ui, &mut ascii_run);
                    ascii_run = Some((col, style, contents.to_string()));
                }
            }
        } else {
            flush_ascii(ui, &mut ascii_run);
            let cell_rect = egui::Rect::from_min_max(
                egui::pos2(origin.x + f32::from(col) * char_width, y),
                egui::pos2(origin.x + f32::from(col + span) * char_width, y_next),
            );
            let mut chars = contents.chars();
            if let (Some(ch), None) = (chars.next(), chars.next())
                && paint_block_element(&painter, cell_rect, ch, terminal_foreground_color(style))
            {
                continue;
            }

            let mut job = LayoutJob::default();
            job.wrap.max_width = f32::INFINITY;
            job.append(contents, 0.0, terminal_glyph_format(style, font));
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let slot_x = cell_rect.min.x;
            let slot_w = cell_rect.width();
            let draw_x = slot_x + ((slot_w - galley.size().x) * 0.5).max(0.0);
            let draw_pos = egui::pos2(draw_x, y);
            if style.bold {
                painter.galley(draw_pos, galley.clone(), theme::text_primary());
                painter.galley(
                    egui::pos2(draw_pos.x + 0.45, draw_pos.y),
                    galley,
                    theme::text_primary(),
                );
            } else {
                painter.galley(draw_pos, galley, theme::text_primary());
            }
        }
    }

    flush_ascii(ui, &mut ascii_run);
    if let Some((start, end, color)) = ul_run {
        painter.hline(
            (origin.x + f32::from(start) * char_width)..=(origin.x + f32::from(end) * char_width),
            underline_y,
            Stroke::new(1.0, color),
        );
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
                    .color(theme::text_muted()),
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
                        .color(theme::text_secondary()),
                );
                ui.add_space(10.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("+ 新建会话").color(Color32::WHITE))
                            .fill(theme::accent())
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
            .fill(theme::bg_terminal())
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_size(vec2(ui.available_width(), inner_height));
                ui.set_max_height(inner_height);

                if let Some(err) = terminal_error {
                    ui.label(RichText::new(err).color(theme::red()).size(12.5));
                    ui.add_space(6.0);
                }

                let Some(term) = session.terminal.as_mut() else {
                    ui.label(
                        RichText::new("正在初始化终端会话...")
                            .monospace()
                            .color(theme::text_muted()),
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
                        let cursor = term.cursor_position();
                        let pty_cols = term.cols();
                        let pty_rows = term.rows() as usize;
                        let total_rows = pty_rows;
                        let (grid_rect, _) = ui.allocate_exact_size(
                            vec2(viewport.width(), total_rows as f32 * row_height),
                            Sense::hover(),
                        );
                        let origin = grid_rect.min;
                        grid_origin = origin;
                        let painter = ui.painter().clone();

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
                                        origin,
                                        pos,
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
                                        origin,
                                        pos,
                                        char_width,
                                        row_height,
                                        pty_cols,
                                        total_rows as u16,
                                    );
                                    let contents = term.plain_contents();
                                    let target_line =
                                        contents.split('\n').nth(row as usize).unwrap_or("");
                                    let (c0, c1) = select_word_bounds(target_line, col);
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
                                        origin,
                                        pos,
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
                                            origin,
                                            pos,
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

                        // Paint each PTY row on the exact fixed character cell grid
                        // so wide CJK glyphs, bold runs, and right-edge TUI scrollbars stay aligned.
                        for r in 0..pty_rows {
                            paint_terminal_row(
                                ui,
                                term,
                                r as u16,
                                pty_cols,
                                origin,
                                char_width,
                                row_height,
                                &font,
                            );
                        }

                        // Paint text selection highlight overlay
                        if let Some(sel) = selection {
                            let ((r0, c0), (r1, c1)) = sel.ordered();
                            let sel_fill = theme::accent().gamma_multiply(0.35);
                            for row in r0..=r1 {
                                let start_col = if row == r0 { c0 as usize } else { 0 };
                                let end_col = if row == r1 {
                                    (c1 as usize + 1).min(pty_cols as usize)
                                } else {
                                    pty_cols as usize
                                };
                                if end_col <= start_col {
                                    continue;
                                }
                                let x0 = origin.x + start_col as f32 * char_width;
                                let x1 = origin.x + end_col as f32 * char_width;
                                let y0 = origin.y + f32::from(row) * row_height;
                                let sel_rect = egui::Rect::from_min_max(
                                    egui::pos2(x0, y0),
                                    egui::pos2(x1.max(x0 + char_width * 0.5), y0 + row_height),
                                );
                                painter.rect_filled(sel_rect, 2.0, sel_fill);
                            }
                        }

                        if let Some((row, col)) = cursor {
                            let cx = origin.x + f32::from(col) * char_width;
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
                                            theme::text_primary(),
                                        )
                                    });
                                    let preedit_w = preedit_galley.size().x.max(char_width);
                                    let preedit_rect = egui::Rect::from_min_size(
                                        egui::pos2(cx, cy),
                                        vec2(preedit_w + 4.0, row_height),
                                    );
                                    painter.rect_filled(preedit_rect, 2.0, theme::bg_inset());
                                    painter.galley(
                                        egui::pos2(cx + 2.0, cy),
                                        preedit_galley,
                                        theme::text_primary(),
                                    );
                                    painter.hline(
                                        preedit_rect.x_range(),
                                        preedit_rect.max.y - 1.0,
                                        Stroke::new(1.5, theme::accent()),
                                    );
                                    ime_cursor_rect = egui::Rect::from_min_size(
                                        egui::pos2(preedit_rect.max.x, cy),
                                        vec2(2.0, row_height),
                                    );
                                } else {
                                    painter.rect_filled(
                                        cursor_rect,
                                        1.0,
                                        theme::accent().gamma_multiply(0.55),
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
                            theme::green(),
                        );
                        let pad = vec2(10.0, 5.0);
                        let size = galley.size() + pad * 2.0;
                        let toast_rect = egui::Rect::from_min_size(
                            egui::pos2(area_rect.max.x - size.x - 8.0, area_rect.min.y + 6.0),
                            size,
                        );
                        painter.rect_filled(toast_rect, CornerRadius::same(6), theme::bg_elevated());
                        painter.rect_stroke(
                            toast_rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0, theme::green().gamma_multiply(0.5)),
                            egui::StrokeKind::Inside,
                        );
                        painter.galley(toast_rect.min + pad, galley, theme::green());
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(200));
                    } else {
                        ui.ctx().data_mut(|d| d.remove::<f64>(toast_id));
                    }
                }

                // Right-click pastes clipboard text or screenshot image directly into the terminal (no floating context menu)
                if !modal_open && response.secondary_clicked() {
                    *terminal_focused = true;
                    ui.memory_mut(|m| m.request_focus(canvas_id));
                    suppress_tui_mouse = true;
                    paste_clipboard_into_terminal(term, &mut selection);
                }

                // Drag-and-drop files onto the terminal inserts their paths into the input
                if !modal_open {
                    let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
                    if !dropped_files.is_empty() {
                        let paths: Vec<std::path::PathBuf> = dropped_files
                            .into_iter()
                            .map(|f| f.path().to_path_buf())
                            .collect();
                        let payload = format_dropped_file_paths(&paths);
                        if !payload.is_empty() {
                            *terminal_focused = true;
                            ui.memory_mut(|m| m.request_focus(canvas_id));
                            if let Some(sel) = selection.take()
                                && let Some(bytes) =
                                    term.selection_delete_bytes(sel.anchor, sel.head)
                            {
                                let _ = term.send(&bytes);
                            }
                            let _ = term.send_paste(&payload);
                        }
                    }

                    let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
                    if hovering_files {
                        let painter = ui.painter();
                        let drop_rect = area_rect.shrink(4.0);
                        painter.rect_filled(
                            drop_rect,
                            egui::CornerRadius::same(8),
                            theme::accent().gamma_multiply(0.10),
                        );
                        painter.rect_stroke(
                            drop_rect,
                            egui::CornerRadius::same(8),
                            egui::Stroke::new(1.5, theme::accent()),
                            egui::StrokeKind::Inside,
                        );
                        let hint_galley = painter.layout_no_wrap(
                            "松开鼠标以插入文件路径".to_string(),
                            egui::FontId::proportional(13.0),
                            theme::text_primary(),
                        );
                        let hint_pad = egui::vec2(14.0, 8.0);
                        let hint_size = hint_galley.size() + hint_pad * 2.0;
                        let hint_rect = egui::Rect::from_center_size(drop_rect.center(), hint_size);
                        painter.rect_filled(
                            hint_rect,
                            egui::CornerRadius::same(6),
                            theme::bg_elevated(),
                        );
                        painter.rect_stroke(
                            hint_rect,
                            egui::CornerRadius::same(6),
                            egui::Stroke::new(1.0, theme::accent()),
                            egui::StrokeKind::Inside,
                        );
                        painter.galley(hint_rect.min + hint_pad, hint_galley, theme::text_primary());
                    }
                }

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
    let mut paste_handled_in_frame = false;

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
                    paste_handled_in_frame = true;
                    if let Some(sel) = selection.take()
                        && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
                    {
                        let _ = term.send(&bytes);
                    }
                    let _ = term.send_paste(&text);
                }
            }
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if !ime_preedit.is_empty() || ime_handled_in_frame {
                    continue;
                }
                if modifiers.command {
                    if key == egui::Key::V
                        && !modifiers.ctrl
                        && !modifiers.alt
                        && !paste_handled_in_frame
                    {
                        paste_clipboard_into_terminal(term, selection);
                        paste_handled_in_frame = true;
                    }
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

fn pos_to_cell_0based(
    origin: egui::Pos2,
    pos: egui::Pos2,
    char_width: f32,
    row_height: f32,
    max_cols: u16,
    max_rows: u16,
) -> (u16, u16) {
    let row = ((pos.y - origin.y) / row_height)
        .floor()
        .clamp(0.0, f32::from(max_rows.saturating_sub(1))) as u16;
    let col = ((pos.x - origin.x) / char_width)
        .floor()
        .clamp(0.0, f32::from(max_cols.saturating_sub(1))) as u16;
    (row, col)
}

fn select_word_bounds(line: &str, target_col: u16) -> (u16, u16) {
    let mut cells: Vec<(usize, usize, char)> = Vec::new();
    let mut col = 0usize;
    for ch in line.chars() {
        let w = crate::terminal::char_display_width(ch).max(1);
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

fn paste_clipboard_into_terminal(
    term: &mut terminal::TerminalSession,
    selection: &mut Option<TerminalSelection>,
) {
    let payload = if let Some(text) = read_system_clipboard_text().filter(|t| !t.is_empty()) {
        text
    } else if let Some(img_path) = save_system_clipboard_image_to_temp_png() {
        format_terminal_file_path(&img_path)
    } else {
        return;
    };

    if let Some(sel) = selection.take()
        && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
    {
        let _ = term.send(&bytes);
    }
    let _ = term.send_paste(&payload);
}

fn format_terminal_file_path(path: &std::path::Path) -> String {
    let s = path.to_string_lossy();
    if s.chars()
        .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '\\' | '(' | ')' | '&' | ';' | '$' | '`'))
    {
        let escaped = s.replace('\'', "'\\''");
        format!("'{escaped}'")
    } else {
        s.into_owned()
    }
}

fn format_dropped_file_paths(paths: &[std::path::PathBuf]) -> String {
    paths
        .iter()
        .map(|p| format_terminal_file_path(p))
        .collect::<Vec<_>>()
        .join(" ")
}

fn next_clipboard_image_temp_path() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("copilot-paste-{ts}-{seq}.png"))
}

fn save_system_clipboard_image_to_temp_png() -> Option<std::path::PathBuf> {
    let out_path = next_clipboard_image_temp_path();

    #[cfg(target_os = "macos")]
    {
        let script = r#"
ObjC.import("AppKit");
function run(argv) {
  const outPath = argv[0];
  const pb = $.NSPasteboard.generalPasteboard;
  let pngData = pb.dataForType($.NSPasteboardTypePNG);
  if (!pngData || pngData.isNil()) {
    const tiffData = pb.dataForType($.NSPasteboardTypeTIFF);
    if (tiffData && !tiffData.isNil()) {
      const rep = $.NSBitmapImageRep.imageRepWithData(tiffData);
      if (rep && !rep.isNil()) {
        pngData = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $());
      }
    }
  }
  if (!pngData || pngData.isNil()) {
    return "";
  }
  const ok = pngData.writeToFileAtomically(outPath, true);
  return ok ? outPath : "";
}
"#;
        let output = std::process::Command::new("osascript")
            .args(["-l", "JavaScript", "-e", script])
            .arg(&out_path)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let written = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !written.is_empty() && out_path.is_file() {
            Some(out_path)
        } else {
            None
        }
    }

    #[cfg(target_os = "linux")]
    {
        for (cmd, args) in [
            ("wl-paste", &["--type", "image/png"][..]),
            ("xclip", &["-selection", "clipboard", "-t", "image/png", "-o"][..]),
        ] {
            if let Ok(output) = std::process::Command::new(cmd).args(args).output()
                && output.status.success()
                && !output.stdout.is_empty()
                && std::fs::write(&out_path, &output.stdout).is_ok()
            {
                return Some(out_path);
            }
        }
        None
    }

    #[cfg(target_os = "windows")]
    {
        let out_str = out_path.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $img = [System.Windows.Forms.Clipboard]::GetImage(); if ($img -ne $null) {{ $img.Save('{out_str}', [System.Drawing.Imaging.ImageFormat]::Png); 'ok' }}"
        );
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .output()
            .ok()?;
        if output.status.success()
            && String::from_utf8_lossy(&output.stdout).trim() == "ok"
            && out_path.is_file()
        {
            Some(out_path)
        } else {
            None
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = out_path;
        None
    }
}

fn read_system_clipboard_text() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("pbpaste").output().ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }
    #[cfg(target_os = "linux")]
    {
        for (cmd, args) in [
            ("wl-paste", &["--no-newline"][..]),
            ("xclip", &["-o", "-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--output"][..]),
        ] {
            if let Ok(output) = std::process::Command::new(cmd).args(args).output()
                && output.status.success()
                && let Ok(text) = String::from_utf8(output.stdout)
            {
                return Some(text);
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dropped_file_paths_and_bracketed_paste_safely() {
        let paths = vec![
            std::path::PathBuf::from("/tmp/screenshot.png"),
            std::path::PathBuf::from("/Users/test/My Folder/a'b.png"),
        ];
        assert_eq!(
            format_dropped_file_paths(&paths),
            "/tmp/screenshot.png '/Users/test/My Folder/a'\\''b.png'"
        );

        assert_eq!(
            terminal::encode_paste_bytes("/tmp/a.png", false),
            b"/tmp/a.png".to_vec()
        );
        assert_eq!(
            terminal::encode_paste_bytes("/tmp/a.png\x1b[201~injected", true),
            b"\x1b[200~/tmp/a.pnginjected\x1b[201~".to_vec()
        );
    }
}


