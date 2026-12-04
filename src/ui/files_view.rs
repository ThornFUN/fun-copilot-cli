use std::path::PathBuf;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, TextureOptions, Ui, vec2,
};

use crate::files::{self, DocumentKind, FileTreeNode, ProjectFilesCache};
use crate::model::PanelLayout;
use crate::theme::{self, Icon};

pub enum FilesViewAction {
    OpenNewFileModal,
}

/// Renders compact Files controls inside the single unified top toolbar row.
pub fn render_files_toolbar_controls(
    ui: &mut Ui,
    cache: &mut ProjectFilesCache,
) -> Option<FilesViewAction> {
    let mut action = None;

    let breadcrumb = if let Some(active) = &cache.active_doc {
        if let Ok(rel) = active.strip_prefix(&cache.root_dir) {
            rel.display().to_string()
        } else {
            theme::abbreviate_home(active)
        }
    } else {
        theme::abbreviate_home(&cache.root_dir)
    };
    let full_path = cache
        .active_doc
        .as_deref()
        .map(theme::abbreviate_home)
        .unwrap_or_else(|| theme::abbreviate_home(&cache.root_dir));

    ui.label(
        RichText::new(breadcrumb)
            .monospace()
            .size(11.5)
            .color(theme::text_secondary()),
    )
    .on_hover_text(full_path);

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let is_dirty = cache
            .active_doc
            .as_ref()
            .and_then(|p| cache.open_docs.iter().find(|d| &d.path == p))
            .is_some_and(|d| d.is_dirty());

        if theme::toolbar_icon_button_accent(
            ui,
            Icon::Save,
            if is_dirty {
                "保存未保存更改 (⌘S)"
            } else {
                "保存 (⌘S)"
            },
            is_dirty,
        ) {
            cache.save_active_doc();
        }
        ui.add_space(2.0);
        if theme::toolbar_icon_button(ui, Icon::Plus, "新建文件") {
            action = Some(FilesViewAction::OpenNewFileModal);
        }
        ui.add_space(2.0);
        if theme::toolbar_icon_button(ui, Icon::Search, "快速打开文件 (⌘P)") {
            cache.open_quick_open();
        }
        ui.add_space(2.0);
        if theme::toolbar_icon_button(ui, Icon::CollapseAll, "全部折叠") {
            cache.collapse_all();
        }
        if cache.active_doc.is_some() {
            ui.add_space(2.0);
            if theme::toolbar_icon_button(ui, Icon::Locate, "定位到当前打开的文件") {
                cache.locate_active_file();
            }
        }
        ui.add_space(2.0);
        if theme::toolbar_icon_button(ui, Icon::Refresh, "刷新文件树") {
            cache.refresh();
        }

        if let Some(doc) = cache.active_doc_mut() {
            if matches!(
                doc.kind,
                DocumentKind::Markdown
                    | DocumentKind::Html
                    | DocumentKind::Mermaid
                    | DocumentKind::Svg
            ) {
                ui.add_space(4.0);
                let label = match doc.kind {
                    DocumentKind::Html => "HTML",
                    DocumentKind::Mermaid => "图表",
                    DocumentKind::Svg => "SVG",
                    _ => "Markdown",
                };
                let (icon, tip) = if doc.markdown_preview {
                    (Icon::Edit, format!("切换 {label} 源码"))
                } else {
                    (Icon::Eye, format!("切换 {label} 预览"))
                };
                if theme::toolbar_icon_button_accent(ui, icon, &tip, !doc.markdown_preview) {
                    doc.markdown_preview = !doc.markdown_preview;
                }
            } else if matches!(doc.kind, DocumentKind::Text) && doc.can_edit_text {
                ui.add_space(4.0);
                let (icon, tip) = if doc.fast_text_preview {
                    (Icon::Edit, "切换到编辑模式")
                } else {
                    (Icon::Eye, "切换到语法高亮预览")
                };
                if theme::toolbar_icon_button_accent(ui, icon, tip, !doc.fast_text_preview) {
                    doc.fast_text_preview = !doc.fast_text_preview;
                    if doc.fast_text_preview {
                        doc.rebuild_line_index();
                    }
                }
            }
        }
    });

    action
}

