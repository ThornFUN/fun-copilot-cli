use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{
    ColorImage, CornerRadius, Frame, Margin, RichText, Stroke, TextureHandle, TextureOptions, Ui,
};

use crate::model::ThemeMode;
use crate::theme;

use super::{OpenDocument, hash_str};

fn first_mermaid_directive_line(code: &str) -> Option<&str> {
    let mut lines = code.lines().map(str::trim).peekable();
    // Skip leading blank lines and YAML frontmatter (--- ... ---)
    while let Some(&line) = lines.peek() {
        if line.is_empty() {
            lines.next();
            continue;
        }
        if line == "---" {
            lines.next();
            for inner in lines.by_ref() {
                if inner == "---" {
                    break;
                }
            }
            continue;
        }
        if line.starts_with("%%") {
            lines.next();
            continue;
        }
        break;
    }
    lines.find(|line| !line.is_empty() && !line.starts_with("%%"))
}

pub fn mermaid_diagram_label(code: &str) -> &'static str {
    let Some(first) = first_mermaid_directive_line(code) else {
        return "Mermaid 图表";
    };
    let lower = first.to_ascii_lowercase();
    if lower.starts_with("sequencediagram") || lower.starts_with("zenuml") {
        "时序图"
    } else if lower.starts_with("classdiagram") {
        "类图"
    } else if lower.starts_with("flowchart") || lower.starts_with("graph") {
        "流程图"
    } else if lower.starts_with("mindmap") {
        "思维导图"
    } else if lower.starts_with("statediagram") {
        "状态图"
    } else if lower.starts_with("erdiagram") {
        "ER 图"
    } else if lower.starts_with("gantt") {
        "甘特图"
    } else if lower.starts_with("pie") {
        "饼图"
    } else if lower.starts_with("timeline") {
        "时间线"
    } else if lower.starts_with("gitgraph") {
        "Git 分支图"
    } else if lower.starts_with("journey") {
        "用户旅程图"
    } else if lower.starts_with("quadrantchart") {
        "四象限图"
    } else if lower.starts_with("requirementdiagram") {
        "需求图"
    } else if lower.starts_with("c4") {
        "C4 架构图"
    } else if lower.starts_with("architecture") {
        "架构图"
    } else if lower.starts_with("kanban") {
        "看板"
    } else if lower.starts_with("sankey") {
        "桑基图"
    } else if lower.starts_with("xychart") {
        "XY 图表"
    } else if lower.starts_with("radar") {
        "雷达图"
    } else if lower.starts_with("treemap") {
        "树图"
    } else if lower.starts_with("block") || lower.starts_with("packet") {
        "结构图"
    } else {
        "Mermaid 图表"
    }
}

pub fn is_mermaid_block(lang: &str, code: &str) -> bool {
    let lang_token = lang
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        lang_token.as_str(),
        "mermaid"
            | "mmd"
            | "sequence"
            | "sequencediagram"
            | "flowchart"
            | "classdiagram"
            | "mindmap"
            | "statediagram"
            | "erdiagram"
            | "gantt"
            | "gitgraph"
    ) {
        return true;
    }
    if !matches!(
        lang_token.as_str(),
        "" | "text" | "txt" | "plain" | "plaintext" | "diagram" | "chart"
    ) {
        return false;
    }
    let Some(first_line) = first_mermaid_directive_line(code) else {
        return false;
    };
    let lower = first_line.to_ascii_lowercase();
    const MERMAID_HEADERS: [&str; 26] = [
        "statediagram-v2",
        "statediagram",
        "flowchart",
        "graph ",
        "graph\t",
        "sequencediagram",
        "classdiagram-v2",
        "classdiagram",
        "erdiagram",
        "gantt",
        "pie",
        "mindmap",
        "gitgraph",
        "timeline",
        "journey",
        "quadrantchart",
        "requirementdiagram",
        "c4context",
        "c4container",
        "c4component",
        "c4dynamic",
        "c4deployment",
        "architecture-beta",
        "kanban",
        "sankey-beta",
        "xychart-beta",
    ];
    lower == "graph"
        || MERMAID_HEADERS
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

