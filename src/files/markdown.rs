use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use egui::{
    ColorImage, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Stroke, TextFormat,
    TextureHandle, TextureOptions, Ui, text::LayoutJob,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme;

use super::diagram::{is_mermaid_block, rasterize_svg_str, render_mermaid_block};
use super::highlight;
use super::{MAX_PREVIEW_BYTES, OpenDocument, hash_str};

fn md_canvas() -> egui::Color32 {
    theme::bg_elevated()
}

fn md_text() -> egui::Color32 {
    theme::text_primary()
}

fn md_muted() -> egui::Color32 {
    theme::text_secondary()
}

fn md_link() -> egui::Color32 {
    theme::blue()
}

fn md_border() -> egui::Color32 {
    theme::border()
}

fn md_border_strong() -> egui::Color32 {
    theme::border_strong()
}

fn md_code_bg() -> egui::Color32 {
    theme::bg_code_block()
}

fn md_alt_bg() -> egui::Color32 {
    theme::bg_inset()
}

fn md_orange() -> egui::Color32 {
    theme::orange()
}

fn md_green() -> egui::Color32 {
    theme::green()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MarkdownTable {
    pub(super) alignments: Vec<Alignment>,
    pub(super) headers: Vec<String>,
    pub(super) rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct MarkdownInlineStyle {
    strong: bool,
    emphasis: bool,
    code: bool,
    strikethrough: bool,
    link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct MarkdownSpan {
    text: String,
    style: MarkdownInlineStyle,
}

#[derive(Clone, Debug)]
struct MarkdownListState {
    ordered: bool,
    next_number: u64,
}

#[derive(Clone, Debug)]
struct MarkdownListItemState {
    depth: usize,
    marker: String,
}

fn append_markdown_span(
    spans: &mut Vec<MarkdownSpan>,
    text: &str,
    style: &MarkdownInlineStyle,
) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == *style
    {
        last.text.push_str(text);
    } else {
        spans.push(MarkdownSpan {
            text: text.to_string(),
            style: style.clone(),
        });
    }
}

fn markdown_spans_text(spans: &[MarkdownSpan]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

fn display_width_units(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

pub(super) fn compute_table_column_widths(table: &MarkdownTable, available_width: f32) -> Vec<f32> {
    let col_count = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);

    let mut max_units = vec![4usize; col_count];
    for (idx, cell) in table.headers.iter().enumerate() {
        max_units[idx] = max_units[idx].max(display_width_units(cell.trim()));
    }
    for row in &table.rows {
        for (idx, cell) in row.iter().enumerate() {
            if idx < col_count {
                max_units[idx] = max_units[idx].max(display_width_units(cell.trim()));
            }
        }
    }

    // Cap per-column weight so one huge description column doesn't crush short ID/date columns
    let weights: Vec<f32> = max_units
        .iter()
        .map(|&units| (units.clamp(6, 48)) as f32)
        .collect();
    let total_weight: f32 = weights.iter().sum::<f32>().max(1.0);
    let min_col_width = 84.0_f32;
    let target_width = available_width.max(min_col_width * col_count as f32);

    let mut widths: Vec<f32> = weights
        .iter()
        .map(|&w| ((w / total_weight) * target_width).max(min_col_width))
        .collect();

    // Re-normalize to fit available_width when possible
    let sum: f32 = widths.iter().sum();
    if sum > target_width && target_width > min_col_width * col_count as f32 {
        let excess = sum - target_width;
        let shrinkable: f32 = widths.iter().map(|&w| (w - min_col_width).max(0.0)).sum();
        if shrinkable > 0.0 {
            for w in &mut widths {
                let can_shrink = (*w - min_col_width).max(0.0);
                *w -= excess * (can_shrink / shrinkable);
            }
        }
    }

    widths
}

fn render_markdown_table(ui: &mut Ui, table: &MarkdownTable) {
    let col_count = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }

    let available_width = ui.available_width().max(240.0);
    let col_widths = compute_table_column_widths(table, available_width);
    let total_width: f32 = col_widths.iter().sum();
    let cell_pad_x = 12.0_f32;
    let cell_pad_y = 8.0_f32;
    let header_font = FontId::proportional(13.0);
    let body_font = FontId::proportional(13.0);

    let render_inner = |ui: &mut Ui| {
        Frame::new()
            .fill(md_canvas())
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .stroke(Stroke::new(1.0, md_border()))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                let paint_row = |ui: &mut Ui,
                                 cells: &[String],
                                 is_header: bool,
                                 row_index: usize,
                                 has_bottom_border: bool| {
                    let mut row_height = 30.0_f32;
                    let mut cell_texts: Vec<&str> = Vec::with_capacity(col_count);

                    for (col_idx, &col_w) in col_widths.iter().enumerate() {
                        let text = cells.get(col_idx).map(|s| s.trim()).unwrap_or("");
                        cell_texts.push(text);
                        let wrap_w = (col_w - cell_pad_x * 2.0).max(24.0);
                        let color = md_text();
                        let font = if is_header {
                            header_font.clone()
                        } else {
                            body_font.clone()
                        };
                        let galley = ui.painter().layout(text.to_string(), font, color, wrap_w);
                        row_height = row_height.max(galley.size().y + cell_pad_y * 2.0);
                    }

                    let (row_rect, _) = ui.allocate_exact_size(
                        egui::vec2(total_width, row_height),
                        egui::Sense::hover(),
                    );
                    let row_bg = if is_header || row_index % 2 == 1 {
                        md_alt_bg()
                    } else {
                        md_canvas()
                    };
                    ui.painter().rect_filled(row_rect, 0, row_bg);

                    let mut x = row_rect.left();
                    for (col_idx, text) in cell_texts.into_iter().enumerate() {
                        let col_w = col_widths[col_idx];
                        let alignment = table
                            .alignments
                            .get(col_idx)
                            .copied()
                            .unwrap_or(Alignment::None);
                        let egui_align = match alignment {
                            Alignment::Center => egui::Align::Center,
                            Alignment::Right => egui::Align::Max,
                            Alignment::None | Alignment::Left => egui::Align::Min,
                        };
                        let cell_clip = Rect::from_min_size(
                            Pos2::new(x, row_rect.top()),
                            egui::vec2(col_w, row_height),
                        );
                        let cell_text_rect = Rect::from_min_max(
                            Pos2::new(x + cell_pad_x, row_rect.top() + cell_pad_y),
                            Pos2::new(
                                (x + col_w - cell_pad_x).max(x + cell_pad_x + 1.0),
                                (row_rect.bottom() - cell_pad_y).max(row_rect.top() + cell_pad_y + 1.0),
                            ),
                        );
                        let color = md_text();
                        let font = if is_header {
                            header_font.clone()
                        } else {
                            body_font.clone()
                        };
                        let mut rich = RichText::new(text).font(font).color(color);
                        if is_header {
                            rich = rich.strong();
                        }

                        let mut cell_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(cell_text_rect)
                                .layout(egui::Layout::top_down(egui_align)),
                        );
                        cell_ui.set_clip_rect(cell_clip.intersect(ui.clip_rect()));
                        cell_ui.set_width(cell_text_rect.width());
                        cell_ui.add(egui::Label::new(rich).wrap().selectable(true));

                        x += col_w;
                        if col_idx + 1 < col_count {
                            ui.painter().vline(
                                x,
                                row_rect.y_range(),
                                Stroke::new(1.0, md_border()),
                            );
                        }
                    }

                    if has_bottom_border {
                        let stroke_color = if is_header {
                            md_border_strong()
                        } else {
                            md_border()
                        };
                        ui.painter().hline(
                            row_rect.x_range(),
                            row_rect.bottom(),
                            Stroke::new(1.0, stroke_color),
                        );
                    }
                };

                if !table.headers.is_empty() {
                    paint_row(ui, &table.headers, true, 0, !table.rows.is_empty());
                }
                for (row_idx, row) in table.rows.iter().enumerate() {
                    let has_bottom = row_idx + 1 < table.rows.len();
                    paint_row(ui, row, false, row_idx, has_bottom);
                }
            });
    };

    if total_width > available_width + 2.0 {
        egui::ScrollArea::horizontal()
            .id_salt(("md_table", ui.next_auto_id()))
            .show(ui, render_inner);
    } else {
        render_inner(ui);
    }
    ui.add_space(10.0);
}

