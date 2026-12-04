#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, Context, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

// PRD Apple-style dark theme design tokens
pub const BG_APP: Color32 = Color32::from_rgb(20, 21, 24); // #141518
pub const BG_CANVAS: Color32 = BG_APP;
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(27, 28, 32); // #1b1c20
pub const BG_SURFACE: Color32 = BG_SIDEBAR;
pub const BG_SIDEBAR_HOVER: Color32 = Color32::from_rgb(36, 38, 43); // #24262b
pub const BG_HOVER: Color32 = BG_SIDEBAR_HOVER;
pub const BG_ELEVATED: Color32 = Color32::from_rgb(34, 36, 42);
pub const BG_SIDEBAR_ACTIVE: Color32 = Color32::from_rgb(43, 95, 176); // #2b5fb0
pub const BG_TERMINAL: Color32 = Color32::from_rgb(12, 13, 15); // #0c0d0f
pub const BG_CODE_BLOCK: Color32 = Color32::from_rgb(10, 11, 13); // #0a0b0d
pub const BG_INSET: Color32 = Color32::from_rgb(32, 34, 39); // #202227
pub const BG_MODAL: Color32 = Color32::from_rgb(34, 35, 40); // #222328

pub const BORDER: Color32 = Color32::from_rgba_premultiplied(24, 24, 24, 24);
pub const BORDER_STRONG: Color32 = Color32::from_rgba_premultiplied(44, 44, 44, 44);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(232, 234, 237); // #e8eaed
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(154, 160, 168); // #9aa0a8
pub const TEXT_MUTED: Color32 = Color32::from_rgb(107, 112, 120); // #6b7078

pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246); // #3b82f6
pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(43, 95, 176); // #2b5fb0
pub const ACCENT_BG: Color32 = Color32::from_rgb(31, 56, 98);
pub const ACCENT_BORDER: Color32 = Color32::from_rgb(58, 108, 192);

pub const GREEN: Color32 = Color32::from_rgb(34, 197, 94); // #22c55e
pub const GREEN_BG: Color32 = Color32::from_rgb(20, 52, 34);
pub const GREEN_RAIL: Color32 = Color32::from_rgb(24, 72, 42);

pub const ORANGE: Color32 = Color32::from_rgb(245, 158, 11); // #f59e0b
pub const ORANGE_BG: Color32 = Color32::from_rgb(56, 38, 16);

pub const PURPLE: Color32 = Color32::from_rgb(192, 132, 252); // #c084fc
pub const PURPLE_BORDER: Color32 = Color32::from_rgb(108, 76, 146);

pub const RED: Color32 = Color32::from_rgb(239, 68, 68); // #ef4444
pub const RED_BG: Color32 = Color32::from_rgb(58, 24, 26);
pub const BLUE: Color32 = Color32::from_rgb(125, 211, 252); // #7dd3fc
pub const BLUE_BG: Color32 = Color32::from_rgb(24, 44, 72);

pub const TRAFFIC_RED: Color32 = Color32::from_rgb(255, 95, 87);
pub const TRAFFIC_YELLOW: Color32 = Color32::from_rgb(254, 188, 46);
pub const TRAFFIC_GREEN: Color32 = Color32::from_rgb(40, 200, 64);

pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 14;
pub const RADIUS_XL: u8 = 16;

pub const APP_PADDING: f32 = 12.0;
pub const OUTER_PADDING: f32 = APP_PADDING;
pub const PANEL_GAP: f32 = 12.0;
pub const SPLITTER_WIDTH: f32 = 6.0;
pub const SIDEBAR_WIDTH: f32 = 312.0;
pub const SIDEBAR_MIN_WIDTH: f32 = 270.0;

