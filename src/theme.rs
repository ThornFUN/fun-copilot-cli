#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use egui::{Color32, Context, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

use crate::model::ThemeMode;

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub bg_app: Color32,
    pub bg_sidebar: Color32,
    pub bg_sidebar_hover: Color32,
    pub bg_elevated: Color32,
    pub bg_sidebar_active: Color32,
    pub bg_terminal: Color32,
    pub bg_code_block: Color32,
    pub bg_inset: Color32,
    pub bg_modal: Color32,
    pub modal_backdrop: Color32,

    pub border: Color32,
    pub border_strong: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    pub accent: Color32,
    pub accent_active: Color32,
    pub accent_bg: Color32,
    pub accent_border: Color32,

    pub green: Color32,
    pub green_bg: Color32,
    pub green_rail: Color32,

    pub orange: Color32,
    pub orange_bg: Color32,

    pub purple: Color32,
    pub purple_border: Color32,

    pub red: Color32,
    pub red_bg: Color32,

    pub blue: Color32,
    pub blue_bg: Color32,
}

impl ThemePalette {
    // Existing dark theme design tokens
    pub const DARK: Self = Self {
        bg_app: Color32::from_rgb(20, 21, 24),            // #141518
        bg_sidebar: Color32::from_rgb(27, 28, 32),        // #1b1c20
        bg_sidebar_hover: Color32::from_rgb(36, 38, 43),  // #24262b
        bg_elevated: Color32::from_rgb(34, 36, 42),
        bg_sidebar_active: Color32::from_rgb(43, 95, 176), // #2b5fb0
        bg_terminal: Color32::from_rgb(12, 13, 15),       // #0c0d0f
        bg_code_block: Color32::from_rgb(10, 11, 13),     // #0a0b0d
        bg_inset: Color32::from_rgb(32, 34, 39),          // #202227
        bg_modal: Color32::from_rgb(34, 35, 40),          // #222328
        modal_backdrop: Color32::from_black_alpha(150),

        border: Color32::from_rgba_premultiplied(24, 24, 24, 24),
        border_strong: Color32::from_rgba_premultiplied(44, 44, 44, 44),

        text_primary: Color32::from_rgb(232, 234, 237),   // #e8eaed
        text_secondary: Color32::from_rgb(154, 160, 168), // #9aa0a8
        text_muted: Color32::from_rgb(107, 112, 120),     // #6b7078

        accent: Color32::from_rgb(59, 130, 246),          // #3b82f6
        accent_active: Color32::from_rgb(43, 95, 176),    // #2b5fb0
        accent_bg: Color32::from_rgb(31, 56, 98),
        accent_border: Color32::from_rgb(58, 108, 192),

        green: Color32::from_rgb(34, 197, 94),            // #22c55e
        green_bg: Color32::from_rgb(20, 52, 34),
        green_rail: Color32::from_rgb(24, 72, 42),

        orange: Color32::from_rgb(245, 158, 11),          // #f59e0b
        orange_bg: Color32::from_rgb(56, 38, 16),

        purple: Color32::from_rgb(192, 132, 252),         // #c084fc
        purple_border: Color32::from_rgb(108, 76, 146),

        red: Color32::from_rgb(239, 68, 68),              // #ef4444
        red_bg: Color32::from_rgb(58, 24, 26),

        blue: Color32::from_rgb(125, 211, 252),           // #7dd3fc
        blue_bg: Color32::from_rgb(24, 44, 72),
    };