fn markdown_options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}


pub(super) enum MarkdownImageEntry {
    Loading,
    ReadyImage(ColorImage, [f32; 2]),
    ReadyTexture(TextureHandle, [f32; 2]),
    Error(String),
}

#[derive(Clone)]
struct MarkdownLightboxImage {
    texture: TextureHandle,
    size: [f32; 2],
    label: String,
}

pub(super) fn markdown_image_cache() -> &'static Mutex<HashMap<String, MarkdownImageEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, MarkdownImageEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(val) = hex.and_then(|s| u8::from_str_radix(s, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut chunk = [0u8; 4];
    let mut len = 0usize;
    for b in clean {
        if b == b'=' {
            break;
        }
        let v = val(b).ok_or_else(|| "无效的 Base64 图片数据".to_string())?;
        chunk[len] = v;
        len += 1;
        if len == 4 {
            out.push((chunk[0] << 2) | (chunk[1] >> 4));
            out.push((chunk[1] << 4) | (chunk[2] >> 2));
            out.push((chunk[2] << 6) | chunk[3]);
            len = 0;
        }
    }
    if len == 2 {
        out.push((chunk[0] << 2) | (chunk[1] >> 4));
    } else if len == 3 {
        out.push((chunk[0] << 2) | (chunk[1] >> 4));
        out.push((chunk[1] << 4) | (chunk[2] >> 2));
    }
    Ok(out)
}