fn system_svg_fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTDB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTDB
        .get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

fn mermaid_theme_for_mode(mode: ThemeMode) -> mermaid_rs_renderer::Theme {
    let mut t = mermaid_rs_renderer::Theme::modern();
    t.font_family = "PingFang SC, Inter, Helvetica Neue, Arial, sans-serif".to_string();
    t.font_size = 13.5;
    match mode {
        ThemeMode::Light => {
            t.background = "#f7f7fa".to_string();
            t.primary_color = "#e5eefc".to_string();
            t.primary_border_color = "#6ea3e3".to_string();
            t.primary_text_color = "#18191c".to_string();
            t.text_color = "#18191c".to_string();
            t.line_color = "#5c606b".to_string();
            t.secondary_color = "#efeff3".to_string();
            t.tertiary_color = "#f6f6f8".to_string();
            t.edge_label_background = "#f7f7fa".to_string();
            t.cluster_background = "#efeff3".to_string();
            t.cluster_border = "#c5c5cf".to_string();
            t.sequence_actor_fill = "#e5eefc".to_string();
            t.sequence_actor_border = "#6ea3e3".to_string();
            t.sequence_actor_line = "#8e929e".to_string();
            t.sequence_note_fill = "#fdf3dc".to_string();
            t.sequence_note_border = "#d9b468".to_string();
        }
        ThemeMode::Dark => {
            t.background = "#16181d".to_string();
            t.primary_color = "#1f2b42".to_string();
            t.primary_border_color = "#4b7fd1".to_string();
            t.primary_text_color = "#e8eaed".to_string();
            t.text_color = "#e8eaed".to_string();
            t.line_color = "#9aa0a8".to_string();
            t.secondary_color = "#1e2028".to_string();
            t.tertiary_color = "#181a20".to_string();
            t.edge_label_background = "#1b1d24".to_string();
            t.cluster_background = "#1b1d24".to_string();
            t.cluster_border = "#3c4150".to_string();
            t.sequence_actor_fill = "#1f2b42".to_string();
            t.sequence_actor_border = "#4b7fd1".to_string();
            t.sequence_actor_line = "#6b7078".to_string();
            t.sequence_note_fill = "#332a18".to_string();
            t.sequence_note_border = "#9c7b38".to_string();
        }
    }
    t
}

pub(super) fn rasterize_svg_str(
    svg: &str,
    bg_color: Option<resvg::tiny_skia::Color>,
) -> Result<(ColorImage, [f32; 2]), String> {
    let opt = resvg::usvg::Options {
        font_family: "PingFang SC".to_string(),
        fontdb: system_svg_fontdb(),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &opt)
        .map_err(|err| format!("SVG 解析失败：{err}"))?;

    let logical_size = tree.size();
    let logical_w = logical_size.width().max(1.0);
    let logical_h = logical_size.height().max(1.0);
    let max_edge = 4096.0_f32;
    let scale = (2.0_f32)
        .min(max_edge / logical_w)
        .min(max_edge / logical_h)
        .max(0.5);

    let px_w = (logical_w * scale).ceil().max(1.0) as u32;
    let px_h = (logical_h * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px_w, px_h)
        .ok_or_else(|| "无法分配 SVG 渲染画布".to_string())?;

    if let Some(bg) = bg_color {
        pixmap.fill(bg);
    }

    let mut pixmap_mut = pixmap.as_mut();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap_mut,
    );

    let image = ColorImage::from_rgba_premultiplied(
        [px_w as usize, px_h as usize],
        pixmap.data(),
    );
    Ok((image, [logical_w, logical_h]))
}

