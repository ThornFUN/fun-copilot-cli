use std::path::{Path, PathBuf};

use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea, Sense,
    Stroke, TextFormat, Ui, text::LayoutJob, vec2,
};

use crate::model::{
    DEFAULT_TERMINAL_FONT_SIZE, MAX_TERMINAL_FONT_SIZE, MIN_TERMINAL_FONT_SIZE, Session,
};
use crate::terminal;
use crate::theme::{self, Icon};
use crate::ui::composer::{self, ComposerState};

fn terminal_default_colors() -> (Color32, Color32) {
    if theme::is_mobile_mode() {
        (
            Color32::from_rgb(0xe8, 0xe8, 0xea),
            Color32::from_rgb(0x1c, 0x1c, 0x1e),
        )
    } else {
        (theme::text_primary(), theme::bg_terminal())
    }
}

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

static MOBILE_SELECT_MODE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn is_mobile_select_mode() -> bool {
    MOBILE_SELECT_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_mobile_select_mode(enabled: bool) {
    MOBILE_SELECT_MODE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Clone, Copy, Default)]
struct MobileTouchState {
    scroll_last_y: Option<f32>,
    scroll_accum_y: f32,
    scroll_dragged: bool,
}

pub enum TerminalAction {
    RestartShell,
    LaunchCopilot,
    SendInterrupt,
    SendClear,
    CreateNewSession,
    OpenFileAt {
        path: PathBuf,
        line: Option<usize>,
    },
    FontSizeChanged,
}