fn decode_image_bytes(bytes: &[u8], hint_ext: Option<&str>) -> Result<(ColorImage, [f32; 2]), String> {
    let looks_svg = hint_ext.is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        || bytes
            .iter()
            .take(512)
            .copied()
            .collect::<Vec<_>>()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"<svg"));
    if looks_svg {
        let svg_text =
            std::str::from_utf8(bytes).map_err(|_| "SVG 文件不是有效的 UTF-8 文本".to_string())?;
        return rasterize_svg_str(svg_text, None);
    }

    let img = image::load_from_memory(bytes).map_err(|err| format!("图片解码失败：{err}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let color = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
    Ok((color, [w as f32, h as f32]))
}

pub(super) fn load_markdown_image_data(
    src: &str,
    base_dir: Option<&Path>,
) -> Result<(ColorImage, [f32; 2]), String> {
    let trimmed = src.trim();
    if let Some(rest) = trimmed.strip_prefix("data:") {
        let (meta, payload) = rest
            .split_once(',')
            .ok_or_else(|| "无效的 data URI 图片".to_string())?;
        let is_svg_mime = meta.to_ascii_lowercase().contains("svg");
        let bytes = if meta.to_ascii_lowercase().contains(";base64") {
            decode_base64(payload)?
        } else {
            percent_decode_path(payload).into_bytes()
        };
        return decode_image_bytes(&bytes, if is_svg_mime { Some("svg") } else { None });
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let output = Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "10",
                "--max-filesize",
                "10485760",
                trimmed,
            ])
            .output()
            .map_err(|err| format!("网络图片下载失败：{err}"))?;
        if !output.status.success() {
            return Err(format!("无法加载远程图片：{trimmed}"));
        }
        let hint_ext = trimmed
            .split('?')
            .next()
            .and_then(|u| Path::new(u).extension())
            .and_then(|e| e.to_str());
        return decode_image_bytes(&output.stdout, hint_ext);
    }

    let clean_path = trimmed
        .strip_prefix("file://")
        .unwrap_or(trimmed)
        .split(['?', '#'])
        .next()
        .unwrap_or(trimmed);
    let decoded = percent_decode_path(clean_path);
    let raw_path = Path::new(&decoded);
    let resolved = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else if let Some(dir) = base_dir {
        dir.join(raw_path)
    } else {
        raw_path.to_path_buf()
    };

    let metadata = fs::metadata(&resolved)
        .map_err(|_| format!("找不到图片文件：{}", resolved.display()))?;
    if metadata.len() > MAX_PREVIEW_BYTES {
        return Err("图片体积超过 10 MiB 预览限制".to_string());
    }
    let bytes = fs::read(&resolved).map_err(|err| format!("读取图片失败：{err}"))?;
    let ext = resolved.extension().and_then(|e| e.to_str());
    decode_image_bytes(&bytes, ext)
}

pub(super) fn extract_html_img_tags(html: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel_idx) = lower[search_from..].find("<img") {
        let start = search_from + rel_idx;
        let Some(rel_end) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..=start + rel_end];
        search_from = start + rel_end + 1;
        if let Some(src) = extract_html_attr(tag, "src") {
            let alt = extract_html_attr(tag, "alt").unwrap_or_default();
            results.push((src, alt));
        }
    }
    results
}

fn extract_html_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let pos = lower.find(&needle)?;
    let rest = tag[pos + needle.len()..].trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next().map(str::to_string)
    } else if let Some(quoted) = rest.strip_prefix('\'') {
        quoted.split('\'').next().map(str::to_string)
    } else {
        rest.split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }
}