pub(super) fn rasterize_mermaid_diagram(
    source: &str,
    mode: ThemeMode,
) -> Result<(ColorImage, [f32; 2]), String> {
    let parsed = mermaid_rs_renderer::parse_mermaid(source)
        .map_err(|err| format!("Mermaid 语法解析失败：{err}"))?;
    let m_theme = mermaid_theme_for_mode(mode);
    let layout_cfg = mermaid_rs_renderer::LayoutConfig::default();
    let layout = mermaid_rs_renderer::compute_layout(&parsed.graph, &m_theme, &layout_cfg);
    let svg = mermaid_rs_renderer::render_svg(&layout, &m_theme, &layout_cfg);

    let bg = match mode {
        ThemeMode::Light => resvg::tiny_skia::Color::from_rgba8(247, 247, 250, 255),
        ThemeMode::Dark => resvg::tiny_skia::Color::from_rgba8(22, 24, 29, 255),
    };
    rasterize_svg_str(&svg, Some(bg))
}

enum DiagramCacheEntry {
    Loading,
    ReadyImage(ColorImage, [f32; 2]),
    ReadyTexture(TextureHandle, [f32; 2]),
    Error(String),
}

type MermaidCacheMap = HashMap<(u64, ThemeMode), DiagramCacheEntry>;

fn mermaid_cache() -> &'static Mutex<MermaidCacheMap> {
    static CACHE: OnceLock<Mutex<MermaidCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn render_mermaid_block(ui: &mut Ui, source: &str) {
    let mode = theme::current_mode();
    let src_hash = hash_str(source);
    let key = (src_hash, mode);
    let diagram_label = mermaid_diagram_label(source);

    let show_source_id = ui.scope_id().with(("mermaid-src-toggle", src_hash));
    let actual_size_id = ui.scope_id().with(("mermaid-actual-size", src_hash));
    let mut show_source = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(show_source_id).unwrap_or(false));
    let mut actual_size = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(actual_size_id).unwrap_or(false));

    let mut trigger_render = false;
    let render_result = {
        let mut cache = mermaid_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get_mut(&key) {
            if matches!(entry, DiagramCacheEntry::ReadyImage(_, _))
                && let Some(DiagramCacheEntry::ReadyImage(img, logical_size)) = cache.remove(&key)
            {
                let tex = ui.ctx().load_texture(
                    format!("mermaid-{}-{mode:?}", key.0),
                    img,
                    TextureOptions::LINEAR,
                );
                cache.insert(key, DiagramCacheEntry::ReadyTexture(tex, logical_size));
            }
            match cache.get(&key) {
                Some(DiagramCacheEntry::Loading) => Ok(None),
                Some(DiagramCacheEntry::ReadyTexture(tex, logical_size)) => {
                    Ok(Some((tex.id(), *logical_size)))
                }
                Some(DiagramCacheEntry::Error(err)) => Err(err.clone()),
                _ => Ok(None),
            }
        } else {
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(key, DiagramCacheEntry::Loading);
            trigger_render = true;
            Ok(None)
        }
    };

    if trigger_render {
        let source_owned = source.to_string();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let built = rasterize_mermaid_diagram(&source_owned, mode);
            {
                let mut cache = mermaid_cache().lock().unwrap_or_else(|e| e.into_inner());
                let entry = match built {
                    Ok((img, logical_size)) => DiagramCacheEntry::ReadyImage(img, logical_size),
                    Err(err) => DiagramCacheEntry::Error(err),
                };
                cache.insert(key, entry);
            }
            ctx_clone.request_repaint();
        });
    }

    match render_result {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 4.0).max(200.0);
                    ui.horizontal(|ui| {
                        Frame::new()
                            .fill(theme::accent_bg())
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(diagram_label)
                                        .size(11.0)
                                        .color(theme::accent()),
                                );
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let toggle_label = if show_source { "查看图表" } else { "查看源码" };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(toggle_label)
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    )
                                    .fill(theme::bg_inset())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                show_source = !show_source;
                                ui.ctx().data_mut(|d| d.insert_temp(show_source_id, show_source));
                            }
                            if !show_source && logical_w > max_w {
                                ui.add_space(4.0);
                                let zoom_label = if actual_size { "适配宽度" } else { "原始比例" };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(zoom_label)
                                                .size(11.0)
                                                .color(theme::text_secondary()),
                                        )
                                        .fill(theme::bg_inset())
                                        .stroke(Stroke::new(1.0, theme::border()))
                                        .corner_radius(CornerRadius::same(4)),
                                    )
                                    .clicked()
                                {
                                    actual_size = !actual_size;
                                    ui.ctx().data_mut(|d| d.insert_temp(actual_size_id, actual_size));
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if show_source {
                        Frame::new()
                            .fill(theme::bg_code_block())
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(source.trim_end())
                                        .monospace()
                                        .size(12.0)
                                        .color(theme::text_primary()),
                                );
                            });
                    } else if actual_size && logical_w > max_w {
                        egui::ScrollArea::horizontal()
                            .id_salt(("mermaid-hscroll", src_hash))
                            .show(ui, |ui| {
                                ui.image((tex_id, egui::vec2(logical_w, logical_h)));
                            });
                    } else {
                        let display_size = if logical_w > max_w {
                            let ratio = max_w / logical_w;
                            egui::vec2(max_w, logical_h * ratio)
                        } else {
                            egui::vec2(logical_w, logical_h)
                        };
                        ui.centered_and_justified(|ui| {
                            ui.image((tex_id, display_size));
                        });
                    }
                });
            ui.add_space(10.0);
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("正在后台渲染 {diagram_label}…"))
                                .size(12.0)
                                .color(theme::text_secondary()),
                        );
                    });
                });
            ui.add_space(10.0);
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_code_block())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("{diagram_label} 渲染回退源码（{err}）"))
                            .size(11.5)
                            .color(theme::orange()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(source.trim_end())
                            .monospace()
                            .size(12.5)
                            .color(theme::text_primary()),
                    );
                });
            ui.add_space(10.0);
        }
    }
}