#[derive(Clone, Debug, Default)]
struct TerminalSearchState {
    open: bool,
    query: String,
    current_idx: usize,
    focus_requested: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalLink {
    Url {
        url: String,
        start_col: u16,
        end_col: u16,
    },
    File {
        path: PathBuf,
        line: Option<usize>,
        start_col: u16,
        end_col: u16,
    },
}

impl TerminalLink {
    fn col_range(&self) -> (u16, u16) {
        match self {
            Self::Url {
                start_col, end_col, ..
            }
            | Self::File {
                start_col, end_col, ..
            } => (*start_col, *end_col),
        }
    }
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

/// Line-height multiplier applied in mobile portrait mode so more conversation lines fit on screen.
const MOBILE_LINE_HEIGHT_SCALE: f32 = 0.80;
/// Minimum line-height ratio relative to font size so glyphs remain legible without colliding.
const MOBILE_MIN_LINE_HEIGHT_RATIO: f32 = 1.12;

fn compute_terminal_row_height(raw_row_height: f32, font_size: f32, mobile: bool) -> f32 {
    if mobile {
        (raw_row_height * MOBILE_LINE_HEIGHT_SCALE)
            .max(font_size * MOBILE_MIN_LINE_HEIGHT_RATIO)
            .max(10.0)
    } else {
        raw_row_height.max(10.0)
    }
}

fn paint_terminal_run(
    ui: &mut Ui,
    painter: &egui::Painter,
    pos: egui::Pos2,
    row_height: f32,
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
    let draw_pos = egui::pos2(pos.x, pos.y + (row_height - galley.size().y) * 0.5);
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
    visual_row: u16,
    pty_cols: u16,
    origin: egui::Pos2,
    char_width: f32,
    row_height: f32,
    font: &FontId,
) {
    let painter = ui.painter().clone();
    let y = origin.y + f32::from(visual_row) * row_height;
    let y_next = origin.y + f32::from(visual_row + 1) * row_height;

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
        let (default_fg, default_bg) = terminal_default_colors();
        let style = terminal::terminal_cell_style(cell, default_fg, default_bg);
        if style.background != default_bg {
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
                        row_height,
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
        let (default_fg, default_bg) = terminal_default_colors();
        let style = terminal::terminal_cell_style(cell, default_fg, default_bg);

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
            let draw_y = y + (row_height - galley.size().y) * 0.5;
            let draw_pos = egui::pos2(draw_x, draw_y);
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

#[allow(clippy::too_many_arguments)]
pub fn render_terminal_view(
    ui: &mut Ui,
    project_dir: Option<&Path>,
    session: Option<&mut Session>,
    terminal_error: Option<&str>,
    terminal_focused: &mut bool,
    modal_open: bool,
    session_salt: (usize, usize),
    font_size: &mut f32,
) -> Option<TerminalAction> {
    let mut action = None;

    let (Some(project_dir), Some(session)) = (project_dir, session) else {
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

    let composer_id = ui.scope_id().with(("terminal-composer", session_salt));
    let mut composer_state = ui
        .ctx()
        .data(|d| d.get_temp::<ComposerState>(composer_id))
        .unwrap_or_default();
    let composer_input_id = ui.scope_id().with(("terminal-composer-input", session_salt));
    let composer_has_focus = ui.ctx().memory(|m| m.has_focus(composer_input_id));
    if composer_has_focus {
        *terminal_focused = false;
    }

    ui.vertical(|ui| {
        // In dedicated Mobile UI mode, give 100% of this container to the edge-to-edge PTY canvas
        // so Copilot CLI's interactive TUI option menus are never clipped or hidden.
        ui.spacing_mut().item_spacing.y = 0.0;
        let mobile_canvas_only = theme::is_mobile_mode();
        let body_height = ui.available_height().max(160.0);
        let composer_h = if mobile_canvas_only {
            0.0
        } else {
            composer_state
                .desired_height()
                .min((body_height * 0.45).max(110.0))
        };
        let term_outer_h = (body_height - composer_h).max(100.0);
        let (_, default_bg) = terminal_default_colors();
        let (frame, inner_height) = if mobile_canvas_only {
            let h = (term_outer_h - 8.0 - 16.0).max(80.0);
            let f = Frame::new()
                .fill(default_bg)
                .corner_radius(CornerRadius::same(14))
                .outer_margin(Margin {
                    left: 14,
                    right: 14,
                    top: 0,
                    bottom: 8,
                })
                .inner_margin(Margin::symmetric(12, 8));
            (f, h)
        } else {
            let h = (term_outer_h - 20.0).max(80.0);
            let f = Frame::new()
                .fill(default_bg)
                .inner_margin(Margin::symmetric(14, 10));
            (f, h)
        };

        frame.show(ui, |ui| {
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

                let (min_font, max_font) = if mobile_canvas_only {
                    (
                        crate::model::MIN_MOBILE_TERMINAL_FONT_SIZE,
                        crate::model::MAX_MOBILE_TERMINAL_FONT_SIZE,
                    )
                } else {
                    (MIN_TERMINAL_FONT_SIZE, MAX_TERMINAL_FONT_SIZE)
                };
                let clamped_size = font_size.clamp(min_font, max_font);
                *font_size = clamped_size;
                let font = FontId::monospace(clamped_size);
                let char_width = ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(4.0);
                let raw_row_height = ui.fonts_mut(|f| f.row_height(&font));
                let row_height =
                    compute_terminal_row_height(raw_row_height, clamped_size, mobile_canvas_only);

                let search_id = ui.scope_id().with(("terminal-search", session_salt));
                let mut search_state = ui
                    .ctx()
                    .data(|d| d.get_temp::<TerminalSearchState>(search_id))
                    .unwrap_or_default();

                // Terminal-level shortcuts: ⌘F (search), ⌘+/⌘=/⌘-/⌘0 (font zoom)
                if !modal_open {
                    ui.ctx().input_mut(|i| {
                        if i.consume_shortcut(&egui::KeyboardShortcut::new(
                            egui::Modifiers::COMMAND,
                            egui::Key::F,
                        )) {
                            search_state.open = true;
                            search_state.focus_requested = true;
                        }
                        if i.consume_shortcut(&egui::KeyboardShortcut::new(
                            egui::Modifiers::COMMAND,
                            egui::Key::Plus,
                        )) || i.consume_shortcut(&egui::KeyboardShortcut::new(
                            egui::Modifiers::COMMAND,
                            egui::Key::Equals,
                        )) {
                            *font_size = (*font_size + 1.0).clamp(MIN_TERMINAL_FONT_SIZE, MAX_TERMINAL_FONT_SIZE);
                            action = Some(TerminalAction::FontSizeChanged);
                        }
                        if i.consume_shortcut(&egui::KeyboardShortcut::new(
                            egui::Modifiers::COMMAND,
                            egui::Key::Minus,
                        )) {
                            *font_size = (*font_size - 1.0).clamp(MIN_TERMINAL_FONT_SIZE, MAX_TERMINAL_FONT_SIZE);
                            action = Some(TerminalAction::FontSizeChanged);
                        }
                        if i.consume_shortcut(&egui::KeyboardShortcut::new(
                            egui::Modifiers::COMMAND,
                            egui::Key::Num0,
                        )) {
                            *font_size = DEFAULT_TERMINAL_FONT_SIZE;
                            action = Some(TerminalAction::FontSizeChanged);
                        }
                    });
                }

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
                let terminal_active =
                    *terminal_focused && !modal_open && !other_wants_kb && !search_state.open;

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
                    if let Some(img_path) =
                        handle_terminal_input(ui.ctx(), term, &mut ime_preedit, &mut selection)
                    {
                        composer_state.add_path(ui.ctx(), img_path, true);
                        *terminal_focused = false;
                    }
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
                        let min_cols = if mobile_canvas_only { 16 } else { 30 };
                        let cols =
                            ((viewport.width() / char_width).floor() as u16).clamp(min_cols, 300);
                        let visible_rows =
                            ((viewport.height() / row_height).floor() as u16).clamp(8, 120);
                        let hide_tui_prompt = !mobile_canvas_only
                            && !composer_state.collapsed
                            && term.scrollback_offset() == 0;
                        let extra_rows = if hide_tui_prompt {
                            composer_state.hidden_tui_rows.min(8)
                        } else {
                            0
                        };
                        let _ = term.resize(cols, visible_rows.saturating_add(extra_rows));
                        let cursor = term.cursor_position();
                        let pty_cols = term.cols();
                        let pty_rows = term.rows() as usize;

                        let hidden_range = if hide_tui_prompt {
                            let all_lines: Vec<String> = (0..pty_rows)
                                .map(|r| term.row_text(r as u16))
                                .collect();
                            if let Some(range) = detect_tui_prompt_box(&all_lines) {
                                composer_state.hidden_tui_rows =
                                    range.len().min(8) as u16;
                                Some(range)
                            } else {
                                if all_lines.iter().any(|l| !l.trim().is_empty()) {
                                    composer_state.hidden_tui_rows = 0;
                                }
                                None
                            }
                        } else {
                            None
                        };

                        let visible_pty_rows: Vec<usize> = if let Some(ref range) = hidden_range {
                            (0..pty_rows)
                                .filter(|r| !range.contains(r))
                                .take(visible_rows as usize)
                                .collect()
                        } else {
                            (0..pty_rows.min(visible_rows as usize)).collect()
                        };

                        let total_rows = visible_pty_rows.len().max(1);
                        let (grid_rect, _) = ui.allocate_exact_size(
                            vec2(viewport.width(), total_rows as f32 * row_height),
                            Sense::hover(),
                        );
                        let origin = grid_rect.min;
                        grid_origin = origin;
                        let painter = ui.painter().clone();

                        let mobile_touch_id =
                            ui.scope_id().with(("terminal-mobile-touch", session_salt));
                        let mut mobile_touch = ui
                            .ctx()
                            .data(|d| d.get_temp::<MobileTouchState>(mobile_touch_id))
                            .unwrap_or_default();
                        let mobile_select_mode =
                            mobile_canvas_only && is_mobile_select_mode();

                        // Reserve bottom-right corner only when a temporary floating pill is shown
                        // (`复制`/`完成` during active text selection, or `↓ 到底` when scrolled up).
                        let mobile_pill_rect = if mobile_canvas_only
                            && (mobile_select_mode || term.scrollback_offset() > 0)
                        {
                            let pill_w = if mobile_select_mode { 114.0 } else { 88.0 };
                            egui::Rect::from_min_max(
                                egui::pos2(area_rect.max.x - pill_w - 6.0, area_rect.max.y - 36.0),
                                area_rect.max,
                            )
                        } else {
                            egui::Rect::NOTHING
                        };

                        // Update text selection / mobile touch scrolling from pointer gestures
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

                            let in_canvas = |p: egui::Pos2| {
                                area_rect.contains(p) && !mobile_pill_rect.contains(p)
                            };

                            if response.triple_clicked() {
                                if let Some(pos) = interact_pos.filter(|p| in_canvas(*p)) {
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
                                if let Some(pos) = interact_pos.filter(|p| in_canvas(*p)) {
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
                            } else if mobile_canvas_only && !mobile_select_mode {
                                // Mobile default: 1-finger vertical drag smoothly scrolls the
                                // terminal (both scrollback history and mouse-tracked TUI apps).
                                if primary_pressed {
                                    if let Some(pos) = interact_pos.filter(|p| in_canvas(*p)) {
                                        mobile_touch.scroll_last_y = Some(pos.y);
                                        mobile_touch.scroll_accum_y = 0.0;
                                        mobile_touch.scroll_dragged = false;
                                    } else {
                                        mobile_touch.scroll_last_y = None;
                                    }
                                } else if primary_down {
                                    if let (Some(last_y), Some(pos)) =
                                        (mobile_touch.scroll_last_y, interact_pos)
                                    {
                                        let dy = pos.y - last_y;
                                        mobile_touch.scroll_last_y = Some(pos.y);
                                        if dy.abs() > 0.5 {
                                            mobile_touch.scroll_accum_y += dy;
                                        }
                                        let step = (row_height * 0.85).max(10.0);
                                        if mobile_touch.scroll_accum_y.abs() >= step {
                                            mobile_touch.scroll_dragged = true;
                                            suppress_tui_mouse = true;
                                            let lines =
                                                (mobile_touch.scroll_accum_y / step).trunc()
                                                    as isize;
                                            mobile_touch.scroll_accum_y -= lines as f32 * step;
                                            let (mode, encoding) = term.mouse_protocol();
                                            if mode != vt100::MouseProtocolMode::None {
                                                let wheel_btn = if lines > 0 { 64u8 } else { 65u8 };
                                                let col = (((pos.x - origin.x) / char_width)
                                                    .floor()
                                                    as i32
                                                    + 1)
                                                .clamp(1, i32::from(pty_cols.max(1)))
                                                    as u16;
                                                let row = (((pos.y - origin.y) / row_height)
                                                    .floor()
                                                    as i32
                                                    + 1)
                                                .clamp(1, total_rows as i32)
                                                    as u16;
                                                for _ in 0..lines.unsigned_abs().min(12) {
                                                    if let Some(bytes) =
                                                        terminal::encode_mouse_event(
                                                            mode, encoding, wheel_btn, col, row,
                                                            true,
                                                        )
                                                    {
                                                        let _ = term.send(&bytes);
                                                    }
                                                }
                                            } else {
                                                term.scroll_lines(lines);
                                            }
                                        }
                                    }
                                } else if primary_released {
                                    if mobile_touch.scroll_dragged {
                                        suppress_tui_mouse = true;
                                    } else {
                                        selection = None;
                                    }
                                    mobile_touch.scroll_last_y = None;
                                    mobile_touch.scroll_accum_y = 0.0;
                                    mobile_touch.scroll_dragged = false;
                                }
                            } else if primary_pressed {
                                if let Some(pos) = interact_pos.filter(|p| in_canvas(*p)) {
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

                        ui.ctx()
                            .data_mut(|d| d.insert_temp(mobile_touch_id, mobile_touch));

                        // Paint each visible PTY row on the exact fixed character cell grid
                        // so wide CJK glyphs, bold runs, and right-edge TUI scrollbars stay aligned.
                        for (visual_row, &pty_row) in visible_pty_rows.iter().enumerate() {
                            paint_terminal_row(
                                ui,
                                term,
                                pty_row as u16,
                                visual_row as u16,
                                pty_cols,
                                origin,
                                char_width,
                                row_height,
                                &font,
                            );
                        }

                        // Paint terminal search match highlights when ⌘F is open
                        if search_state.open && !search_state.query.trim().is_empty() {
                            let matches = term.search_visible_matches(&search_state.query);
                            if !matches.is_empty() && search_state.current_idx >= matches.len() {
                                search_state.current_idx = 0;
                            }
                            for (idx, &(row, c0, c1)) in matches.iter().enumerate() {
                                let x0 = origin.x + f32::from(c0) * char_width;
                                let x1 = origin.x + f32::from(c1) * char_width;
                                let y0 = origin.y + f32::from(row) * row_height;
                                let rect = egui::Rect::from_min_max(
                                    egui::pos2(x0, y0),
                                    egui::pos2(x1.max(x0 + char_width), y0 + row_height),
                                );
                                let fill = if idx == search_state.current_idx {
                                    theme::orange().gamma_multiply(0.55)
                                } else {
                                    theme::orange().gamma_multiply(0.24)
                                };
                                painter.rect_filled(rect, 2.0, fill);
                                if idx == search_state.current_idx {
                                    painter.rect_stroke(
                                        rect,
                                        2.0,
                                        Stroke::new(1.0, theme::orange()),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                            }
                        }

                        // ⌘+Hover / ⌘+Click URL and local file-path detection
                        if !modal_open {
                            let (cmd_down, hover_pos, primary_clicked) = ui.ctx().input(|i| {
                                (
                                    i.modifiers.command,
                                    i.pointer.hover_pos(),
                                    i.pointer.primary_clicked(),
                                )
                            });
                            if cmd_down
                                && let Some(pos) = hover_pos.filter(|p| area_rect.contains(*p))
                            {
                                let (row, col) = pos_to_cell_0based(
                                    origin,
                                    pos,
                                    char_width,
                                    row_height,
                                    pty_cols,
                                    total_rows as u16,
                                );
                                let row_str = term.row_text(row);
                                if let Some(link) = detect_link_at_col(&row_str, col, project_dir) {
                                    let (start_col, end_col) = link.col_range();
                                    let x0 = origin.x + f32::from(start_col) * char_width;
                                    let x1 = origin.x + f32::from(end_col) * char_width;
                                    let ul_y = origin.y + f32::from(row + 1) * row_height - 1.5;
                                    painter.hline(
                                        x0..=x1,
                                        ul_y,
                                        Stroke::new(1.5, theme::accent()),
                                    );
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    if primary_clicked {
                                        suppress_tui_mouse = true;
                                        selection = None;
                                        drag_state = None;
                                        match link {
                                            TerminalLink::Url { url, .. } => {
                                                open_url_in_browser(&url);
                                            }
                                            TerminalLink::File { path, line, .. } => {
                                                action = Some(TerminalAction::OpenFileAt {
                                                    path,
                                                    line,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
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

                        if let Some((row, col)) = cursor
                            && let Some(visual_row) = visible_pty_rows
                                .iter()
                                .position(|&pty_row| pty_row == row as usize)
                        {
                            let cx = origin.x + f32::from(col) * char_width;
                            let cy = origin.y + visual_row as f32 * row_height;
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

                // Floating ⌘F terminal search bar (top-right inside terminal canvas)
                if search_state.open && !modal_open {
                    let bar_w = 340.0f32.min(area_rect.width() - 16.0);
                    let bar_h = 34.0;
                    let bar_rect = egui::Rect::from_min_size(
                        egui::pos2(area_rect.max.x - bar_w - 8.0, area_rect.min.y + 6.0),
                        vec2(bar_w, bar_h),
                    );
                    let mut close_search = false;
                    let mut go_prev = false;
                    let mut go_next = false;

                    egui::Area::new(ui.scope_id().with(("terminal-search-bar", session_salt)))
                        .fixed_pos(bar_rect.min)
                        .order(egui::Order::Foreground)
                        .show(ui.ctx(), |ui| {
                            Frame::new()
                                .fill(theme::bg_elevated())
                                .stroke(Stroke::new(1.0, theme::border_strong()))
                                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let input_resp = ui.add(
                                            egui::TextEdit::singleline(&mut search_state.query)
                                                .hint_text("终端搜索...")
                                                .desired_width(160.0),
                                        );
                                        if search_state.focus_requested {
                                            input_resp.request_focus();
                                            search_state.focus_requested = false;
                                        }
                                        if input_resp.changed() {
                                            search_state.current_idx = 0;
                                        }

                                        let matches =
                                            term.search_visible_matches(&search_state.query);
                                        let count_text = if search_state.query.trim().is_empty() {
                                            String::new()
                                        } else if matches.is_empty() {
                                            "0/0".to_string()
                                        } else {
                                            format!(
                                                "{}/{}",
                                                search_state.current_idx.min(matches.len() - 1) + 1,
                                                matches.len()
                                            )
                                        };
                                        if !count_text.is_empty() {
                                            ui.label(
                                                RichText::new(count_text)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(theme::text_muted()),
                                            );
                                        }

                                        if ui
                                            .small_button("↑")
                                            .on_hover_text("上一处 (Shift+Enter)")
                                            .clicked()
                                        {
                                            go_prev = true;
                                        }
                                        if ui
                                            .small_button("↓")
                                            .on_hover_text("下一处 (Enter)")
                                            .clicked()
                                        {
                                            go_next = true;
                                        }
                                        if ui
                                            .small_button("×")
                                            .on_hover_text("关闭 (Esc)")
                                            .clicked()
                                        {
                                            close_search = true;
                                        }

                                        if input_resp.has_focus() {
                                            ui.ctx().input(|i| {
                                                if i.key_pressed(egui::Key::Escape) {
                                                    close_search = true;
                                                } else if i.key_pressed(egui::Key::Enter) {
                                                    if i.modifiers.shift {
                                                        go_prev = true;
                                                    } else {
                                                        go_next = true;
                                                    }
                                                }
                                            });
                                        }
                                    });
                                });
                        });

                    if go_prev || go_next {
                        let matches = term.search_visible_matches(&search_state.query);
                        if go_prev {
                            if !matches.is_empty() && search_state.current_idx > 0 {
                                search_state.current_idx -= 1;
                            } else if term.scroll_to_next_match(&search_state.query, true) {
                                let new_matches = term.search_visible_matches(&search_state.query);
                                search_state.current_idx = new_matches.len().saturating_sub(1);
                            } else if !matches.is_empty() {
                                search_state.current_idx = matches.len() - 1;
                            }
                        } else if go_next {
                            if !matches.is_empty() && search_state.current_idx + 1 < matches.len() {
                                search_state.current_idx += 1;
                            } else if term.scroll_to_next_match(&search_state.query, false)
                                || !matches.is_empty()
                            {
                                search_state.current_idx = 0;
                            }
                        }
                    }

                    if close_search {
                        search_state.open = false;
                        *terminal_focused = true;
                        ui.memory_mut(|m| m.request_focus(canvas_id));
                    }
                    suppress_tui_mouse = true;
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(search_id, search_state));

                // Floating bottom-right controls:
                // - Mobile mode: terminal card stays clean by default; only show `复制`/`完成`
                //   while text-selection mode is active, or `↓ 到底` when viewing scrollback.
                // - Desktop mode: `↓ 回到底部` pill when viewing scrollback history.
                let sb_offset = term.scrollback_offset();
                if mobile_canvas_only && !modal_open {
                    let mobile_select_mode = is_mobile_select_mode();
                    if mobile_select_mode {
                        let bar_w = if selection.is_some() { 108.0 } else { 56.0 };
                        let pill_pos =
                            egui::pos2(area_rect.max.x - bar_w - 4.0, area_rect.max.y - 32.0);
                        egui::Area::new(ui.scope_id().with(("terminal-mobile-pill", session_salt)))
                            .fixed_pos(pill_pos)
                            .order(egui::Order::Foreground)
                            .show(ui.ctx(), |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if selection.is_some()
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("复制")
                                                        .size(11.5)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(Color32::from_rgb(0, 122, 255))
                                                .corner_radius(CornerRadius::same(12))
                                                .min_size(vec2(48.0, 26.0)),
                                            )
                                            .clicked()
                                    {
                                        auto_copy_selection = true;
                                        suppress_tui_mouse = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("完成")
                                                    .size(11.5)
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(Color32::from_rgba_unmultiplied(58, 58, 62, 235))
                                            .corner_radius(CornerRadius::same(12))
                                            .min_size(vec2(52.0, 26.0)),
                                        )
                                        .clicked()
                                    {
                                        set_mobile_select_mode(false);
                                        selection = None;
                                        drag_state = None;
                                        suppress_tui_mouse = true;
                                    }
                                });
                            });
                    } else if sb_offset > 0 {
                        let pill_pos = egui::pos2(area_rect.max.x - 86.0, area_rect.max.y - 32.0);
                        egui::Area::new(ui.scope_id().with(("terminal-mobile-pill", session_salt)))
                            .fixed_pos(pill_pos)
                            .order(egui::Order::Foreground)
                            .show(ui.ctx(), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("↓ 到底 +{sb_offset}"))
                                                .size(11.0)
                                                .color(Color32::WHITE),
                                        )
                                        .fill(Color32::from_rgb(0, 122, 255))
                                        .corner_radius(CornerRadius::same(12))
                                        .min_size(vec2(78.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    term.reset_scrollback();
                                    suppress_tui_mouse = true;
                                }
                            });
                    }
                } else if sb_offset > 0 && !modal_open {
                    let pill_pos = egui::pos2(area_rect.max.x - 156.0, area_rect.max.y - 36.0);
                    egui::Area::new(ui.scope_id().with(("terminal-scroll-bottom", session_salt)))
                        .fixed_pos(pill_pos)
                        .order(egui::Order::Foreground)
                        .show(ui.ctx(), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("↓ 回到底部 (+{sb_offset})"))
                                            .size(11.5)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::accent())
                                    .corner_radius(CornerRadius::same(14)),
                                )
                                .clicked()
                            {
                                term.reset_scrollback();
                                suppress_tui_mouse = true;
                            }
                        });
                }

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

                // Right-click pastes clipboard text into terminal or screenshot image into composer preview
                if !modal_open && response.secondary_clicked() {
                    suppress_tui_mouse = true;
                    if let Some(img_path) = paste_clipboard_into_terminal(term, &mut selection) {
                        composer_state.add_path(ui.ctx(), img_path, true);
                        *terminal_focused = false;
                    } else {
                        *terminal_focused = true;
                        ui.memory_mut(|m| m.request_focus(canvas_id));
                    }
                }

                // Drag-and-drop files onto terminal adds thumbnails/chips into the composer preview strip
                if !modal_open {
                    let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
                    if !dropped_files.is_empty() {
                        for f in dropped_files {
                            composer_state.add_path(ui.ctx(), f.path().to_path_buf(), false);
                        }
                        *terminal_focused = false;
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
                            "松开鼠标以加入底部输入栏预览".to_string(),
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

        // Bottom Doubao-style multimodal composer (desktop mode only; Mobile UI renders its own pop-up input sheet)
        if !mobile_canvas_only {
            ui.painter().hline(
                ui.available_rect_before_wrap().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, theme::border()),
            );
            let composer_out = composer::render_composer(
                ui,
                &mut composer_state,
                session_salt,
                composer_input_id,
                modal_open,
                format_terminal_file_path,
                read_system_clipboard_text,
                save_system_clipboard_image_to_temp_png,
            );
            if composer_out.has_focus {
                *terminal_focused = false;
            }
            if let Some(payload) = composer_out.submit_payload
                && let Some(term) = session.terminal.as_mut()
            {
                term.reset_scrollback();
                let _ = term.send_paste(&payload);
                let _ = term.send(b"\r");
            }
        }
    });

    ui.ctx()
        .data_mut(|d| d.insert_temp(composer_id, composer_state));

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
    let (events, hover_pos) = ctx.input(|input| (input.events.clone(), input.pointer.hover_pos()));

    if mode == vt100::MouseProtocolMode::None {
        // Normal shell mode: mouse wheel scrolls terminal scrollback history
        for event in events {
            if let egui::Event::MouseWheel { delta, .. } = event
                && hover_pos.is_some_and(|p| area_rect.contains(p))
            {
                let lines = (delta.y / 12.0).round() as isize;
                if lines != 0 {
                    term.scroll_lines(lines);
                } else if delta.y > 0.0 {
                    term.scroll_lines(1);
                } else if delta.y < 0.0 {
                    term.scroll_lines(-1);
                }
            }
        }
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
) -> Option<PathBuf> {
    let events = ctx.input(|input| input.events.clone());
    let mut ime_handled_in_frame = false;
    let mut paste_handled_in_frame = false;
    let mut paste_image_handled = false;
    let mut pasted_image: Option<PathBuf> = None;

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
            egui::Event::PasteImage(image) => {
                paste_handled_in_frame = true;
                paste_image_handled = true;
                match composer::save_egui_image_to_temp_png(&image) {
                    Ok(path) => pasted_image = Some(path),
                    Err(error) => eprintln!("{error}"),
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
                        if let Some(img) = paste_clipboard_into_terminal(term, selection) {
                            pasted_image = Some(img);
                        }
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
    if pasted_image.is_some() || paste_image_handled {
        composer::consume_paste_events(ctx);
    }
    pasted_image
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

/// Pastes clipboard text directly into the terminal, or returns `Some(path)` when a clipboard
/// screenshot image was captured so the caller can preview it in the Doubao-style composer.
fn paste_clipboard_into_terminal(
    term: &mut terminal::TerminalSession,
    selection: &mut Option<TerminalSelection>,
) -> Option<PathBuf> {
    if let Some(image_path) = save_system_clipboard_image_to_temp_png() {
        return Some(image_path);
    }
    if let Some(text) = read_system_clipboard_text().filter(|t| !t.is_empty()) {
        if let Some(sel) = selection.take()
            && let Some(bytes) = term.selection_delete_bytes(sel.anchor, sel.head)
        {
            let _ = term.send(&bytes);
        }
        let _ = term.send_paste(&text);
        return None;
    }
    None
}

pub(crate) fn format_terminal_file_path(path: &std::path::Path) -> String {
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

#[cfg(test)]
fn format_dropped_file_paths(paths: &[std::path::PathBuf]) -> String {
    paths
        .iter()
        .map(|p| format_terminal_file_path(p))
        .collect::<Vec<_>>()
        .join(" ")
}

fn save_system_clipboard_image_to_temp_png() -> Option<std::path::PathBuf> {
    let out_path = composer::next_clipboard_image_temp_path();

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

pub fn detect_link_at_col(line: &str, col: u16, project_dir: &Path) -> Option<TerminalLink> {
    // Map each character to its terminal column span (accounting for wide CJK chars)
    let mut char_cols: Vec<(usize, u16, u16, char)> = Vec::new();
    let mut cur_col = 0u16;
    for (byte_idx, ch) in line.char_indices() {
        let w = if ch.is_ascii() { 1u16 } else { 2u16 };
        char_cols.push((byte_idx, cur_col, cur_col.saturating_add(w), ch));
        cur_col = cur_col.saturating_add(w);
    }
    let idx = char_cols
        .iter()
        .position(|&(_, c0, c1, _)| col >= c0 && col < c1)?;
    if char_cols[idx].3.is_whitespace() {
        return None;
    }

    let is_token_delim = |ch: char| -> bool {
        ch.is_whitespace()
            || matches!(
                ch,
                '"' | '\'' | '`' | '<' | '>' | '[' | ']' | '(' | ')' | '{' | '}' | ',' | ';'
            )
    };

    let mut start = idx;
    while start > 0 && !is_token_delim(char_cols[start - 1].3) {
        start -= 1;
    }
    let mut end = idx;
    while end + 1 < char_cols.len() && !is_token_delim(char_cols[end + 1].3) {
        end += 1;
    }

    // Trim trailing sentence punctuation
    while end > start && matches!(char_cols[end].3, '.' | ':' | '!' | '?') {
        end -= 1;
    }

    let start_byte = char_cols[start].0;
    let end_byte = char_cols[end].0 + char_cols[end].3.len_utf8();
    let token = &line[start_byte..end_byte];
    let start_col = char_cols[start].1;
    let end_col = char_cols[end].2;

    if token.starts_with("https://") || token.starts_with("http://") {
        return Some(TerminalLink::Url {
            url: token.to_string(),
            start_col,
            end_col,
        });
    }

    // Try local file path (supporting path:line and path:line:col)
    let (raw_path, line_num) = split_path_and_line(token);
    if raw_path.is_empty() {
        return None;
    }
    let candidate = if Path::new(raw_path).is_absolute() {
        PathBuf::from(raw_path)
    } else {
        project_dir.join(raw_path.trim_start_matches("./"))
    };
    if candidate.is_file() {
        return Some(TerminalLink::File {
            path: candidate,
            line: line_num,
            start_col,
            end_col,
        });
    }
    None
}

fn split_path_and_line(token: &str) -> (&str, Option<usize>) {
    let mut parts = token.rsplitn(3, ':');
    let last = parts.next().unwrap_or("");
    let mid = parts.next();
    let rest = parts.next();
    if let (Some(mid_s), Some(rest_s)) = (mid, rest)
        && let (Ok(_col), Ok(line)) = (last.parse::<usize>(), mid_s.parse::<usize>())
    {
        return (rest_s, Some(line));
    }
    if mid.is_some()
        && let Ok(line) = last.parse::<usize>()
    {
        let prefix = &token[..token.len() - last.len() - 1];
        if !prefix.is_empty() {
            return (prefix, Some(line));
        }
    }
    (token, None)
}

fn is_horizontal_rule_line(line: &str) -> bool {
    let trimmed = line.trim();
    let total = trimmed.chars().count();
    if total < 8 {
        return false;
    }
    let box_bar_chars = trimmed
        .chars()
        .filter(|&c| matches!(c, '─' | '━' | '═'))
        .count();
    if box_bar_chars >= 12 {
        return true;
    }
    let rule_chars = trimmed
        .chars()
        .filter(|&c| {
            matches!(
                c,
                '─' | '━' | '═' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘' | '├' | '┤'
                    | '┬' | '┴' | '┼' | '-' | '_' | ' '
            )
        })
        .count();
    rule_chars * 4 >= total * 3
}

fn is_copilot_footer_line(line: &str) -> bool {
    line.contains("/ commands")
        || line.contains("open sidebar")
        || line.contains("shift+tab")
        || (line.contains('·') && line.contains("%)"))
}

fn is_copilot_header_line(line: &str) -> bool {
    line.contains("Session:")
        || line.contains("Run on:")
        || line.contains("ctrl+e")
        || line.contains("change environment")
        || line.contains("[⎇")
}

fn is_left_bar_prompt_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    matches!(
        trimmed.chars().next(),
        Some('┃' | '│' | '▎' | '▏' | '▌' | '▍' | '❯' | '›')
    )
}

fn is_numbered_choice_menu(lines: &[String]) -> bool {
    let mut has_one = false;
    let mut has_two = false;
    for line in lines {
        let inner = line
            .trim()
            .trim_start_matches(['│', '┃', '▎', '▏', '▌', '▍', '❯', '›', ' ']);
        if inner.starts_with("1.") || inner.starts_with("1)") {
            has_one = true;
        }
        if inner.starts_with("2.") || inner.starts_with("2)") {
            has_two = true;
        }
    }
    has_one || has_two
}

/// Detects Copilot CLI / TUI's bottom prompt input box row range (`start..end`)
/// so ONLY the duplicate input box is hidden when the native Doubao-style composer is expanded,
/// while keeping the repo header row above it AND the status/model/context footer row below it visible.
/// Supports both classic bordered (`──── / ❯ / ────`) and modern shaded-bar (`┃`) layouts,
/// ignores trailing blank rows during resize, and never hides plain shell prompts or numbered menus.
fn detect_tui_prompt_box(lines: &[String]) -> Option<std::ops::Range<usize>> {
    let last_non_empty = lines.iter().rposition(|l| !l.trim().is_empty())?;
    if last_non_empty < 2 {
        return None;
    }

    // Pattern 1: Classic horizontal-rule bordered prompt box (`────` / `❯` / `────`)
    // Returns `top..bottom + 1` so the status/model footer below `bottom` remains visible.
    let mut bottom_rule = None;
    for idx in (last_non_empty.saturating_sub(4)..=last_non_empty).rev() {
        if is_horizontal_rule_line(&lines[idx]) {
            bottom_rule = Some(idx);
            break;
        }
    }
    if let Some(bottom) = bottom_rule
        && bottom >= 2
    {
        let search_from = bottom.saturating_sub(8);
        let mut top_rule = None;
        for idx in (search_from..bottom - 1).rev() {
            if is_horizontal_rule_line(&lines[idx]) {
                top_rule = Some(idx);
                break;
            }
        }
        if let Some(top) = top_rule {
            let interior = &lines[top + 1..bottom];
            if !is_numbered_choice_menu(interior) {
                let has_prompt = interior.iter().any(|line| {
                    let inner = line
                        .trim()
                        .trim_start_matches(['│', '┃', '▎', '▏', ' '])
                        .trim_end_matches(['│', '┃', ' ']);
                    inner.starts_with('❯') || inner.starts_with('›')
                });
                if has_prompt {
                    return Some(top..bottom + 1);
                }
            }
        }
    }

    // Pattern 2: Modern Copilot CLI shaded left-bar input box (`┃` / `▎` / `│` between
    // the repo/environment header line and the bottom Copilot status footer line).
    // Returns `box_start..footer_idx` so the status/model/Working footer row stays visible!
    let footer_idx = (last_non_empty.saturating_sub(2)..=last_non_empty)
        .rev()
        .find(|&idx| is_copilot_footer_line(&lines[idx]))?;
    if footer_idx < 1 {
        return None;
    }

    // Prefer anchoring right below the Copilot repo/environment header row
    let header_search_from = footer_idx.saturating_sub(9);
    if let Some(header_idx) = (header_search_from..footer_idx)
        .rev()
        .find(|&idx| is_copilot_header_line(&lines[idx]))
    {
        let box_start = header_idx + 1;
        if box_start < footer_idx {
            let interior = &lines[box_start..footer_idx];
            if !is_numbered_choice_menu(interior)
                && interior
                    .iter()
                    .any(|l| is_left_bar_prompt_line(l) || l.trim().is_empty())
            {
                return Some(box_start..footer_idx);
            }
        }
    }

    // Fallback without header row: contiguous left-bar prompt rows directly above footer
    let mut box_start = footer_idx;
    let min_start = footer_idx.saturating_sub(8);
    while box_start > min_start && is_left_bar_prompt_line(&lines[box_start - 1]) {
        box_start -= 1;
    }
    if box_start < footer_idx && !is_numbered_choice_menu(&lines[box_start..footer_idx]) {
        return Some(box_start..footer_idx);
    }

    None
}

fn open_url_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_urls_and_local_file_paths_in_terminal_lines() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let url_line = "Visit https://github.com/example/app?q=1. for details";
        let link = detect_link_at_col(url_line, 12, dir).expect("should detect URL");
        assert_eq!(
            link,
            TerminalLink::Url {
                url: "https://github.com/example/app?q=1".to_string(),
                start_col: 6,
                end_col: 40,
            }
        );

        let file_line = "error at src/main.rs:42:5 in build";
        let file_link = detect_link_at_col(file_line, 14, dir).expect("should detect local file");
        match file_link {
            TerminalLink::File { path, line, .. } => {
                assert!(path.ends_with("src/main.rs"));
                assert_eq!(line, Some(42));
            }
            other => panic!("expected File link, got {other:?}"),
        }
    }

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

    #[test]
    fn detects_copilot_tui_prompt_box_without_hiding_shell_or_menus() {
        let copilot_tail: Vec<String> = [
            "Assistant response line 1",
            " ~/AIProjects/wave-native [⎇ main*%]   Run on: This computer",
            "────────────────────────────────────────",
            "❯",
            "────────────────────────────────────────",
            " ← open sidebar · Interactive · Manual Approval   GPT-6 Luna · Medium · (0%)",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(detect_tui_prompt_box(&copilot_tail), Some(2..5));

        // Immediately after expanding PTY rows by hidden_tui_rows, vt100 appends blank rows
        // before Copilot CLI handles SIGWINCH; detection must remain stable (no oscillation).
        let mut post_resize = copilot_tail.clone();
        post_resize.extend(std::iter::repeat_n(String::new(), 4));
        assert_eq!(detect_tui_prompt_box(&post_resize), Some(2..5));

        let labeled_rule: Vec<String> = [
            "Assistant output",
            "─── Plan Mode ──────────────────────────────",
            "❯ ",
            "────────────────────────────────────────────",
            " shift+tab switch mode",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(detect_tui_prompt_box(&labeled_rule), Some(1..4));

        // Modern Copilot CLI shaded left-bar input box (hides ONLY the ┃ box, keeping status/model footer)
        let shaded_bar: Vec<String> = [
            " ! Failed to load 1 skill. Run /skills for more details.",
            " ~/projects/demo-app [⎇ feature/ui-dev%]   Run on: This computer ctrl+e change environment · YOLO",
            "┃ ",
            " Autopilot · Allow All · ◉ Working · 1.6 KiB ctrl+c interrupt   Gemini 4 Neon · Medium · (58%)",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(detect_tui_prompt_box(&shaded_bar), Some(2..3));

        // Current Copilot CLI displays a Session row above the shaded input box.
        let session_header_shaded_box: Vec<String> = [
            " ~/AIProjects/rustyfiles",
            " Session: 1.13 AIC used · YOLO",
            "┃ ",
            " Autopilot · Allow All · ◉ Working   GPT-6 Luna · Medium · (21%)",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(
            detect_tui_prompt_box(&session_header_shaded_box),
            Some(2..3)
        );

        // Shaded bar without header row still hides only the left-bar prompt row
        let shaded_bar_no_header: Vec<String> = [
            "Assistant response",
            "▎ hello",
            " ← open sidebar · Interactive · / commands   GPT-6 Luna · Medium · (10%)",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(detect_tui_prompt_box(&shaded_bar_no_header), Some(1..2));

        let menu_tail: Vec<String> = [
            "────────────────────────────────────────",
            "❯ 1. Allow once",
            "  2. Allow always",
            "────────────────────────────────────────",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(detect_tui_prompt_box(&menu_tail), None);

        let shell_tail: Vec<String> = [
            "total 16",
            "user@MacBook demo-app % ",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(detect_tui_prompt_box(&shell_tail), None);
    }

    #[test]
    fn mobile_mode_uses_compact_row_height_while_desktop_is_unchanged() {
        let raw = 16.0;
        let font_size = 11.0;
        let desktop_h = compute_terminal_row_height(raw, font_size, false);
        let mobile_h = compute_terminal_row_height(raw, font_size, true);
        assert!((desktop_h - 16.0).abs() < 0.01);
        assert!(mobile_h < desktop_h, "mobile row height should be tighter than desktop");
        assert!(
            mobile_h >= font_size * MOBILE_MIN_LINE_HEIGHT_RATIO - 0.01,
            "mobile row height should keep a legible floor above font size"
        );
        // Tiny font size still respects minimum 10px floor
        assert!((compute_terminal_row_height(10.5, 8.0, true) - 10.0).abs() < 0.01);
    }
}