fn render_markdown_image(
    ui: &mut Ui,
    src: &str,
    alt: &str,
    title: &str,
    base_dir: Option<&Path>,
    lightbox_id: egui::Id,
) -> Option<egui::Rect> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return None;
    }

    let is_remote = trimmed.starts_with("http://") || trimmed.starts_with("https://");
    let cache_key = if is_remote || trimmed.starts_with("data:") {
        trimmed.to_string()
    } else {
        let base_str = base_dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("local::{base_str}::{trimmed}")
    };

    let mut trigger_async_load = false;
    let state_snapshot = {
        let mut cache = markdown_image_cache().lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 128 {
            cache.clear();
        }
        match cache.get_mut(&cache_key) {
            Some(MarkdownImageEntry::ReadyTexture(tex, size)) => {
                Ok(Some((tex.clone(), *size)))
            }
            Some(MarkdownImageEntry::ReadyImage(_, _)) => {
                if let Some(MarkdownImageEntry::ReadyImage(img, size)) = cache.remove(&cache_key) {
                    let tex = ui.ctx().load_texture(
                        format!("md-img-{}", hash_str(&cache_key)),
                        img,
                        TextureOptions::LINEAR,
                    );
                    let handle = tex.clone();
                    cache.insert(cache_key.clone(), MarkdownImageEntry::ReadyTexture(tex, size));
                    Ok(Some((handle, size)))
                } else {
                    Ok(None)
                }
            }
            Some(MarkdownImageEntry::Loading) => Ok(None),
            Some(MarkdownImageEntry::Error(err)) => Err(err.clone()),
            None => {
                cache.insert(cache_key.clone(), MarkdownImageEntry::Loading);
                trigger_async_load = true;
                Ok(None)
            }
        }
    };

    if trigger_async_load {
        let src_owned = trimmed.to_string();
        let base_dir_owned = base_dir.map(Path::to_path_buf);
        let key_owned = cache_key.clone();
        let ctx_clone = ui.ctx().clone();
        std::thread::spawn(move || {
            let res = load_markdown_image_data(&src_owned, base_dir_owned.as_deref());
            {
                let mut cache = markdown_image_cache().lock().unwrap_or_else(|e| e.into_inner());
                let entry = match res {
                    Ok((img, size)) => MarkdownImageEntry::ReadyImage(img, size),
                    Err(err) => MarkdownImageEntry::Error(err),
                };
                cache.insert(key_owned, entry);
            }
            ctx_clone.request_repaint();
        });
    }

    let mut image_rect = None;
    match state_snapshot {
        Ok(Some((texture, [logical_w, logical_h]))) => {
            Frame::new()
                .fill(md_canvas())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(10))
                .stroke(Stroke::new(1.0, md_border()))
                .show(ui, |ui| {
                    let max_w = (ui.available_width() - 4.0).max(200.0);
                    let display_size = if logical_w > max_w {
                        let ratio = max_w / logical_w;
                        egui::vec2(max_w, logical_h * ratio)
                    } else {
                        egui::vec2(logical_w, logical_h)
                    };
                    ui.vertical_centered(|ui| {
                        let response = ui.add(
                            egui::Image::new((texture.id(), display_size))
                                .sense(egui::Sense::click()),
                        );
                        image_rect = Some(response.rect);
                        let double_clicked = response.double_clicked();
                        let tooltip = if title.trim().is_empty() {
                            "双击放大查看".to_string()
                        } else {
                            format!("{} · 双击放大查看", title.trim())
                        };
                        response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(tooltip);
                        if double_clicked {
                            let label = if !title.trim().is_empty() {
                                title.trim()
                            } else if !alt.trim().is_empty() {
                                alt.trim()
                            } else {
                                "图片预览"
                            };
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    lightbox_id,
                                    Some(MarkdownLightboxImage {
                                        texture: texture.clone(),
                                        size: [logical_w, logical_h],
                                        label: label.to_string(),
                                    }),
                                );
                            });
                        }
                        if !alt.trim().is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(alt.trim())
                                    .size(11.5)
                                    .color(md_muted()),
                            );
                        }
                    });
                });
            ui.add_space(10.0);
        }
        Ok(None) => {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
            Frame::new()
                .fill(md_alt_bg())
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 8))
                .stroke(Stroke::new(1.0, md_border()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("正在加载图片：{trimmed}"))
                                .size(12.0)
                                .color(md_muted()),
                        );
                    });
                });
            ui.add_space(8.0);
        }
        Err(err) => {
            Frame::new()
                .fill(md_alt_bg())
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 8))
                .stroke(Stroke::new(1.0, md_border()))
                .show(ui, |ui| {
                    let label = if alt.trim().is_empty() {
                        format!("图片加载失败（{err}）")
                    } else {
                        format!("图片 [{}] 加载失败（{err}）", alt.trim())
                    };
                    ui.label(RichText::new(label).size(12.0).color(md_orange()));
                });
            ui.add_space(8.0);
        }
    }
    image_rect
}

fn render_markdown_lightbox(ctx: &egui::Context, lightbox_id: egui::Id) {
    let Some(image) = ctx
        .data(|data| data.get_temp::<Option<MarkdownLightboxImage>>(lightbox_id))
        .flatten()
    else {
        return;
    };

    let screen = ctx.content_rect();
    let mut close = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    egui::Area::new(lightbox_id.with("backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, theme::modal_backdrop());
            close |= response.clicked();
        });

    let texture_size = image.texture.size_vec2();
    let max_size = egui::vec2(
        (screen.width() * 0.88 - 24.0).max(1.0),
        (screen.height() * 0.82 - 48.0).max(1.0),
    );
    let scale = (max_size.x / texture_size.x.max(1.0))
        .min(max_size.y / texture_size.y.max(1.0))
        .min(2.0);
    let display_size = texture_size * scale;
    let mut close_button = false;

    egui::Area::new(lightbox_id.with("image"))
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .order(egui::Order::Tooltip)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_elevated())
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_max_width(display_size.x + 8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  ({}×{})",
                                image.label,
                                image.size[0].round() as usize,
                                image.size[1].round() as usize
                            ))
                            .size(12.5)
                            .strong()
                            .color(theme::text_primary()),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                close_button = ui.small_button("× 关闭").clicked();
                            },
                        );
                    });
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new((image.texture.id(), display_size)));
                    });
                });
        });

    if close || close_button {
        ctx.data_mut(|data| data.insert_temp(lightbox_id, None::<MarkdownLightboxImage>));
    }
}


enum MarkdownBlock {
    Heading {
        level: HeadingLevel,
        text: Vec<MarkdownSpan>,
    },
    Paragraph(Vec<MarkdownSpan>),
    BlockQuote(Vec<MarkdownSpan>),
    ListItem {
        text: Vec<MarkdownSpan>,
        depth: usize,
        marker: String,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
    Mermaid(String),
    Table(MarkdownTable),
    Image {
        url: String,
        alt: String,
        title: String,
    },
    Rule,
}

pub struct CachedMarkdown {
    hash: u64,
    blocks: Vec<MarkdownBlock>,
    last_width: f32,
    block_heights: Vec<Option<f32>>,
}

impl CachedMarkdown {
    pub fn parse(source: &str, hash: u64) -> Self {
        let blocks = parse_markdown_blocks(source);
        let block_heights = vec![None; blocks.len()];
        Self {
            hash,
            blocks,
            last_width: 0.0,
            block_heights,
        }
    }