pub fn render_files_view(
    ui: &mut Ui,
    cache: &mut ProjectFilesCache,
    layout: &mut PanelLayout,
    modal_open: bool,
) -> bool {
    let mut layout_changed = false;

    // Poll active file for external disk modifications (~1.5s throttled)
    cache.check_active_doc_external_changes();

    // Keyboard shortcuts: ⌘S save, ⌘P quick open, ⌘F in-file find
    if !modal_open {
        ui.ctx().input_mut(|i| {
            if i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::S,
            )) {
                cache.save_active_doc();
            }
            if i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::P,
            )) {
                cache.open_quick_open();
            }
            if i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::F,
            )) {
                cache.find_open = true;
                cache.find_focus_requested = true;
            }
        });
    }

    ui.vertical(|ui| {

        if let Some(err) = &cache.error {
            Frame::new()
                .fill(theme::red_bg())
                .inner_margin(Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(err).size(12.0).color(theme::red()));
                });
        }

        // 2-column layout with draggable splitter
        let total_w = ui.available_width();
        let total_h = ui.available_height().max(120.0);
        layout.clamp();

        let tree_w = layout
            .files_tree_width
            .min((total_w * 0.45).max(PanelLayout::FILES_TREE_MIN));
        let editor_w = (total_w - tree_w - 8.0).max(200.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

            // Left column: Collapsible project file tree
            ui.allocate_ui_with_layout(
                vec2(tree_w, total_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_file_tree_pane(ui, cache, total_h);
                },
            );

            // Draggable splitter
            if theme::vertical_splitter(
                ui,
                "files-splitter-tree",
                &mut layout.files_tree_width,
                PanelLayout::FILES_TREE_MIN,
                PanelLayout::FILES_TREE_MAX,
            ) {
                layout_changed = true;
            }

            // Right column: Multi-tab editor & preview
            ui.allocate_ui_with_layout(
                vec2(editor_w, total_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_editor_pane(ui, cache, total_h);
                },
            );
        });
    });

    if cache.quick_open.open && !modal_open {
        render_quick_open_modal(ui.ctx(), cache);
    }

    layout_changed
}