pub fn apply_theme(context: &Context) {
    context.set_theme(egui::Theme::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_APP;
    visuals.window_fill = BG_MODAL;
    visuals.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.extreme_bg_color = BG_TERMINAL;
    visuals.faint_bg_color = BG_INSET;
    visuals.code_bg_color = BG_CODE_BLOCK;
    visuals.selection.bg_fill = ACCENT_ACTIVE;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_fill = BG_INSET;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke.color = TEXT_SECONDARY;
    visuals.widgets.inactive.bg_fill = BG_INSET;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.inactive.fg_stroke.color = TEXT_PRIMARY;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.hovered.bg_fill = BG_SIDEBAR_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke.color = TEXT_PRIMARY;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke.color = Color32::WHITE;
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_SM);
    context.set_visuals(visuals);

    let mut style = (*context.style_of(egui::Theme::Dark)).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.scroll.bar_width = 6.0;
    context.set_style_of(egui::Theme::Dark, style);
}

pub fn install_system_cjk_font(context: &Context) -> Result<(), String> {
    let mut definitions = egui::FontDefinitions::default();

    let cjk_candidates = [
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
    ];
    let mut loaded_cjk = false;
    for path_str in cjk_candidates {
        let path = Path::new(path_str);
        if let Ok(font) = std::fs::read(path) {
            let name = "system-cjk".to_string();
            definitions
                .font_data
                .insert(name.clone(), Arc::new(egui::FontData::from_owned(font)));
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(list) = definitions.families.get_mut(&family) {
                    list.push(name.clone());
                }
            }
            loaded_cjk = true;
            break;
        }
    }

    let mono_path = Path::new("/System/Library/Fonts/SFNSMono.ttf");
    if let Ok(mono_font) = std::fs::read(mono_path) {
        let mono_name = "system-sf-mono".to_string();
        definitions.font_data.insert(
            mono_name.clone(),
            Arc::new(egui::FontData::from_owned(mono_font)),
        );
        if let Some(list) = definitions.families.get_mut(&egui::FontFamily::Monospace) {
            list.insert(0, mono_name);
        }
    }

    context.set_fonts(definitions);
    if !loaded_cjk {
        return Err("未能加载系统中文字体，中文可能显示异常".to_string());
    }
    Ok(())
}

pub fn truncate_text_to_width(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    max_width: f32,
) -> String {
    let single_line = text.replace(['\r', '\n'], " ");
    if max_width <= 8.0 {
        return "…".to_string();
    }
    if painter
        .layout_no_wrap(single_line.clone(), font.clone(), TEXT_PRIMARY)
        .size()
        .x
        <= max_width
    {
        return single_line;
    }
    let mut truncated = String::new();
    for ch in single_line.chars() {
        let candidate = format!("{truncated}{ch}…");
        if painter
            .layout_no_wrap(candidate, font.clone(), TEXT_PRIMARY)
            .size()
            .x
            > max_width
        {
            break;
        }
        truncated.push(ch);
    }
    format!("{truncated}…")
}

/// Draggable vertical splitter between two adjacent columns.
/// Returns `true` when the width changed.
pub fn vertical_splitter(
    ui: &mut Ui,
    id_salt: &str,
    width: &mut f32,
    min_width: f32,
    max_width: f32,
) -> bool {
    let height = ui.available_height().max(1.0);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(SPLITTER_WIDTH, height),
        Sense::click_and_drag(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let _ = id_salt;

    let active = response.dragged();
    let hovered = response.hovered();

    // Draw subtle 1px border line at center, highlight with accent on hover/drag
    let center_x = rect.center().x;
    if active || hovered {
        let highlight = Color32::from_rgba_unmultiplied(
            ACCENT.r(),
            ACCENT.g(),
            ACCENT.b(),
            if active { 140 } else { 90 },
        );
        ui.painter().rect_filled(rect, 0, highlight);
    } else {
        ui.painter().vline(
            center_x,
            rect.y_range(),
            Stroke::new(1.0, BORDER),
        );
    }

    if active {
        let delta = response.drag_delta().x;
        let next = (*width + delta).clamp(min_width, max_width);
        if (next - *width).abs() > f32::EPSILON {
            *width = next;
            return true;
        }
    }
    false
}

pub fn choose_folder(title: &str, initial_directory: Option<&Path>) -> Option<PathBuf> {
    let dialog = rfd::FileDialog::new().set_title(title);
    let dialog = if let Some(directory) = initial_directory.filter(|path| path.is_dir()) {
        dialog.set_directory(directory)
    } else {
        dialog
    };
    dialog.pick_folder()
}

pub fn abbreviate_home(path: &Path) -> String {
    let display = path.display().to_string();
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rest) = display.strip_prefix(&home)
    {
        if rest.is_empty() {
            return "~".to_string();
        }
        return format!("~{rest}");
    }
    display
}

pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    if trimmed == "~"
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home);
    }
    PathBuf::from(trimmed)
}

#[derive(Clone, Copy)]
pub enum Icon {
    FolderPlus,
    MessagePlus,
    Search,
    Folder,
    File,
    Terminal,
    GitBranch,
    Tag,
    Head,
    Refresh,
    CollapseAll,
    Plus,
    Close,
    Save,
    Send,
    Eye,
    Edit,
    Play,
    Stop,
    Clear,
    SidebarToggle,
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str, size: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let bg = if response.hovered() {
        BG_SIDEBAR_HOVER
    } else {
        BG_INSET
    };
    let fg = if response.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(RADIUS_SM),
        Stroke::new(1.0, BORDER_STRONG),
        StrokeKind::Inside,
    );
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), egui::vec2(14.0, 14.0)),
        icon,
        fg,
    );
    response.on_hover_text(tooltip).clicked()
}

pub fn toolbar_icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> bool {
    toolbar_icon_button_accent(ui, icon, tooltip, false)
}

pub fn toolbar_icon_button_accent(ui: &mut Ui, icon: Icon, tooltip: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), Sense::click());
    let bg = if active {
        ACCENT_BG
    } else if response.hovered() {
        BG_SIDEBAR_HOVER
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(RADIUS_SM), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(RADIUS_SM),
            Stroke::new(1.0, ACCENT_BORDER),
            StrokeKind::Inside,
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), egui::vec2(13.0, 13.0)),
        icon,
        if active {
            BLUE
        } else if response.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        },
    );
    response.on_hover_text(tooltip).clicked()
}

pub fn paint_chevron(painter: &egui::Painter, center: Pos2, expanded: bool, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    if expanded {
        painter.line_segment(
            [center + egui::vec2(-3.5, -1.5), center + egui::vec2(0.0, 2.0)],
            stroke,
        );
        painter.line_segment(
            [center + egui::vec2(0.0, 2.0), center + egui::vec2(3.5, -1.5)],
            stroke,
        );
    } else {
        painter.line_segment(
            [center + egui::vec2(-1.5, -3.5), center + egui::vec2(2.0, 0.0)],
            stroke,
        );
        painter.line_segment(
            [center + egui::vec2(2.0, 0.0), center + egui::vec2(-1.5, 3.5)],
            stroke,
        );
    }
}

pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.3, color);
    let c = rect.center();
    match icon {
        Icon::Folder | Icon::FolderPlus => {
            let box_rect = Rect::from_min_size(rect.min + egui::vec2(0.5, 2.5), egui::vec2(13.0, 9.5));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [box_rect.min + egui::vec2(1.0, 2.5), box_rect.min + egui::vec2(5.5, 2.5)],
                stroke,
            );
            if matches!(icon, Icon::FolderPlus) {
                let pc = box_rect.center() + egui::vec2(0.0, 0.5);
                painter.line_segment([pc + egui::vec2(-2.5, 0.0), pc + egui::vec2(2.5, 0.0)], stroke);
                painter.line_segment([pc + egui::vec2(0.0, -2.5), pc + egui::vec2(0.0, 2.5)], stroke);
            }
        }
        Icon::MessagePlus => {
            painter.circle_stroke(c, 5.5, stroke);
            painter.line_segment([c + egui::vec2(-2.5, 0.0), c + egui::vec2(2.5, 0.0)], stroke);
            painter.line_segment([c + egui::vec2(0.0, -2.5), c + egui::vec2(0.0, 2.5)], stroke);
        }
        Icon::Search => {
            let sc = c + egui::vec2(-1.0, -1.0);
            painter.circle_stroke(sc, 4.2, stroke);
            painter.line_segment([sc + egui::vec2(3.0, 3.0), sc + egui::vec2(6.0, 6.0)], stroke);
        }
        Icon::File => {
            let doc = Rect::from_min_size(rect.min + egui::vec2(2.0, 1.0), egui::vec2(10.0, 12.0));
            painter.rect_stroke(doc, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.line_segment(
                [doc.min + egui::vec2(2.5, 4.0), doc.min + egui::vec2(7.5, 4.0)],
                stroke,
            );
            painter.line_segment(
                [doc.min + egui::vec2(2.5, 7.0), doc.min + egui::vec2(7.5, 7.0)],
                stroke,
            );
            painter.line_segment(
                [doc.min + egui::vec2(2.5, 9.5), doc.min + egui::vec2(6.0, 9.5)],
                stroke,
            );
        }
        Icon::Terminal => {
            painter.line_segment([c + egui::vec2(-5.0, -3.5), c + egui::vec2(-1.5, 0.0)], stroke);
            painter.line_segment([c + egui::vec2(-1.5, 0.0), c + egui::vec2(-5.0, 3.5)], stroke);
            painter.line_segment([c + egui::vec2(0.0, 3.5), c + egui::vec2(5.5, 3.5)], stroke);
        }
        Icon::GitBranch => {
            let top = c + egui::vec2(-3.5, -4.0);
            let bot = c + egui::vec2(-3.5, 4.0);
            let right = c + egui::vec2(3.5, -2.0);
            painter.line_segment([top, bot], stroke);
            painter.line_segment([right, bot], stroke);
            for pt in [top, bot, right] {
                painter.circle_filled(pt, 1.8, color);
            }
        }
        Icon::Tag => {
            let pts = vec![
                c + egui::vec2(-4.5, -4.5),
                c + egui::vec2(0.5, -4.5),
                c + egui::vec2(5.0, 0.0),
                c + egui::vec2(0.0, 5.0),
                c + egui::vec2(-4.5, 0.5),
                c + egui::vec2(-4.5, -4.5),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            painter.circle_filled(c + egui::vec2(-2.0, -2.0), 1.0, color);
        }
        Icon::Head => {
            painter.circle_stroke(c, 4.5, stroke);
            painter.circle_filled(c, 1.5, color);
        }
        Icon::Refresh => {
            painter.circle_stroke(c, 4.8, stroke);
            painter.line_segment([c + egui::vec2(2.0, -4.5), c + egui::vec2(5.0, -4.5)], stroke);
            painter.line_segment([c + egui::vec2(5.0, -4.5), c + egui::vec2(5.0, -1.5)], stroke);
        }
        Icon::CollapseAll => {
            painter.line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(0.0, -1.0)], stroke);
            painter.line_segment([c + egui::vec2(0.0, -1.0), c + egui::vec2(3.5, -3.5)], stroke);
            painter.line_segment([c + egui::vec2(-3.5, 3.5), c + egui::vec2(0.0, 1.0)], stroke);
            painter.line_segment([c + egui::vec2(0.0, 1.0), c + egui::vec2(3.5, 3.5)], stroke);
        }
        Icon::Plus => {
            painter.line_segment([c + egui::vec2(-4.5, 0.0), c + egui::vec2(4.5, 0.0)], stroke);
            painter.line_segment([c + egui::vec2(0.0, -4.5), c + egui::vec2(0.0, 4.5)], stroke);
        }
        Icon::Close => {
            painter.line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], stroke);
            painter.line_segment([c + egui::vec2(3.5, -3.5), c + egui::vec2(-3.5, 3.5)], stroke);
        }
        Icon::Save => {
            let box_rect = Rect::from_center_size(c, egui::vec2(10.5, 10.5));
            painter.rect_stroke(box_rect, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.line_segment(
                [box_rect.min + egui::vec2(2.5, 3.0), box_rect.min + egui::vec2(8.0, 3.0)],
                stroke,
            );
            painter.line_segment(
                [box_rect.min + egui::vec2(2.5, 7.5), box_rect.min + egui::vec2(8.0, 7.5)],
                stroke,
            );
        }
        Icon::Send => {
            painter.line_segment([c + egui::vec2(-5.0, 0.0), c + egui::vec2(5.0, -5.0)], stroke);
            painter.line_segment([c + egui::vec2(5.0, -5.0), c + egui::vec2(1.5, 5.0)], stroke);
            painter.line_segment([c + egui::vec2(1.5, 5.0), c + egui::vec2(-0.5, 0.5)], stroke);
            painter.line_segment([c + egui::vec2(-0.5, 0.5), c + egui::vec2(5.0, -5.0)], stroke);
        }
        Icon::Eye => {
            painter.circle_stroke(c, 2.2, stroke);
            painter.line_segment([c + egui::vec2(-5.5, 0.0), c + egui::vec2(0.0, -3.5)], stroke);
            painter.line_segment([c + egui::vec2(0.0, -3.5), c + egui::vec2(5.5, 0.0)], stroke);
            painter.line_segment([c + egui::vec2(-5.5, 0.0), c + egui::vec2(0.0, 3.5)], stroke);
            painter.line_segment([c + egui::vec2(0.0, 3.5), c + egui::vec2(5.5, 0.0)], stroke);
        }
        Icon::Edit => {
            painter.line_segment([c + egui::vec2(-4.5, 4.5), c + egui::vec2(3.5, -3.5)], stroke);
            painter.line_segment([c + egui::vec2(-4.5, 4.5), c + egui::vec2(-2.0, 4.5)], stroke);
        }
        Icon::Play => {
            let p1 = c + egui::vec2(-3.5, -4.5);
            let p2 = c + egui::vec2(4.5, 0.0);
            let p3 = c + egui::vec2(-3.5, 4.5);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.line_segment([p3, p1], stroke);
        }
        Icon::Stop => {
            let sq = Rect::from_center_size(c, egui::vec2(8.0, 8.0));
            painter.rect_stroke(sq, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        Icon::Clear => {
            painter.line_segment([c + egui::vec2(-5.0, -3.5), c + egui::vec2(5.0, -3.5)], stroke);
            painter.line_segment([c + egui::vec2(-5.0, 0.0), c + egui::vec2(2.0, 0.0)], stroke);
            painter.line_segment([c + egui::vec2(-5.0, 3.5), c + egui::vec2(0.5, 3.5)], stroke);
            painter.line_segment([c + egui::vec2(2.0, 1.5), c + egui::vec2(5.5, 5.0)], stroke);
            painter.line_segment([c + egui::vec2(5.5, 1.5), c + egui::vec2(2.0, 5.0)], stroke);
        }
        Icon::SidebarToggle => {
            let box_rect = Rect::from_center_size(c, egui::vec2(11.5, 9.5));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let div_x = box_rect.min.x + 3.8;
            painter.line_segment(
                [egui::pos2(div_x, box_rect.min.y + 0.5), egui::pos2(div_x, box_rect.max.y - 0.5)],
                stroke,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{abbreviate_home, install_system_cjk_font, truncate_text_to_width};
    use std::path::Path;

    #[test]
    fn truncates_long_text_to_single_line() {
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let text = truncate_text_to_width(
                ui.painter(),
                "This is a very long session title\nwith newline",
                egui::FontId::proportional(13.0),
                80.0,
            );
            assert!(text.ends_with('…'));
            assert!(!text.contains('\n'));
        });
        output.textures_delta.clear();
    }

    #[test]
    fn abbreviates_home_directory() {
        if let Ok(home) = std::env::var("HOME") {
            let sub = Path::new(&home).join("workspace/fun-copilot-cli");
            assert_eq!(abbreviate_home(&sub), "~/workspace/fun-copilot-cli");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn system_font_fallback_contains_chinese_glyphs() {
        let context = egui::Context::default();
        install_system_cjk_font(&context).expect("system CJK font should be available");
        let mut output = context.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let has_glyphs = context.fonts_mut(|fonts| {
            fonts.has_glyphs(&egui::FontId::proportional(14.0), "中文终端")
                && fonts.has_glyphs(&egui::FontId::monospace(14.0), "中文终端")
        });
        assert!(has_glyphs);
    }
}