    #[cfg(test)]
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }
}

fn parse_markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut heading_level: Option<HeadingLevel> = None;
    let mut in_code_block = false;
    let mut code_block_lang = String::new();
    let mut in_blockquote = false;
    let mut in_image = false;
    let mut image_url = String::new();
    let mut image_title = String::new();
    let mut image_alt = String::new();
    let mut current_text = Vec::new();
    let mut code_buffer = String::new();
    let mut active_table: Option<MarkdownTable> = None;
    let mut in_table_head = false;
    let mut current_row: Vec<String> = Vec::new();
    let mut in_table_cell = false;
    let mut current_cell = String::new();
    let mut inline_style = MarkdownInlineStyle::default();
    let mut inline_style_stack = Vec::new();
    let mut list_stack: Vec<MarkdownListState> = Vec::new();
    let mut list_items: Vec<MarkdownListItemState> = Vec::new();

    let flush_text = |blocks: &mut Vec<MarkdownBlock>,
                      text: &mut Vec<MarkdownSpan>,
                      heading: Option<HeadingLevel>,
                      blockquote: bool,
                      list_item: Option<&MarkdownListItemState>| {
        if markdown_spans_text(text).trim().is_empty() {
            text.clear();
            return;
        }
        let content = std::mem::take(text);
        if let Some(level) = heading {
            blocks.push(MarkdownBlock::Heading {
                level,
                text: content,
            });
        } else if blockquote {
            blocks.push(MarkdownBlock::BlockQuote(content));
        } else if let Some(item) = list_item {
            blocks.push(MarkdownBlock::ListItem {
                text: content,
                depth: item.depth,
                marker: item.marker.clone(),
            });
        } else {
            blocks.push(MarkdownBlock::Paragraph(content));
        }
    };

    for event in Parser::new_ext(source, markdown_options()) {
        match event {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                in_image = true;
                image_url = dest_url.to_string();
                image_title = title.to_string();
                image_alt.clear();
            }
            Event::End(TagEnd::Image) => {
                in_image = false;
                blocks.push(MarkdownBlock::Image {
                    url: std::mem::take(&mut image_url),
                    alt: std::mem::take(&mut image_alt),
                    title: std::mem::take(&mut image_title),
                });
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                let imgs = extract_html_img_tags(&html);
                if !imgs.is_empty() {
                    flush_text(
                        &mut blocks,
                        &mut current_text,
                        heading_level,
                        in_blockquote,
                        list_items.last(),
                    );
                    for (src, alt) in imgs {
                        blocks.push(MarkdownBlock::Image {
                            url: src,
                            alt,
                            title: String::new(),
                        });
                    }
                }
            }
            Event::Start(Tag::Table(alignments)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                active_table = Some(MarkdownTable {
                    alignments,
                    headers: Vec::new(),
                    rows: Vec::new(),
                });
            }
            Event::End(TagEnd::Table) => {
                if let Some(table) = active_table.take() {
                    blocks.push(MarkdownBlock::Table(table));
                }
                in_table_head = false;
                in_table_cell = false;
                current_row.clear();
                current_cell.clear();
            }
            Event::Start(Tag::TableHead) => {
                in_table_head = true;
                current_row.clear();
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(table) = active_table.as_mut() {
                    table.headers = std::mem::take(&mut current_row);
                }
                in_table_head = false;
            }
            Event::Start(Tag::TableRow) => {
                current_row.clear();
            }
            Event::End(TagEnd::TableRow) => {
                if let Some(table) = active_table.as_mut() {
                    let row = std::mem::take(&mut current_row);
                    if in_table_head {
                        table.headers = row;
                    } else {
                        table.rows.push(row);
                    }
                }
            }
            Event::Start(Tag::TableCell) => {
                in_table_cell = true;
                current_cell.clear();
            }
            Event::End(TagEnd::TableCell) => {
                in_table_cell = false;
                current_row.push(std::mem::take(&mut current_cell));
            }
            Event::Start(Tag::List(start)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                list_stack.push(MarkdownListState {
                    ordered: start.is_some(),
                    next_number: start.unwrap_or(1),
                });
            }
            Event::End(TagEnd::List(_)) => {
                list_stack.pop();
            }
            Event::Start(Tag::Heading { level, .. }) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                heading_level = Some(level);
            }
            Event::End(TagEnd::Heading(_)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                heading_level = None;
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                in_blockquote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                in_blockquote = false;
            }
            Event::Start(Tag::Item) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                let depth = list_items.len();
                let marker = if let Some(list) = list_stack.last_mut() {
                    if list.ordered {
                        let marker = format!("{}.", list.next_number);
                        list.next_number += 1;
                        marker
                    } else {
                        match depth % 3 {
                            0 => "•".to_string(),
                            1 => "◦".to_string(),
                            _ => "▪".to_string(),
                        }
                    }
                } else {
                    "•".to_string()
                };
                list_items.push(MarkdownListItemState { depth, marker });
            }
            Event::End(TagEnd::Item) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                list_items.pop();
            }
            Event::TaskListMarker(checked) => {
                let marker = if checked { "☑ " } else { "☐ " };
                if in_table_cell {
                    current_cell.push_str(marker);
                } else {
                    append_markdown_span(&mut current_text, marker, &inline_style);
                }
            }
            Event::Start(Tag::Strong) => {
                inline_style_stack.push(inline_style.clone());
                inline_style.strong = true;
            }
            Event::Start(Tag::Emphasis) => {
                inline_style_stack.push(inline_style.clone());
                inline_style.emphasis = true;
            }
            Event::Start(Tag::Strikethrough) => {
                inline_style_stack.push(inline_style.clone());
                inline_style.strikethrough = true;
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                inline_style_stack.push(inline_style.clone());
                inline_style.link = Some(dest_url.to_string());
            }
            Event::End(
                TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link,
            ) => {
                inline_style = inline_style_stack.pop().unwrap_or_default();
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                in_code_block = true;
                code_block_lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                code_buffer.clear();
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                let code = std::mem::take(&mut code_buffer);
                let lang = std::mem::take(&mut code_block_lang);
                if is_mermaid_block(&lang, &code) {
                    blocks.push(MarkdownBlock::Mermaid(code));
                } else {
                    blocks.push(MarkdownBlock::CodeBlock { lang, code });
                }
            }
            Event::Text(text) => {
                if in_image {
                    image_alt.push_str(&text);
                } else if in_code_block {
                    code_buffer.push_str(&text);
                } else if in_table_cell {
                    current_cell.push_str(&text);
                } else {
                    append_markdown_span(&mut current_text, &text, &inline_style);
                }
            }
            Event::Code(code) => {
                if in_image {
                    image_alt.push_str(&code);
                } else if in_code_block {
                    code_buffer.push_str(&code);
                } else if in_table_cell {
                    current_cell.push_str(&code);
                } else {
                    let mut style = inline_style.clone();
                    style.code = true;
                    append_markdown_span(&mut current_text, &code, &style);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_code_block {
                    code_buffer.push('\n');
                } else if in_table_cell {
                    current_cell.push('\n');
                } else {
                    append_markdown_span(&mut current_text, "\n", &inline_style);
                }
            }
            Event::Rule => {
                flush_text(
                    &mut blocks,
                    &mut current_text,
                    heading_level,
                    in_blockquote,
                    list_items.last(),
                );
                blocks.push(MarkdownBlock::Rule);
            }
            _ => {}
        }
    }
    flush_text(
        &mut blocks,
        &mut current_text,
        heading_level,
        in_blockquote,
        list_items.last(),
    );
    blocks
}