fn render_quick_open_modal(ctx: &egui::Context, cache: &mut ProjectFilesCache) {
    let mut close_modal = false;
    let mut open_selected: Option<PathBuf> = None;

    let mut matches: Vec<(i32, &str, &PathBuf)> = cache
        .quick_open
        .indexed_files
        .iter()
        .filter_map(|(rel, path)| {
            files::fuzzy_score_path(rel, &cache.quick_open.query)
                .map(|score| (score, rel.as_str(), path))
        })
        .collect();
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    let visible_matches: Vec<(String, PathBuf)> = matches
        .into_iter()
        .take(30)
        .map(|(_, rel, path)| (rel.to_string(), path.clone()))
        .collect();

    if !visible_matches.is_empty() && cache.quick_open.selected_idx >= visible_matches.len() {
        cache.quick_open.selected_idx = 0;
    }

    egui::Window::new("快速打开文件")
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 68.0))
        .fixed_size(vec2(540.0, 380.0))
        .frame(
            Frame::new()
                .fill(theme::bg_elevated())
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                .inner_margin(Margin::same(12)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.add(
                    TextEdit::singleline(&mut cache.quick_open.query)
                        .hint_text("输入文件名或路径关键字模糊搜索 (⌘P)...")
                        .desired_width(470.0),
                );
                if cache.quick_open.focus_requested {
                    resp.request_focus();
                    cache.quick_open.focus_requested = false;
                }
                if resp.changed() {
                    cache.quick_open.selected_idx = 0;
                }
                if ui.small_button("×").clicked() {
                    close_modal = true;
                }
            });

            ctx.input(|i| {
                if i.key_pressed(egui::Key::Escape) {
                    close_modal = true;
                } else if i.key_pressed(egui::Key::ArrowDown) && !visible_matches.is_empty() {
                    cache.quick_open.selected_idx =
                        (cache.quick_open.selected_idx + 1) % visible_matches.len();
                } else if i.key_pressed(egui::Key::ArrowUp) && !visible_matches.is_empty() {
                    cache.quick_open.selected_idx = if cache.quick_open.selected_idx == 0 {
                        visible_matches.len() - 1
                    } else {
                        cache.quick_open.selected_idx - 1
                    };
                } else if i.key_pressed(egui::Key::Enter)
                    && let Some((_, path)) = visible_matches.get(cache.quick_open.selected_idx)
                {
                    open_selected = Some(path.clone());
                }
            });

            ui.add_space(6.0);
            ui.painter().hline(
                ui.available_rect_before_wrap().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, theme::border()),
            );
            ui.add_space(4.0);

            if visible_matches.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("没有匹配的文件")
                            .size(12.5)
                            .color(theme::text_muted()),
                    );
                });
            } else {
                ScrollArea::vertical()
                    .id_salt("quick-open-results")
                    .max_height(315.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, (rel, path)) in visible_matches.iter().enumerate() {
                            let selected = idx == cache.quick_open.selected_idx;
                            let (rect, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 28.0),
                                Sense::click(),
                            );
                            if selected {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(theme::RADIUS_SM),
                                    theme::accent_bg(),
                                );
                            } else if response.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(theme::RADIUS_SM),
                                    theme::bg_hover(),
                                );
                            }
                            let (dir_part, file_part) = match rel.rsplit_once('/') {
                                Some((d, f)) => (Some(d), f),
                                None => (None, rel.as_str()),
                            };
                            let mut text_x = rect.min.x + 10.0;
                            let name_galley = ui.painter().layout_no_wrap(
                                file_part.to_string(),
                                FontId::proportional(12.5),
                                if selected {
                                    theme::accent()
                                } else {
                                    theme::text_primary()
                                },
                            );
                            ui.painter().galley(
                                egui::pos2(text_x, rect.center().y - name_galley.size().y * 0.5),
                                name_galley.clone(),
                                theme::text_primary(),
                            );
                            text_x += name_galley.size().x + 8.0;
                            if let Some(dir) = dir_part {
                                ui.painter().text(
                                    egui::pos2(text_x, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    dir,
                                    FontId::monospace(11.0),
                                    theme::text_muted(),
                                );
                            }
                            if response.clicked() {
                                open_selected = Some(path.clone());
                            }
                        }
                    });
            }
        });

    if let Some(path) = open_selected {
        cache.quick_open.open = false;
        cache.open_file(&path);
        cache.locate_file(&path);
    } else if close_modal {
        cache.quick_open.open = false;
    }
}

fn render_file_tree_pane(ui: &mut Ui, cache: &mut ProjectFilesCache, height: f32) {
    let mut toggle_dir: Option<PathBuf> = None;
    let mut open_file: Option<PathBuf> = None;
    let scroll_target = cache.pending_scroll_to_path.clone();
    let mut scrolled_to_target = false;

    ScrollArea::vertical()
        .id_salt("files-project-tree-scroll")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
                for node in &cache.nodes {
                    render_tree_node(
                        ui,
                        node,
                        0,
                        cache.selected_path.as_ref(),
                        scroll_target.as_ref(),
                        &mut scrolled_to_target,
                        &mut toggle_dir,
                        &mut open_file,
                    );
                }
            });
        });

    if scrolled_to_target {
        cache.pending_scroll_to_path = None;
    }
    if let Some(dir) = toggle_dir {
        cache.toggle_dir(&dir);
    }
    if let Some(file) = open_file {
        cache.open_file(&file);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_tree_node(
    ui: &mut Ui,
    node: &FileTreeNode,
    depth: usize,
    selected_path: Option<&PathBuf>,
    scroll_target: Option<&PathBuf>,
    scrolled_to_target: &mut bool,
    toggle_dir: &mut Option<PathBuf>,
    open_file: &mut Option<PathBuf>,
) {
    let selected = selected_path == Some(&node.path);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 25.0), Sense::click());
    if scroll_target == Some(&node.path) {
        response.scroll_to_me(Some(Align::Center));
        *scrolled_to_target = true;
    }

    if ui.is_rect_visible(rect) {
        let bg = if selected {
            theme::accent_bg()
        } else if response.hovered() {
            theme::bg_hover()
        } else {
            Color32::TRANSPARENT
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);

        let indent = 6.0 + (depth as f32) * 16.0;
        if node.is_dir {
            theme::paint_chevron(
                ui.painter(),
                egui::pos2(rect.left() + indent + 4.0, rect.center().y),
                !node.collapsed,
                theme::text_muted(),
            );
            let folder = egui::Rect::from_center_size(
                egui::pos2(rect.left() + indent + 18.0, rect.center().y),
                vec2(12.0, 12.0),
            );
            theme::paint_icon(ui.painter(), folder, Icon::Folder, theme::text_secondary());
        } else {
            let file_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + indent + 16.0, rect.center().y),
                vec2(11.0, 11.0),
            );
            theme::paint_icon(ui.painter(), file_rect, Icon::File, theme::text_muted());
        }

        let name_x = rect.left() + indent + 29.0;
        let max_w = (rect.right() - name_x - 24.0).max(20.0);
        let font = FontId::proportional(12.5);
        let display = theme::truncate_text_to_width(ui.painter(), &node.name, font.clone(), max_w);
        ui.painter().text(
            egui::pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            display,
            font,
            if selected {
                theme::text_primary()
            } else {
                theme::text_secondary()
            },
        );

        if let Some(status) = &node.git_status {
            ui.painter().text(
                egui::pos2(rect.right() - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                status,
                FontId::monospace(11.0),
                files::file_badge_color(status),
            );
        }
    }

    if response.clicked() {
        if node.is_dir {
            *toggle_dir = Some(node.path.clone());
        } else {
            *open_file = Some(node.path.clone());
        }
    }
    if node.is_dir && node.name.contains('/') {
        response.on_hover_text(&node.name);
    }

    if node.is_dir && !node.collapsed {
        for child in &node.children {
            render_tree_node(
                ui,
                child,
                depth + 1,
                selected_path,
                scroll_target,
                scrolled_to_target,
                toggle_dir,
                open_file,
            );
        }
    }
}