type SvgCacheMap = HashMap<(u64, ThemeMode), DiagramCacheEntry>;

fn svg_preview_cache() -> &'static Mutex<SvgCacheMap> {
    static CACHE: OnceLock<Mutex<SvgCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn render_svg_preview(ui: &mut Ui, svg_source: &str) {
    let mode = theme::current_mode();
    let key = (hash_str(svg_source), mode);

    let mut trigger_render = false;
    let render_result = {
        let mut cache = svg_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get_mut(&key) {
            if matches!(entry, DiagramCacheEntry::ReadyImage(_, _))
                && let Some(DiagramCacheEntry::ReadyImage(img, logical_size)) = cache.remove(&key)
            {
                let tex = ui.ctx().load_texture(
                    format!("svg-{}-{mode:?}", key.0),
                    img,
                    TextureOptions::LINEAR,
                );
                cache.insert(key, DiagramCacheEntry::ReadyTexture(tex, logical_size));
            }
            match cache.get(&key) {
                Some(DiagramCacheEntry::Loading) => Ok(None),
                Some(DiagramCacheEntry::ReadyTexture(tex, logical_size)) => {
                    Ok(Some((tex.id(), *logical_size)))
                }
                Some(DiagramCacheEntry::Error(err)) => Err(err.clone()),
                _ => Ok(None),
            }
        } else {
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(key, DiagramCacheEntry::Loading);
            trigger_render = true;
            Ok(None)
        }
    };

    if trigger_render {
        let svg_owned = svg_source.to_string();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let built = rasterize_svg_str(&svg_owned, None);
            {
                let mut cache = svg_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
                let entry = match built {
                    Ok((img, logical_size)) => DiagramCacheEntry::ReadyImage(img, logical_size),
                    Err(err) => DiagramCacheEntry::Error(err),
                };
                cache.insert(key, entry);
            }
            ctx_clone.request_repaint();
        });
    }

    match render_result {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 8.0).max(200.0);
                    let display_size = if logical_w > max_w {
                        let ratio = max_w / logical_w;
                        egui::vec2(max_w, logical_h * ratio)
                    } else {
                        egui::vec2(logical_w, logical_h)
                    };
                    ui.centered_and_justified(|ui| {
                        ui.image((tex_id, display_size));
                    });
                });
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("正在后台渲染 SVG 预览…")
                                .size(12.5)
                                .color(theme::text_secondary()),
                        );
                    });
                });
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.label(RichText::new(err).size(12.5).color(theme::orange()));
                });
        }
    }
}