fn markdown_layout_job(
    spans: &[MarkdownSpan],
    font_size: f32,
    color: egui::Color32,
    force_strong: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    for span in spans {
        let is_code = span.style.code;
        let is_strong = force_strong || span.style.strong;
        let mut format = TextFormat::simple(
            if is_code {
                FontId::monospace((font_size - 1.0).max(10.0))
            } else if is_strong {
                theme::markdown_strong_font(font_size)
            } else {
                FontId::proportional(font_size)
            },
            if is_strong {
                md_text()
            } else if span.style.link.is_some() {
                md_link()
            } else {
                color
            },
        );
        format.background = if is_code {
            md_code_bg()
        } else {
            egui::Color32::TRANSPARENT
        };
        format.expand_bg = if is_code { 1.5 } else { 0.0 };
        format.italics = span.style.emphasis;
        format.underline = if span.style.link.is_some() {
            Stroke::new(1.0, md_link())
        } else {
            Stroke::NONE
        };
        format.strikethrough = if span.style.strikethrough {
            Stroke::new(1.0, color)
        } else {
            Stroke::NONE
        };
        job.append(&span.text, 0.0, format);
    }
    job
}

fn render_markdown_text(ui: &mut Ui, spans: &[MarkdownSpan], font_size: f32, color: egui::Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in spans {
            let is_strong = span.style.strong;
            let text_color = if is_strong {
                md_text()
            } else if span.style.link.is_some() {
                md_link()
            } else {
                color
            };
            let mut text = RichText::new(&span.text)
                .size(if span.style.code {
                    (font_size - 1.0).max(10.0)
                } else {
                    font_size
                })
                .color(text_color);
            if span.style.code {
                text = text.monospace().background_color(md_code_bg());
            } else if is_strong {
                text = text.font(theme::markdown_strong_font(font_size));
            }
            if span.style.emphasis {
                text = text.italics();
            }
            if span.style.strikethrough {
                text = text.strikethrough();
            }

            if let Some(target) = span.style.link.as_deref().filter(|target| {
                target.starts_with("https://")
                    || target.starts_with("http://")
                    || target.starts_with("mailto:")
            }) {
                if ui.link(text).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(target));
                }
            } else {
                ui.add(egui::Label::new(text).selectable(true));
            }
        }
    });
}