fn render_editor_pane(ui: &mut Ui, cache: &mut ProjectFilesCache, total_h: f32) {
    if cache.open_docs.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("从左侧文件树选择文件开始查看或编辑")
                    .size(13.0)
                    .color(theme::text_muted()),
            );
        });
        return;
    }

    let mut select_tab: Option<PathBuf> = None;
    let mut close_tab: Option<PathBuf> = None;

    // Multi-tab bar
    Frame::new()
        .fill(theme::bg_surface())
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ScrollArea::horizontal()
                .id_salt("files-tabs-bar")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for doc in &cache.open_docs {
                            let active = cache.active_doc.as_ref() == Some(&doc.path);
                            let label = if doc.is_dirty() {
                                format!("{} ●", doc.name)
                            } else {
                                doc.name.clone()
                            };
                            Frame::new()
                                .fill(if active {
                                    theme::bg_terminal()
                                } else {
                                    theme::bg_inset()
                                })
                                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                .stroke(Stroke::new(
                                    1.0,
                                    if active {
                                        theme::accent_border()
                                    } else {
                                        theme::border()
                                    },
                                ))
                                .inner_margin(Margin::symmetric(10, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(label).size(12.0).color(
                                                        if active {
                                                            theme::text_primary()
                                                        } else {
                                                            theme::text_secondary()
                                                        },
                                                    ),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .clicked()
                                        {
                                            select_tab = Some(doc.path.clone());
                                        }
                                        ui.add_space(4.0);
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new("×")
                                                        .size(13.0)
                                                        .color(theme::text_muted()),
                                                )
                                                .sense(Sense::click()),
                                            )
                                            .clicked()
                                        {
                                            close_tab = Some(doc.path.clone());
                                        }
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
                });
        });

    if let Some(path) = select_tab {
        cache.active_doc = Some(path.clone());
        cache.selected_path = Some(path);
    }
    if let Some(path) = close_tab {
        cache.close_doc(&path);
    }

    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::border()),
    );

    // Editor / Preview body
    let mut header_used_h = 38.0_f32;
    let body_w = ui.available_width().max(200.0);

    // External disk-change banner for dirty documents
    let is_externally_modified = cache
        .active_doc
        .as_ref()
        .and_then(|p| cache.open_docs.iter().find(|d| &d.path == p))
        .is_some_and(|d| d.externally_modified);
    if is_externally_modified {
        let mut do_reload = false;
        let mut do_dismiss = false;
        Frame::new()
            .fill(theme::orange().gamma_multiply(0.14))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_min_width((body_w - 24.0).max(160.0));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("⚠ 文件已在外部被修改，当前存在未保存更改")
                            .size(12.0)
                            .color(theme::orange()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("忽略").clicked() {
                            do_dismiss = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("重新加载").size(11.5).color(Color32::WHITE),
                                )
                                .fill(theme::orange())
                                .corner_radius(CornerRadius::same(4)),
                            )
                            .clicked()
                        {
                            do_reload = true;
                        }
                    });
                });
            });
        header_used_h += 34.0;
        let root_dir = cache.root_dir.clone();
        let git_status = cache.git_status.clone();
        if let Some(doc) = cache.active_doc_mut() {
            if do_reload {
                if let Err(err) = doc.reload_from_disk(&root_dir, &git_status) {
                    cache.error = Some(err);
                }
            } else if do_dismiss {
                doc.externally_modified = false;
                doc.disk_modified = std::fs::metadata(&doc.path)
                    .and_then(|m| m.modified())
                    .ok();
            }
        }
    }

    // In-file ⌘F search bar
    let mut active_match_line: Option<usize> = None;
    if cache.find_open {
        let match_lines: Vec<usize> = {
            let q = cache.find_query.trim().to_lowercase();
            if q.is_empty() {
                Vec::new()
            } else if let Some(doc) = cache
                .active_doc
                .as_ref()
                .and_then(|p| cache.open_docs.iter().find(|d| &d.path == p))
            {
                (0..doc.line_count())
                    .filter(|&idx| doc.line_str(idx).to_lowercase().contains(&q))
                    .collect()
            } else {
                Vec::new()
            }
        };
        if !match_lines.is_empty() && cache.find_current_match >= match_lines.len() {
            cache.find_current_match = 0;
        }
        active_match_line = match_lines.get(cache.find_current_match).copied();

        let mut close_find = false;
        let mut step_prev = false;
        let mut step_next = false;
        Frame::new()
            .fill(theme::bg_surface())
            .inner_margin(Margin::symmetric(12, 5))
            .show(ui, |ui| {
                ui.set_min_width((body_w - 24.0).max(160.0));
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        TextEdit::singleline(&mut cache.find_query)
                            .hint_text("页内搜索 (⌘F)...")
                            .desired_width(220.0),
                    );
                    if cache.find_focus_requested {
                        resp.request_focus();
                        cache.find_focus_requested = false;
                    }
                    if resp.changed() {
                        cache.find_current_match = 0;
                        if let Some(&first_line) = match_lines.first() {
                            cache.pending_scroll_line = Some(first_line);
                        }
                    }
                    if !cache.find_query.trim().is_empty() {
                        let count_label = if match_lines.is_empty() {
                            "0/0 行".to_string()
                        } else {
                            format!("{}/{} 行", cache.find_current_match + 1, match_lines.len())
                        };
                        ui.label(
                            RichText::new(count_label)
                                .size(11.5)
                                .monospace()
                                .color(theme::text_muted()),
                        );
                    }
                    if ui.small_button("↑").on_hover_text("上一处 (Shift+Enter)").clicked() {
                        step_prev = true;
                    }
                    if ui.small_button("↓").on_hover_text("下一处 (Enter)").clicked() {
                        step_next = true;
                    }
                    if ui.small_button("×").on_hover_text("关闭 (Esc)").clicked() {
                        close_find = true;
                    }
                    if resp.has_focus() {
                        ui.ctx().input(|i| {
                            if i.key_pressed(egui::Key::Escape) {
                                close_find = true;
                            } else if i.key_pressed(egui::Key::Enter) {
                                if i.modifiers.shift {
                                    step_prev = true;
                                } else {
                                    step_next = true;
                                }
                            }
                        });
                    }
                });
            });
        header_used_h += 34.0;
        ui.painter().hline(
            ui.available_rect_before_wrap().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, theme::border()),
        );

        if !match_lines.is_empty() {
            if step_prev {
                cache.find_current_match = if cache.find_current_match == 0 {
                    match_lines.len() - 1
                } else {
                    cache.find_current_match - 1
                };
                active_match_line = match_lines.get(cache.find_current_match).copied();
                cache.pending_scroll_line = active_match_line;
            } else if step_next {
                cache.find_current_match = (cache.find_current_match + 1) % match_lines.len();
                active_match_line = match_lines.get(cache.find_current_match).copied();
                cache.pending_scroll_line = active_match_line;
            }
        }
        if close_find {
            cache.find_open = false;
        }
    }

    let find_query = if cache.find_open && !cache.find_query.trim().is_empty() {
        Some(cache.find_query.trim().to_string())
    } else {
        None
    };
    let pending_scroll_line = cache.pending_scroll_line.take();
    let body_h = (total_h - header_used_h).max(100.0);
    let Some(doc) = cache.active_doc_mut() else {
        return;
    };

    if matches!(doc.kind, DocumentKind::Loading) {
        ui.allocate_ui_with_layout(
            vec2(body_w, body_h),
            Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "正在后台加载 {}（{}）…",
                            doc.name,
                            files::format_byte_size(doc.byte_len)
                        ))
                        .size(13.0)
                        .color(theme::text_secondary()),
                    );
                });
            },
        );
        return;
    }

    let use_virtualized_text = match doc.kind {
        DocumentKind::Image(_) | DocumentKind::Loading => false,
        DocumentKind::Markdown
        | DocumentKind::Html
        | DocumentKind::Mermaid
        | DocumentKind::Svg
            if doc.markdown_preview =>
        {
            false
        }
        DocumentKind::Markdown
        | DocumentKind::Html
        | DocumentKind::Mermaid
        | DocumentKind::Svg
        | DocumentKind::Text => {
            doc.fast_text_preview
                || !doc.can_edit_text
                || find_query.is_some()
                || pending_scroll_line.is_some()
        }
    };

    if use_virtualized_text {
        render_virtualized_text_preview(
            ui,
            doc,
            body_w,
            body_h,
            find_query.as_deref(),
            active_match_line,
            pending_scroll_line,
        );
        return;
    }

    ScrollArea::vertical()
        .id_salt(("files-editor-body", &doc.path))
        .max_height(body_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let inner_w = (body_w - 44.0).max(180.0);
            Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                match &doc.kind {
                    DocumentKind::Loading => {}
                    DocumentKind::Image(img) => {
                        let texture = doc.texture.get_or_insert_with(|| {
                            ui.ctx().load_texture(
                                doc.path.display().to_string(),
                                img.clone(),
                                TextureOptions::LINEAR,
                            )
                        });
                        let max_w = inner_w.min(960.0);
                        let size = texture.size_vec2();
                        let scale = if size.x > max_w { max_w / size.x } else { 1.0 };
                        ui.centered_and_justified(|ui| {
                            ui.image((texture.id(), size * scale));
                        });
                    }
                    DocumentKind::Markdown if doc.markdown_preview => {
                        files::render_markdown_doc(ui, doc);
                    }
                    DocumentKind::Html if doc.markdown_preview => {
                        files::render_html_preview(ui, doc);
                    }
                    DocumentKind::Mermaid if doc.markdown_preview => {
                        files::render_mermaid_block(ui, &doc.content);
                    }
                    DocumentKind::Svg if doc.markdown_preview => {
                        files::render_svg_preview(ui, &doc.content);
                    }
                    DocumentKind::Markdown
                    | DocumentKind::Html
                    | DocumentKind::Mermaid
                    | DocumentKind::Svg
                    | DocumentKind::Text => {
                        let resp = ui.add(
                            TextEdit::multiline(&mut doc.content)
                                .font(FontId::monospace(13.0))
                                .code_editor()
                                .frame(Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .desired_rows(32),
                        );
                        if resp.changed() {
                            doc.mark_content_modified();
                        }
                    }
                }
            });
        });
}