enum HtmlPreviewEntry {
    Loading,
    ReadyImage(ColorImage, [f32; 2]),
    ReadyTexture(TextureHandle, [f32; 2]),
    Error(String),
}

fn html_preview_cache() -> &'static Mutex<HashMap<(PathBuf, u64), HtmlPreviewEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, u64), HtmlPreviewEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn find_headless_browser() -> Option<PathBuf> {
    let candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ];
    for path in candidates {
        let p = Path::new(path);
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn trim_uniform_bottom_rows(rgba: &image::RgbaImage, keep_padding: u32) -> image::RgbaImage {
    let (w, h) = rgba.dimensions();
    if w == 0 || h <= keep_padding {
        return rgba.clone();
    }
    let bg_pixel = *rgba.get_pixel(0, h - 1);
    let mut last_content_y = 0u32;
    'outer: for y in (0..h).rev() {
        for x in (0..w).step_by(4) {
            let p = rgba.get_pixel(x, y);
            let diff = p.0[0].abs_diff(bg_pixel.0[0]) as u16
                + p.0[1].abs_diff(bg_pixel.0[1]) as u16
                + p.0[2].abs_diff(bg_pixel.0[2]) as u16;
            if diff > 12 {
                last_content_y = y;
                break 'outer;
            }
        }
    }
    let cropped_h = (last_content_y + 1 + keep_padding).min(h).max(200.min(h));
    if cropped_h >= h {
        return rgba.clone();
    }
    image::imageops::crop_imm(rgba, 0, 0, w, cropped_h).to_image()
}

fn render_html_via_headless_browser(
    doc_path: &Path,
    content: &str,
    is_dirty: bool,
) -> Result<(ColorImage, [f32; 2]), String> {
    let browser = find_headless_browser()
        .ok_or_else(|| "未检测到本机 Chrome/Edge/Chromium，可点击上方按钮在系统浏览器打开".to_string())?;

    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let out_png = std::env::temp_dir().join(format!("fun-copilot-cli-html-{unique}.png"));

    let mut temp_html: Option<PathBuf> = None;
    let target_path = if is_dirty {
        let tmp = std::env::temp_dir().join(format!("fun-copilot-cli-html-{unique}.html"));
        let with_base = if let Some(parent) = doc_path.parent() {
            let base_href = format!("file://{}/", parent.display());
            if content.contains("<head>") {
                content.replacen("<head>", &format!("<head><base href=\"{base_href}\">"), 1)
            } else {
                format!("<base href=\"{base_href}\">{content}")
            }
        } else {
            content.to_string()
        };
        fs::write(&tmp, with_base).map_err(|err| format!("写入临时 HTML 失败：{err}"))?;
        temp_html = Some(tmp.clone());
        tmp
    } else {
        doc_path.to_path_buf()
    };

    let file_url = format!("file://{}", target_path.display());
    let status = Command::new(&browser)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--hide-scrollbars",
            "--force-device-scale-factor=2",
            "--window-size=1280,1800",
            "--virtual-time-budget=2500",
            &format!("--screenshot={}", out_png.display()),
            &file_url,
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|err| format!("启动无头浏览器失败：{err}"))?;

    if let Some(tmp) = temp_html {
        let _ = fs::remove_file(tmp);
    }

    if !status.success() || !out_png.exists() {
        let _ = fs::remove_file(&out_png);
        return Err("无头浏览器渲染 HTML 失败".to_string());
    }

    let bytes = fs::read(&out_png).map_err(|err| format!("读取渲染结果失败：{err}"))?;
    let _ = fs::remove_file(&out_png);

    let decoded =
        image::load_from_memory(&bytes).map_err(|err| format!("解码渲染图片失败：{err}"))?;
    let trimmed = trim_uniform_bottom_rows(&decoded.to_rgba8(), 64);
    let (px_w, px_h) = trimmed.dimensions();
    let logical = [px_w as f32 / 2.0, px_h as f32 / 2.0];
    let color_image = ColorImage::from_rgba_unmultiplied(
        [px_w as usize, px_h as usize],
        trimmed.as_raw(),
    );
    Ok((color_image, logical))
}