fn render_single_markdown_block(
    ui: &mut Ui,
    block: &MarkdownBlock,
    block_idx: usize,
    base_dir: Option<&Path>,
    lightbox_id: egui::Id,
) {
    match block {
        MarkdownBlock::Heading { level, text } => {
            let (size, top_space) = match level {
                HeadingLevel::H1 => (24.0, 4.0),
                HeadingLevel::H2 => (20.0, 16.0),
                HeadingLevel::H3 => (17.0, 12.0),
                _ => (15.0, 8.0),
            };
            ui.add_space(top_space);
            let heading = ui.add(
                egui::Label::new(markdown_layout_job(
                    text,
                    size,
                    md_text(),
                    true,
                ))
                .wrap(),
            );
            if matches!(level, HeadingLevel::H1 | HeadingLevel::H2) {
                let line_rect = ui.available_rect_before_wrap();
                ui.painter().hline(
                    line_rect.x_range(),
                    heading.rect.bottom() + 4.0,
                    Stroke::new(1.0, md_border()),
                );
            }
            ui.add_space(6.0);
        }
        MarkdownBlock::BlockQuote(content) => {
            let quote_w = ui.available_width().max(160.0);
            Frame::new()
                .fill(md_canvas())
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(14, 10))
                .stroke(Stroke::new(1.0, md_border()))
                .show(ui, |ui| {
                    ui.set_max_width((quote_w - 28.0).max(120.0));
                    ui.horizontal_top(|ui| {
                        let (bar, _) = ui.allocate_exact_size(
                            egui::vec2(3.0, 18.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(bar, 2, md_border_strong());
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            render_markdown_text(
                                ui,
                                content,
                                13.5,
                                md_muted(),
                            );
                        });
                    });
                });
            ui.add_space(8.0);
        }
        MarkdownBlock::ListItem {
            text,
            depth,
            marker,
        } => {
            ui.horizontal_top(|ui| {
                ui.add_space(12.0 + *depth as f32 * 18.0);
                let marker_color = if *depth == 0 {
                    md_text()
                } else {
                    md_muted()
                };
                ui.label(RichText::new(marker).size(13.5).color(marker_color));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    render_markdown_text(ui, text, 13.5, md_text());
                });
            });
            ui.add_space(4.0);
        }
        MarkdownBlock::Paragraph(content) => {
            render_markdown_text(ui, content, 13.5, md_text());
            ui.add_space(8.0);
        }
        MarkdownBlock::CodeBlock { lang, code } => {
            let trimmed = code.trim_end();
            let copy_id = ui.scope_id().with(("md-code-copy", block_idx, hash_str(trimmed)));
            let now = ui.ctx().input(|i| i.time);
            let copied_until = ui
                .ctx()
                .data(|d| d.get_temp::<f64>(copy_id))
                .unwrap_or(0.0);
            let is_copied = now < copied_until;

            Frame::new()
                .fill(md_alt_bg())
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(12, 8))
                .stroke(Stroke::new(1.0, md_border()))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let lang_label = lang.trim();
                        if !lang_label.is_empty() {
                            ui.label(
                                RichText::new(lang_label)
                                    .monospace()
                                    .size(11.0)
                                    .color(md_muted()),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn_text = if is_copied {
                                RichText::new("✓ 已复制")
                                    .size(11.0)
                                    .color(md_green())
                            } else {
                                RichText::new("复制")
                                    .size(11.0)
                                    .color(md_muted())
                            };
                            if ui
                                .add(
                                    egui::Button::new(btn_text)
                                        .fill(md_canvas())
                                        .stroke(Stroke::new(1.0, md_border()))
                                        .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                ui.ctx().copy_text(trimmed.to_string());
                                ui.ctx().data_mut(|d| d.insert_temp(copy_id, now + 1.4));
                            }
                        });
                    });
                    if is_copied {
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::horizontal()
                        .id_salt(("md-code-block", block_idx))
                        .show(ui, |ui| {
                            let job = highlight::highlight_code_block(
                                trimmed,
                                lang,
                                FontId::monospace(12.5),
                            );
                            ui.add(egui::Label::new(job).selectable(true));
                        });
                });
            ui.add_space(10.0);
        }
        MarkdownBlock::Mermaid(code) => {
            render_mermaid_block(ui, code);
        }
        MarkdownBlock::Table(table) => {
            render_markdown_table(ui, table);
        }
        MarkdownBlock::Image { url, alt, title } => {
            let _ = render_markdown_image(ui, url, alt, title, base_dir, lightbox_id);
        }
        MarkdownBlock::Rule => {
            ui.add_space(6.0);
            ui.painter().hline(
                ui.available_rect_before_wrap().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, md_border()),
            );
            ui.add_space(10.0);
        }
    }
}