    // Apple macOS HIG soft light palette (warm-neutral tonal layers, comfortable contrast)
    pub const LIGHT: Self = Self {
        bg_app: Color32::from_rgb(232, 232, 237),            // #e8e8ed (macOS window backdrop)
        bg_sidebar: Color32::from_rgb(239, 239, 243),        // #efeff3 (frosted sidebar surface)
        bg_sidebar_hover: Color32::from_rgb(228, 228, 234),  // #e4e4ea (systemGray5 hover)
        bg_elevated: Color32::from_rgb(247, 247, 250),       // #f7f7fa (soft elevated card)
        bg_sidebar_active: Color32::from_rgb(220, 232, 248), // #dce8f8 (soft System Blue selection)
        bg_terminal: Color32::from_rgb(246, 246, 248),       // #f6f6f8 (calm off-white canvas)
        bg_code_block: Color32::from_rgb(236, 236, 241),     // #ececf1 (recessed code surface)
        bg_inset: Color32::from_rgb(229, 229, 235),          // #e5e5eb (recessed controls)
        bg_modal: Color32::from_rgb(247, 247, 250),          // #f7f7fa (sheet surface)
        modal_backdrop: Color32::from_black_alpha(64),

        border: Color32::from_rgb(216, 216, 224),            // #d8d8e0 (hairline separator)
        border_strong: Color32::from_rgb(197, 197, 207),     // #c5c5cf (subtle control outline)

        text_primary: Color32::from_rgb(24, 25, 28),         // #18191c (crisp dark ink)
        text_secondary: Color32::from_rgb(69, 71, 79),       // #45474f (clear secondary ink)
        text_muted: Color32::from_rgb(104, 107, 117),        // #686b75 (legible muted ink)

        accent: Color32::from_rgb(0, 122, 255),              // #007aff (Apple System Blue)
        accent_active: Color32::from_rgb(0, 98, 204),        // #0062cc
        accent_bg: Color32::from_rgb(225, 237, 252),         // #e1edfc
        accent_border: Color32::from_rgb(169, 204, 245),     // #a9ccf5

        green: Color32::from_rgb(36, 138, 61),               // #248a3d (accessible System Green)
        green_bg: Color32::from_rgb(228, 242, 232),          // #e4f2e8
        green_rail: Color32::from_rgb(184, 222, 195),        // #b8dec3

        orange: Color32::from_rgb(184, 98, 0),               // #b86200 (accessible System Orange)
        orange_bg: Color32::from_rgb(247, 235, 216),         // #f7ebd8

        purple: Color32::from_rgb(137, 68, 171),             // #8944ab (accessible System Purple)
        purple_border: Color32::from_rgb(210, 183, 224),     // #d2b7e0

        red: Color32::from_rgb(201, 52, 44),                 // #c9342c (muted System Red)
        red_bg: Color32::from_rgb(247, 228, 227),            // #f7e4e3

        blue: Color32::from_rgb(0, 102, 204),                // #0066cc (Apple Link Blue)
        blue_bg: Color32::from_rgb(225, 237, 252),           // #e1edfc
    };

    pub const fn for_mode(mode: ThemeMode) -> &'static Self {
        match mode {
            ThemeMode::Dark => &Self::DARK,
            ThemeMode::Light => &Self::LIGHT,
        }
    }
}

static CURRENT_THEME_MODE: AtomicU8 = AtomicU8::new(0);
static MOBILE_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn is_mobile_mode() -> bool {
    MOBILE_MODE_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_mobile_mode(enabled: bool) {
    MOBILE_MODE_ACTIVE.store(enabled, Ordering::Relaxed);
}

pub fn current_mode() -> ThemeMode {
    match CURRENT_THEME_MODE.load(Ordering::Relaxed) {
        1 => ThemeMode::Light,
        _ => ThemeMode::Dark,
    }
}

pub fn set_mode(mode: ThemeMode) {
    let encoded = match mode {
        ThemeMode::Dark => 0,
        ThemeMode::Light => 1,
    };
    CURRENT_THEME_MODE.store(encoded, Ordering::Relaxed);
}

pub fn palette() -> &'static ThemePalette {
    ThemePalette::for_mode(current_mode())
}

pub fn bg_app() -> Color32 { palette().bg_app }
pub fn bg_canvas() -> Color32 { palette().bg_app }
pub fn bg_sidebar() -> Color32 { palette().bg_sidebar }
pub fn bg_surface() -> Color32 { palette().bg_sidebar }
pub fn bg_sidebar_hover() -> Color32 { palette().bg_sidebar_hover }
pub fn bg_hover() -> Color32 { palette().bg_sidebar_hover }
pub fn bg_elevated() -> Color32 { palette().bg_elevated }
pub fn bg_sidebar_active() -> Color32 { palette().bg_sidebar_active }
pub fn bg_terminal() -> Color32 { palette().bg_terminal }
pub fn bg_code_block() -> Color32 { palette().bg_code_block }
pub fn bg_inset() -> Color32 { palette().bg_inset }
pub fn bg_modal() -> Color32 { palette().bg_modal }
pub fn modal_backdrop() -> Color32 { palette().modal_backdrop }