pub fn render_html_preview(ui: &mut Ui, doc: &OpenDocument) {
    let key = (doc.path.clone(), hash_str(&doc.content));

    // Compact action bar for HTML preview
    ui.horizontal(|ui| {
        if ui
            .button(RichText::new("在浏览器中打开").size(12.0))
            .clicked()
        {
            #[cfg(target_os = "macos")]
            let _ = Command::new("open").arg(&doc.path).spawn();
            #[cfg(target_os = "linux")]
            let _ = Command::new("xdg-open").arg(&doc.path).spawn();
        }
        if ui
            .button(RichText::new("重新渲染").size(12.0))
            .clicked()
        {
            let mut cache = html_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
            cache.remove(&key);
        }
    });
    ui.add_space(8.0);

    let mut trigger_render = false;
    let state_snapshot = {
        let mut cache = html_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get_mut(&key) {
            if let HtmlPreviewEntry::ReadyImage(img, logical) = entry {
                let tex = ui.ctx().load_texture(
                    format!("html-preview-{}-{}", doc.name, key.1),
                    img.clone(),
                    TextureOptions::LINEAR,
                );
                let size = *logical;
                *entry = HtmlPreviewEntry::ReadyTexture(tex, size);
            }
            match entry {
                HtmlPreviewEntry::Loading => Ok(None),
                HtmlPreviewEntry::ReadyTexture(tex, logical) => Ok(Some((tex.id(), *logical))),
                HtmlPreviewEntry::Error(err) => Err(err.clone()),
                HtmlPreviewEntry::ReadyImage(_, _) => unreachable!(),
            }
        } else {
            if cache.len() >= 16 {
                cache.clear();
            }
            cache.insert(key.clone(), HtmlPreviewEntry::Loading);
            trigger_render = true;
            Ok(None)
        }
    };

    if trigger_render {
        let path_clone = doc.path.clone();
        let content_clone = doc.content.clone();
        let dirty = doc.is_dirty();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let result = render_html_via_headless_browser(&path_clone, &content_clone, dirty);
            {
                let mut cache = html_preview_cache().lock().unwrap_or_else(|e| e.into_inner());
                let next = match result {
                    Ok((img, logical)) => HtmlPreviewEntry::ReadyImage(img, logical),
                    Err(err) => HtmlPreviewEntry::Error(err),
                };
                cache.insert((path_clone, hash_str(&content_clone)), next);
            }
            ctx_clone.request_repaint();
        });
    }

    match state_snapshot {
        Ok(Some((tex_id, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(theme::bg_elevated())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    let max_w = ui.available_width().max(240.0);
                    let scale = if logical_w > max_w {
                        max_w / logical_w
                    } else {
                        1.0
                    };
                    ui.image((tex_id, egui::vec2(logical_w * scale, logical_h * scale)));
                });
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(16, 14))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("正在渲染 HTML 页面预览…")
                                .size(13.0)
                                .color(theme::text_secondary()),
                        );
                    });
                });
        }
        Err(err) => {
            Frame::new()
                .fill(theme::bg_inset())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(14, 12))
                .stroke(Stroke::new(1.0, theme::border()))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(err)
                            .size(12.5)
                            .color(theme::orange()),
                    );
                });
        }
    }
}