pub fn render_markdown_doc(ui: &mut Ui, doc: &mut OpenDocument) {
    let needs_parse = doc
        .markdown_cache
        .as_ref()
        .is_none_or(|c| c.hash != doc.content_hash);
    if needs_parse {
        doc.markdown_cache = Some(CachedMarkdown::parse(&doc.content, doc.content_hash));
    }

    let base_dir = doc.path.parent().map(Path::to_path_buf);
    let Some(cache) = doc.markdown_cache.as_mut() else {
        return;
    };

    let page_width = ui.available_width().max(200.0);
    let lightbox_id = ui
        .scope_id()
        .with(("markdown-preview-lightbox", &doc.path, doc.content_hash));
    Frame::new()
        .fill(md_canvas())
        .stroke(Stroke::new(1.0, md_border()))
        .inner_margin(Margin::symmetric(24, 20))
        .show(ui, |ui| {
            let content_max_w = (page_width - 50.0).max(180.0);
            ui.set_min_width(content_max_w);
            ui.set_max_width(content_max_w);

            if (content_max_w - cache.last_width).abs() > 4.0 {
                cache.last_width = content_max_w;
                cache.block_heights.fill(None);
            }

            let clip_rect = ui.clip_rect().expand(180.0);
            for (idx, block) in cache.blocks.iter().enumerate() {
                let start_y = ui.cursor().top();
                if let Some(known_h) = cache.block_heights[idx] {
                    let est_rect = Rect::from_min_size(
                        Pos2::new(ui.cursor().left(), start_y),
                        egui::vec2(content_max_w, known_h),
                    );
                    if !clip_rect.intersects(est_rect) {
                        ui.allocate_exact_size(
                            egui::vec2(content_max_w, known_h),
                            egui::Sense::hover(),
                        );
                        continue;
                    }
                }
                render_single_markdown_block(
                    ui,
                    block,
                    idx,
                    base_dir.as_deref(),
                    lightbox_id,
                );
                let measured_h = (ui.cursor().top() - start_y).max(1.0);
                cache.block_heights[idx] = Some(measured_h);
            }
        });
    render_markdown_lightbox(ui.ctx(), lightbox_id);
}

#[allow(dead_code)]
pub fn markdown_text(source: &str) -> String {
    let mut output = String::new();
    for event in Parser::new(source) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let hashes = match level {
                    HeadingLevel::H1 => "#",
                    HeadingLevel::H2 => "##",
                    HeadingLevel::H3 => "###",
                    HeadingLevel::H4 => "####",
                    HeadingLevel::H5 => "#####",
                    HeadingLevel::H6 => "######",
                };
                output.push_str(&format!("\n{hashes} "));
            }
            Event::End(TagEnd::Paragraph) => output.push_str("\n\n"),
            Event::Text(text) | Event::Code(text) | Event::Html(text) => output.push_str(&text),
            Event::SoftBreak | Event::HardBreak => output.push('\n'),
            Event::Start(Tag::Item) => output.push_str("\n• "),
            Event::End(TagEnd::Item) => output.push('\n'),
            _ => {}
        }
    }
    output.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        MarkdownBlock, MarkdownImageEntry, markdown_image_cache, parse_markdown_blocks,
        render_markdown_image, render_markdown_lightbox,
    };

    #[test]
    fn preview_preserves_inline_styles_and_nested_list_depth() {
        let blocks = parse_markdown_blocks(
            "- **Git:** body with `code` and [a link](https://example.com)\n  - nested item",
        );
        let items: Vec<_> = blocks
            .iter()
            .filter_map(|block| match block {
                MarkdownBlock::ListItem {
                    text,
                    depth,
                    marker,
                } => Some((text, depth, marker)),
                _ => None,
            })
            .collect();

        assert_eq!(items.len(), 2);
        assert_eq!((*items[0].1, items[0].2.as_str()), (0, "•"));
        assert_eq!((*items[1].1, items[1].2.as_str()), (1, "◦"));
        assert!(items[0].0.iter().any(|span| span.style.strong));
        assert!(items[0].0.iter().any(|span| span.style.code));
        assert!(
            items[0]
                .0
                .iter()
                .any(|span| span.style.link.as_deref() == Some("https://example.com"))
        );
    }

    #[test]
    fn double_clicking_embedded_image_opens_and_escape_closes_lightbox() {
        let ctx = egui::Context::default();
        let src = "data:image/png;base64,lightbox-test";
        let cache_key = src.to_string();
        let lightbox_id = egui::Id::NULL.with("markdown-lightbox-test");
        markdown_image_cache().lock().unwrap().insert(
            cache_key.clone(),
            MarkdownImageEntry::ReadyImage(
                egui::ColorImage::filled([360, 260], egui::Color32::WHITE),
                [360.0, 260.0],
            ),
        );

        let mut image_rect = None;
        let mut run_frame = |time: f64, events: Vec<egui::Event>| {
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw_input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    image_rect =
                        render_markdown_image(ui, src, "", "", None, lightbox_id);
                });
                render_markdown_lightbox(ui.ctx(), lightbox_id);
            });
            output.textures_delta.clear();
            image_rect
        };
        let center = run_frame(0.0, vec![])
            .expect("ready image should produce a clickable response")
            .center();
        let click = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };

        run_frame(0.2, vec![egui::Event::PointerMoved(center), click(true)]);
        run_frame(0.25, vec![click(false)]);
        run_frame(0.35, vec![egui::Event::PointerMoved(center), click(true)]);
        run_frame(0.4, vec![click(false)]);
        assert!(ctx.input(|input| {
            input
                .pointer
                .button_double_clicked(egui::PointerButton::Primary)
        }));
        assert!(
            ctx.data(|data| data
                .get_temp::<Option<super::MarkdownLightboxImage>>(lightbox_id)
                .flatten())
                .is_some()
        );

        run_frame(
            0.5,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            ctx.data(|data| data
                .get_temp::<Option<super::MarkdownLightboxImage>>(lightbox_id)
                .flatten())
                .is_none()
        );
        markdown_image_cache().lock().unwrap().remove(&cache_key);
    }
}