pub fn border() -> Color32 { palette().border }
pub fn border_strong() -> Color32 { palette().border_strong }

pub fn text_primary() -> Color32 { palette().text_primary }
pub fn text_secondary() -> Color32 { palette().text_secondary }
pub fn text_muted() -> Color32 { palette().text_muted }

pub fn accent() -> Color32 { palette().accent }
pub fn accent_active() -> Color32 { palette().accent_active }
pub fn accent_bg() -> Color32 { palette().accent_bg }
pub fn accent_border() -> Color32 { palette().accent_border }

pub fn green() -> Color32 { palette().green }
pub fn green_bg() -> Color32 { palette().green_bg }
pub fn green_rail() -> Color32 { palette().green_rail }

pub fn orange() -> Color32 { palette().orange }
pub fn orange_bg() -> Color32 { palette().orange_bg }

pub fn purple() -> Color32 { palette().purple }
pub fn purple_border() -> Color32 { palette().purple_border }

pub fn red() -> Color32 { palette().red }
pub fn red_bg() -> Color32 { palette().red_bg }

pub fn blue() -> Color32 { palette().blue }
pub fn blue_bg() -> Color32 { palette().blue_bg }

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

pub fn apply_theme(context: &Context, mode: ThemeMode) {
    set_mode(mode);
    let p = ThemePalette::for_mode(mode);
    let egui_theme = match mode {
        ThemeMode::Dark => egui::Theme::Dark,
        ThemeMode::Light => egui::Theme::Light,
    };
    context.set_theme(egui_theme);

    let mut visuals = match mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };
    visuals.panel_fill = p.bg_app;
    visuals.window_fill = p.bg_modal;
    visuals.window_stroke = Stroke::new(1.0, p.border_strong);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.extreme_bg_color = p.bg_terminal;
    visuals.faint_bg_color = p.bg_inset;
    visuals.code_bg_color = p.bg_code_block;
    visuals.selection.bg_fill = p.accent_bg;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.noninteractive.bg_fill = p.bg_inset;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke.color = p.text_secondary;
    visuals.widgets.inactive.bg_fill = p.bg_inset;
    visuals.widgets.inactive.bg_stroke = Stroke::new(
        1.0,
        match mode {
            ThemeMode::Dark => p.border_strong,
            ThemeMode::Light => p.border,
        },
    );
    visuals.widgets.inactive.fg_stroke.color = p.text_primary;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_SM);
    if mode == ThemeMode::Light {
        visuals.window_shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(26),
        };
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(20),
        };
    }
    visuals.widgets.hovered.bg_fill = p.bg_sidebar_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    visuals.widgets.hovered.fg_stroke.color = p.text_primary;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke.color = Color32::WHITE;
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_SM);
    context.set_visuals_of(egui_theme, visuals);

    let mut style = (*context.style_of(egui_theme)).clone();
    style.visuals.text_options.subpixel_binning = false;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.scroll.bar_width = 6.0;
    context.set_style_of(egui_theme, style);
}