fn render_virtualized_text_preview(
    ui: &mut Ui,
    doc: &mut files::OpenDocument,
    body_w: f32,
    body_h: f32,
    search_query: Option<&str>,
    active_match_line: Option<usize>,
    pending_scroll_line: Option<usize>,
) {
    let total_lines = doc.line_count();
    let size_label = files::format_byte_size(doc.byte_len);

    // Compact banner explaining fast virtualized preview
    Frame::new()
        .fill(theme::bg_inset())
        .inner_margin(Margin::symmetric(14, 6))
        .show(ui, |ui| {
            ui.set_min_width((body_w - 28.0).max(160.0));
            ui.horizontal(|ui| {
                let info = if doc.can_edit_text {
                    format!("语法高亮只读预览 · {total_lines} 行 · {size_label}")
                } else {
                    format!(
                        "超大文件极速只读预览 · {total_lines} 行 · {size_label}（已锁定只读防止编辑卡顿）"
                    )
                };
                ui.label(
                    RichText::new(info)
                        .size(11.5)
                        .color(theme::text_secondary()),
                );
                if doc.can_edit_text {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("切换到编辑模式")
                                        .size(11.0)
                                        .color(theme::accent()),
                                )
                                .fill(theme::accent_bg())
                                .stroke(Stroke::new(1.0, theme::accent_border()))
                                .corner_radius(CornerRadius::same(4)),
                            )
                            .clicked()
                        {
                            doc.fast_text_preview = false;
                        }
                    });
                }
            });
        });

    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::border()),
    );

    let scroll_h = (body_h - 34.0).max(80.0);
    let row_h = 19.5_f32;
    let digits = total_lines.max(1).ilog10() as usize + 1;
    let gutter_w = ((digits as f32) * 8.0 + 22.0).max(46.0);
    let mono_font = FontId::monospace(12.5);
    let line_num_font = FontId::monospace(11.5);
    let lang = files::highlight::Language::from_path(&doc.path);

    let mut scroll_area = ScrollArea::both()
        .id_salt(("files-fast-preview", &doc.path))
        .max_height(scroll_h)
        .auto_shrink([false, false]);
    if let Some(target_line) = pending_scroll_line {
        let target_y = (target_line.saturating_sub(3) as f32) * row_h;
        scroll_area = scroll_area.vertical_scroll_offset(target_y);
    }

    scroll_area.show_rows(ui, row_h, total_lines, |ui, row_range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let min_row_w = (body_w - 16.0).max(200.0);

            for line_idx in row_range {
                let raw_line = doc.line_str(line_idx);
                let display_line = truncate_long_preview_line(raw_line);
                let line_w = (gutter_w + 16.0 + (display_line.len() as f32) * 7.8).max(min_row_w);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(line_w, row_h), Sense::click());

                if ui.is_rect_visible(rect) {
                    let painter = ui.painter();
                    if active_match_line == Some(line_idx) {
                        painter.rect_filled(rect, 0, theme::orange().gamma_multiply(0.16));
                    } else if response.hovered() {
                        painter.rect_filled(rect, 0, theme::bg_hover());
                    }
                    let gutter_rect = egui::Rect::from_min_size(
                        rect.min,
                        vec2(gutter_w, row_h),
                    );
                    painter.rect_filled(gutter_rect, 0, theme::bg_inset());
                    painter.vline(
                        gutter_rect.right(),
                        rect.y_range(),
                        Stroke::new(1.0, theme::border()),
                    );
                    painter.text(
                        egui::pos2(gutter_rect.right() - 8.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        (line_idx + 1).to_string(),
                        line_num_font.clone(),
                        theme::text_muted(),
                    );
                    let job = files::highlight::highlight_line(
                        &display_line,
                        lang,
                        mono_font.clone(),
                        search_query,
                    );
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let text_y = rect.center().y - galley.size().y * 0.5;
                    painter.galley(
                        egui::pos2(gutter_rect.right() + 10.0, text_y),
                        galley,
                        theme::text_primary(),
                    );
                }
            }
        });
}

fn truncate_long_preview_line(line: &str) -> std::borrow::Cow<'_, str> {
    if line.len() <= files::MAX_FAST_PREVIEW_LINE_CHARS {
        return std::borrow::Cow::Borrowed(line);
    }
    let mut cut_byte = line.len();
    for (char_count, (byte_idx, _)) in line.char_indices().enumerate() {
        if char_count == files::MAX_FAST_PREVIEW_LINE_CHARS {
            cut_byte = byte_idx;
            break;
        }
    }
    if cut_byte == line.len() {
        std::borrow::Cow::Borrowed(line)
    } else {
        let total_chars = line.chars().count();
        std::borrow::Cow::Owned(format!(
            "{}  … [该行共 {total_chars} 字符，已截断显示]",
            &line[..cut_byte]
        ))
    }
}