pub fn install_system_cjk_font(context: &Context) -> Result<(), String> {
    let mut definitions = egui::FontDefinitions::default();

    // Prefer the macOS UI font used by Android Studio on this platform; use Inter elsewhere.
    let ui_font_candidates = [
        "/System/Library/Fonts/SFNS.ttf",
        "/Library/Fonts/Inter-Regular.ttf",
        "/Library/Fonts/Inter-Regular.otf",
        "/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts/Inter-Regular.otf",
    ];
    for path_str in ui_font_candidates {
        if let Ok(font) = std::fs::read(Path::new(path_str)) {
            let name = "android-studio-ui".to_string();
            definitions
                .font_data
                .insert(name.clone(), Arc::new(egui::FontData::from_owned(font)));
            if let Some(list) = definitions.families.get_mut(&egui::FontFamily::Proportional) {
                list.insert(0, name);
            }
            break;
        }
    }

    // Android Studio default editor/terminal font (JetBrains Mono), falling back to SF Mono
    let mono_font_candidates = [
        "/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts/JetBrainsMono-Regular.ttf",
        "/Library/Fonts/JetBrainsMono-Regular.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
    ];
    for path_str in mono_font_candidates {
        if let Ok(mono_font) = std::fs::read(Path::new(path_str)) {
            let mono_name = "android-studio-mono".to_string();
            definitions.font_data.insert(
                mono_name.clone(),
                Arc::new(egui::FontData::from_owned(mono_font)),
            );
            if let Some(list) = definitions.families.get_mut(&egui::FontFamily::Monospace) {
                list.insert(0, mono_name);
            }
            break;
        }
    }

    let mut cjk_candidates = Vec::new();
    let mut pingfang_assets = std::fs::read_dir(
        "/System/Library/AssetsV2/com_apple_MobileAsset_Font8",
    )
    .into_iter()
    .flatten()
    .filter_map(Result::ok)
    .map(|entry| entry.path().join("AssetData/PingFang.ttc"))
    .filter(|path| path.is_file())
    .collect::<Vec<_>>();
    pingfang_assets.sort();
    cjk_candidates.extend(pingfang_assets.into_iter().map(|path| (path, 2)));
    cjk_candidates.extend([
        (PathBuf::from("/System/Library/Fonts/PingFang.ttc"), 2),
        (PathBuf::from("/System/Library/Fonts/STHeiti Light.ttc"), 1),
        (PathBuf::from("/System/Library/Fonts/STHeiti Medium.ttc"), 1),
        (
            PathBuf::from("/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
            0,
        ),
    ]);
    let mut loaded_cjk = false;
    for (path, index) in cjk_candidates {
        if let Ok(font) = std::fs::read(path) {
            let name = "system-cjk".to_string();
            let mut font_data = egui::FontData::from_owned(font);
            font_data.index = index;
            definitions
                .font_data
                .insert(name.clone(), Arc::new(font_data));
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                if let Some(list) = definitions.families.get_mut(&family) {
                    list.push(name.clone());
                }
            }
            loaded_cjk = true;
            break;
        }
    }

    let symbol_candidates = [
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansSymbols-Regular.ttf",
    ];
    for path_str in symbol_candidates {
        if let Ok(sym_font) = std::fs::read(Path::new(path_str)) {
            let sym_name = "system-symbols".to_string();
            definitions.font_data.insert(
                sym_name.clone(),
                Arc::new(egui::FontData::from_owned(sym_font)),
            );
            for family in [egui::FontFamily::Monospace, egui::FontFamily::Proportional] {
                if let Some(list) = definitions.families.get_mut(&family) {
                    list.push(sym_name.clone());
                }
            }
            break;
        }
    }

    let strong_font_candidates = [
        "/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts/Inter-SemiBold.otf",
        "/Library/Fonts/Inter-SemiBold.otf",
        "/Library/Fonts/Inter-SemiBold.ttf",
    ];
    let mut strong_family = Vec::new();
    for path_str in strong_font_candidates {
        if let Ok(font) = std::fs::read(Path::new(path_str)) {
            let name = "markdown-strong-font".to_string();
            definitions
                .font_data
                .insert(name.clone(), Arc::new(egui::FontData::from_owned(font)));
            strong_family.push(name);
            break;
        }
    }
    if let Some(proportional) = definitions.families.get(&egui::FontFamily::Proportional) {
        strong_family.extend(proportional.iter().cloned());
    }
    definitions.families.insert(
        egui::FontFamily::Name(Arc::from("markdown-strong")),
        strong_family,
    );

    context.set_fonts(definitions);
    if !loaded_cjk {
        return Err("未能加载系统中文字体，中文可能显示异常".to_string());
    }
    Ok(())
}

pub fn markdown_strong_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(Arc::from("markdown-strong")))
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
        .layout_no_wrap(single_line.clone(), font.clone(), text_primary())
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
            .layout_no_wrap(candidate, font.clone(), text_primary())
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
        let acc = accent();
        let highlight = Color32::from_rgba_unmultiplied(
            acc.r(),
            acc.g(),
            acc.b(),
            if active { 140 } else { 90 },
        );
        ui.painter().rect_filled(rect, 0, highlight);
    } else {
        ui.painter().vline(
            center_x,
            rect.y_range(),
            Stroke::new(1.0, border()),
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
    Sun,
    Moon,
    Locate,
    Smartphone,
    Minus,
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str, size: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let bg = if response.hovered() {
        bg_sidebar_hover()
    } else {
        bg_inset()
    };
    let fg = if response.hovered() {
        text_primary()
    } else {
        text_secondary()
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(RADIUS_SM),
        Stroke::new(1.0, border_strong()),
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
    let mobile = is_mobile_mode();
    let btn_size = if mobile { 30.0 } else { 26.0 };
    let icon_size = if mobile { 14.5 } else { 13.0 };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(btn_size, btn_size), Sense::click());
    let bg = if active {
        accent_bg()
    } else if response.hovered() {
        bg_sidebar_hover()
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
            Stroke::new(1.0, accent_border()),
            StrokeKind::Inside,
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size)),
        icon,
        if active {
            blue()
        } else if response.hovered() {
            text_primary()
        } else {
            text_secondary()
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
        Icon::Sun => {
            painter.circle_stroke(c, 2.7, stroke);
            let rays = [
                (0.0_f32, -1.0_f32),
                (0.0, 1.0),
                (-1.0, 0.0),
                (1.0, 0.0),
                (-0.707, -0.707),
                (0.707, -0.707),
                (-0.707, 0.707),
                (0.707, 0.707),
            ];
            for (dx, dy) in rays {
                painter.line_segment(
                    [c + egui::vec2(dx * 4.2, dy * 4.2), c + egui::vec2(dx * 5.6, dy * 5.6)],
                    stroke,
                );
            }
        }
        Icon::Moon => {
            // Crescent moon using polyline arc
            let pts = [
                c + egui::vec2(1.0, -4.8),
                c + egui::vec2(-2.2, -3.8),
                c + egui::vec2(-4.4, -1.2),
                c + egui::vec2(-4.4, 2.0),
                c + egui::vec2(-2.0, 4.4),
                c + egui::vec2(1.4, 4.6),
                c + egui::vec2(4.2, 2.8),
                c + egui::vec2(1.4, 2.4),
                c + egui::vec2(-0.4, 0.4),
                c + egui::vec2(-0.2, -2.4),
                c + egui::vec2(1.0, -4.8),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), stroke));
        }
        Icon::Locate => {
            painter.circle_stroke(c, 5.2, stroke);
            painter.line_segment([c + egui::vec2(0.0, -5.2), c + egui::vec2(0.0, -2.0)], stroke);
            painter.line_segment([c + egui::vec2(0.0, 5.2), c + egui::vec2(0.0, 2.0)], stroke);
            painter.line_segment([c + egui::vec2(-5.2, 0.0), c + egui::vec2(-2.0, 0.0)], stroke);
            painter.line_segment([c + egui::vec2(5.2, 0.0), c + egui::vec2(2.0, 0.0)], stroke);
        }
        Icon::Smartphone => {
            let body = Rect::from_center_size(c, egui::vec2(8.0, 12.0));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [c + egui::vec2(-1.5, 3.8), c + egui::vec2(1.5, 3.8)],
                stroke,
            );
        }
        Icon::Minus => {
            painter.line_segment([c + egui::vec2(-4.5, 0.0), c + egui::vec2(4.5, 0.0)], stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{abbreviate_home, apply_theme, install_system_cjk_font, truncate_text_to_width};
    use crate::model::ThemeMode;
    use std::path::Path;

    #[test]
    fn theme_disables_subpixel_binning_for_crisper_text() {
        let context = egui::Context::default();
        apply_theme(&context, ThemeMode::Dark);
        assert!(
            !context
                .style_of(egui::Theme::Dark)
                .visuals
                .text_options
                .subpixel_binning
        );
    }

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
            fonts.has_glyphs(&egui::FontId::proportional(14.0), "中文终端⎇⠋")
                && fonts.has_glyphs(&egui::FontId::monospace(14.0), "中文终端⎇⠋❯✓⚠⌘")
        });
        assert!(has_glyphs);
    }
}
