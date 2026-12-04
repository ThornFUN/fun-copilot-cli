use std::collections::HashSet;
use std::path::Path;

use egui::{
    Align, Align2, Color32, ComboBox, CornerRadius, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui, vec2,
};

use crate::git::{ChangedFileTreeNode, ProjectGitCache, RefTreeNode};
use crate::model::PanelLayout;
use crate::theme::{self, Icon};

pub fn render_git_view(
    ui: &mut Ui,
    project_dir: &Path,
    cache: &mut ProjectGitCache,
    layout: &mut PanelLayout,
) -> bool {
    let mut layout_changed = false;

    ui.vertical(|ui| {
        // Top toolbar
        Frame::new()
            .fill(theme::BG_SURFACE)
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Branch/Tag dropdown filter
                    let current_ref_label = cache
                        .selected_ref
                        .as_deref()
                        .unwrap_or("全部分支与标签")
                        .strip_prefix("refs/heads/")
                        .or_else(|| {
                            cache
                                .selected_ref
                                .as_deref()
                                .and_then(|r| r.strip_prefix("refs/remotes/"))
                        })
                        .or_else(|| {
                            cache
                                .selected_ref
                                .as_deref()
                                .and_then(|r| r.strip_prefix("refs/tags/"))
                        })
                        .or(cache.selected_ref.as_deref())
                        .unwrap_or("全部分支与标签")
                        .to_string();

                    let mut ref_changed = false;
                    ComboBox::from_id_salt("git-ref-filter")
                        .width(170.0)
                        .selected_text(current_ref_label)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(&mut cache.selected_ref, None, "全部分支与标签")
                                .changed()
                            {
                                ref_changed = true;
                            }
                            if let Some(repo) = &cache.repository {
                                for r in &repo.refs {
                                    let label = format!("{} ({})", r.name, r.kind);
                                    if ui
                                        .selectable_value(
                                            &mut cache.selected_ref,
                                            Some(r.full_name.clone()),
                                            label,
                                        )
                                        .changed()
                                    {
                                        ref_changed = true;
                                    }
                                }
                            }
                        });
                    if ref_changed {
                        cache.refresh_commits();
                    }

                    ui.add_space(8.0);

                    // Search box
                    Frame::new()
                        .fill(theme::BG_INSET)
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                                theme::paint_icon(
                                    ui.painter(),
                                    icon_rect,
                                    Icon::Search,
                                    theme::TEXT_MUTED,
                                );
                                let resp = ui.add(
                                    TextEdit::singleline(&mut cache.query)
                                        .frame(Frame::NONE)
                                        .desired_width(220.0)
                                        .font(FontId::proportional(12.0))
                                        .hint_text(
                                            RichText::new("搜索提交信息、作者或哈希...")
                                                .color(theme::TEXT_MUTED),
                                        ),
                                );
                                if resp.changed() {
                                    cache.refresh_commits();
                                }
                            });
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("刷新").size(12.0).color(theme::TEXT_SECONDARY),
                                )
                                .fill(theme::BG_INSET)
                                .stroke(Stroke::new(1.0, theme::BORDER))
                                .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                            )
                            .clicked()
                        {
                            cache.reload(project_dir);
                        }
                        if let Some(repo) = &cache.repository {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!("{} 条提交", cache.commits.len()))
                                    .size(11.5)
                                    .color(theme::TEXT_MUTED),
                            );
                            if !repo.branch.is_empty() {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(format!("HEAD: {}", repo.branch))
                                        .monospace()
                                        .size(11.5)
                                        .color(theme::GREEN),
                                );
                            }
                        }
                    });
                });
            });

        ui.painter().hline(
            ui.available_rect_before_wrap().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, theme::BORDER),
        );

        if let Some(err) = &cache.error {
            Frame::new()
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("无法读取 Git 仓库：{err}"))
                            .size(13.0)
                            .color(theme::ORANGE),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("当前目录：{}", project_dir.display()))
                            .monospace()
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                    );
                });
            return;
        }

        // 3-column layout with 2 draggable splitters
        let total_w = ui.available_width();
        let total_h = ui.available_height().max(120.0);
        layout.clamp();

        let left_w = layout
            .git_refs_width
            .min((total_w * 0.35).max(PanelLayout::GIT_REFS_MIN));
        let mid_w = layout
            .git_commits_width
            .min((total_w - left_w - 220.0).max(PanelLayout::GIT_COMMITS_MIN));
        let right_w = (total_w - left_w - mid_w - 16.0).max(200.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

            // Column 1: Vertically indented Ref Tree
            ui.allocate_ui_with_layout(
                vec2(left_w, total_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_ref_tree_pane(ui, cache, total_h);
                },
            );

            // Splitter 1
            if theme::vertical_splitter(
                ui,
                "git-splitter-left",
                &mut layout.git_refs_width,
                PanelLayout::GIT_REFS_MIN,
                PanelLayout::GIT_REFS_MAX,
            ) {
                layout_changed = true;
            }

            // Column 2: Commit History
            ui.allocate_ui_with_layout(
                vec2(mid_w, total_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_commit_history_pane(ui, cache, total_h);
                },
            );

            // Splitter 2
            if theme::vertical_splitter(
                ui,
                "git-splitter-mid",
                &mut layout.git_commits_width,
                PanelLayout::GIT_COMMITS_MIN,
                PanelLayout::GIT_COMMITS_MAX,
            ) {
                layout_changed = true;
            }

            // Column 3: Changed File Tree (top) + Structured Commit Details & Diff (bottom)
            ui.allocate_ui_with_layout(
                vec2(right_w, total_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_commit_detail_pane(ui, cache, total_h);
                },
            );
        });
    });

    layout_changed
}

fn render_ref_tree_pane(ui: &mut Ui, cache: &mut ProjectGitCache, height: f32) {
    let mut clicked_ref: Option<Option<String>> = None;
    let mut toggled_node: Option<String> = None;

    ScrollArea::vertical()
        .id_salt("git-ref-tree-scroll")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
                // "All" root item
                let all_selected = cache.selected_ref.is_none();
                if ref_row(ui, 0, "All Branches", false, false, all_selected, false, false).clicked() {
                    clicked_ref = Some(None);
                }
                ui.add_space(4.0);

                for node in &cache.ref_tree {
                    render_ref_node(
                        ui,
                        node,
                        0,
                        cache.selected_ref.as_deref(),
                        &cache.collapsed_ref_nodes,
                        &mut clicked_ref,
                        &mut toggled_node,
                    );
                }
            });
        });

    if let Some(id) = toggled_node
        && !cache.collapsed_ref_nodes.remove(&id)
    {
        cache.collapsed_ref_nodes.insert(id);
    }
    if let Some(new_ref) = clicked_ref {
        cache.selected_ref = new_ref;
        cache.refresh_commits();
    }
}

fn render_ref_node(
    ui: &mut Ui,
    node: &RefTreeNode,
    depth: usize,
    selected_ref: Option<&str>,
    collapsed_set: &HashSet<String>,
    clicked_ref: &mut Option<Option<String>>,
    toggled_node: &mut Option<String>,
) {
    let has_children = !node.children.is_empty();
    let is_collapsed = collapsed_set.contains(&node.id);
    let is_selected = node.full_ref.as_deref().is_some() && node.full_ref.as_deref() == selected_ref;

    let resp = ref_row(
        ui,
        depth,
        &node.label,
        has_children,
        is_collapsed,
        is_selected,
        node.is_head || node.is_current,
        node.is_tag,
    );

    if resp.clicked() {
        if has_children {
            *toggled_node = Some(node.id.clone());
        } else if let Some(full) = &node.full_ref {
            *clicked_ref = Some(Some(full.clone()));
        }
    }

    if has_children && !is_collapsed {
        for child in &node.children {
            render_ref_node(
                ui,
                child,
                depth + 1,
                selected_ref,
                collapsed_set,
                clicked_ref,
                toggled_node,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn ref_row(
    ui: &mut Ui,
    depth: usize,
    label: &str,
    has_children: bool,
    collapsed: bool,
    selected: bool,
    highlight: bool,
    is_tag: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    let bg = if selected {
        theme::ACCENT_BG
    } else if response.hovered() {
        theme::BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);

    let indent = 8.0 + (depth as f32) * 14.0;
    if has_children {
        theme::paint_chevron(
            ui.painter(),
            egui::pos2(rect.left() + indent + 4.0, rect.center().y),
            !collapsed,
            theme::TEXT_MUTED,
        );
    } else {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 4.0, rect.center().y),
            vec2(11.0, 11.0),
        );
        theme::paint_icon(
            ui.painter(),
            icon_rect,
            if is_tag { Icon::Tag } else { Icon::GitBranch },
            if highlight {
                theme::GREEN
            } else if is_tag {
                theme::ORANGE
            } else {
                theme::TEXT_MUTED
            },
        );
    }

    let text_x = rect.left() + indent + 16.0;
    let max_w = (rect.right() - text_x - 6.0).max(20.0);
    let font = FontId::proportional(if has_children { 12.0 } else { 12.5 });
    let display = theme::truncate_text_to_width(ui.painter(), label, font.clone(), max_w);
    ui.painter().text(
        egui::pos2(text_x, rect.center().y),
        Align2::LEFT_CENTER,
        display,
        font,
        if selected || highlight {
            theme::TEXT_PRIMARY
        } else if has_children {
            theme::TEXT_MUTED
        } else {
            theme::TEXT_SECONDARY
        },
    );

    response
}

fn render_commit_history_pane(ui: &mut Ui, cache: &mut ProjectGitCache, height: f32) {
    let mut clicked_hash: Option<String> = None;

    ScrollArea::vertical()
        .id_salt("git-commit-history-scroll")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(6)).show(ui, |ui| {
                for (index, commit) in cache.commits.iter().enumerate() {
                    let selected = cache.selected_commit.as_deref() == Some(commit.hash.as_str());
                    let is_merge = commit.parents.len() > 1;
                    let width = ui.available_width();
                    let row_h = 46.0;
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(width, row_h), Sense::click());

                    let bg = if selected {
                        theme::ACCENT_BG
                    } else if response.hovered() {
                        theme::BG_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);

                    // Vertical green rail & node dot
                    let rail_x = rect.left() + 14.0;
                    let rail_color = theme::GREEN.gamma_multiply(0.55);
                    if index > 0 {
                        ui.painter().line_segment(
                            [egui::pos2(rail_x, rect.top()), egui::pos2(rail_x, rect.center().y)],
                            Stroke::new(1.5, rail_color),
                        );
                    }
                    if index + 1 < cache.commits.len() {
                        ui.painter().line_segment(
                            [
                                egui::pos2(rail_x, rect.center().y),
                                egui::pos2(rail_x, rect.bottom()),
                            ],
                            Stroke::new(1.5, rail_color),
                        );
                    }
                    let dot_color = if is_merge { theme::PURPLE } else { theme::GREEN };
                    ui.painter()
                        .circle_filled(egui::pos2(rail_x, rect.center().y), 4.0, dot_color);

                    // Subject line
                    let text_left = rect.left() + 28.0;
                    let subj_max_w = (rect.right() - text_left - 8.0).max(30.0);
                    let subj_font = FontId::proportional(12.5);
                    let subj = theme::truncate_text_to_width(
                        ui.painter(),
                        &commit.subject,
                        subj_font.clone(),
                        subj_max_w,
                    );
                    ui.painter().text(
                        egui::pos2(text_left, rect.top() + 15.0),
                        Align2::LEFT_CENTER,
                        subj,
                        subj_font,
                        if selected {
                            theme::TEXT_PRIMARY
                        } else if is_merge {
                            theme::TEXT_MUTED
                        } else {
                            theme::TEXT_SECONDARY
                        },
                    );

                    // Meta line: short hash + author + relative time
                    let short_hash = &commit.hash[..commit.hash.len().min(7)];
                    let meta = format!("{} · {} · {}", short_hash, commit.author, commit.relative_time);
                    let meta_font = FontId::proportional(11.0);
                    let meta_text = theme::truncate_text_to_width(
                        ui.painter(),
                        &meta,
                        meta_font.clone(),
                        subj_max_w,
                    );
                    ui.painter().text(
                        egui::pos2(text_left, rect.top() + 33.0),
                        Align2::LEFT_CENTER,
                        meta_text,
                        meta_font,
                        theme::TEXT_MUTED,
                    );

                    if response.clicked() {
                        clicked_hash = Some(commit.hash.clone());
                    }
                }
            });
        });

    if let Some(hash) = clicked_hash {
        cache.select_commit(&hash);
    }
}

fn render_commit_detail_pane(ui: &mut Ui, cache: &mut ProjectGitCache, total_h: f32) {
    let Some(detail) = cache.detail.clone() else {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("选择一条提交查看变更文件与详情")
                    .size(13.0)
                    .color(theme::TEXT_MUTED),
            );
        });
        return;
    };

    let top_h = (total_h * 0.48).clamp(160.0, total_h - 160.0);
    let bottom_h = (total_h - top_h - 2.0).max(120.0);

    // Top half: Vertically indented Changed File Tree + File Diff
    let mut clicked_file: Option<String> = None;
    let mut toggled_dir: Option<String> = None;

    ScrollArea::vertical()
        .id_salt("git-changed-files-scroll")
        .max_height(top_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.label(
                    RichText::new(format!("变更文件（{}）", detail.files.len()))
                        .size(12.0)
                        .strong()
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(6.0);

                for node in &detail.file_tree {
                    render_changed_file_node(
                        ui,
                        node,
                        0,
                        cache.selected_file.as_deref(),
                        &cache.collapsed_file_dirs,
                        &mut clicked_file,
                        &mut toggled_dir,
                    );
                }

                if !cache.diff.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!(
                            "Diff · {}",
                            cache.selected_file.as_deref().unwrap_or("")
                        ))
                        .monospace()
                        .size(11.5)
                        .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(theme::BG_CODE_BLOCK)
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            for line in cache.diff.lines().take(200) {
                                let color = if line.starts_with('+') && !line.starts_with("+++") {
                                    theme::GREEN
                                } else if line.starts_with('-') && !line.starts_with("---") {
                                    theme::RED
                                } else if line.starts_with("@@") {
                                    theme::BLUE
                                } else {
                                    theme::TEXT_SECONDARY
                                };
                                ui.label(
                                    RichText::new(line)
                                        .monospace()
                                        .size(11.5)
                                        .color(color),
                                );
                            }
                        });
                }
            });
        });

    if let Some(dir) = toggled_dir
        && !cache.collapsed_file_dirs.remove(&dir)
    {
        cache.collapsed_file_dirs.insert(dir);
    }
    if let Some(file) = clicked_file {
        cache.select_file(&file);
    }

    // Divider between top changed files & bottom commit metadata
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::BORDER),
    );

    // Bottom half: Structured commit info
    ScrollArea::vertical()
        .id_salt("git-commit-meta-scroll")
        .max_height(bottom_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.label(
                    RichText::new(&detail.commit.subject)
                        .size(14.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(6.0);

                // Ref / branch tags
                if !detail.commit.refs.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for tag in &detail.commit.refs {
                            Frame::new()
                                .fill(theme::BLUE_BG)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(7, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(tag)
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::BLUE),
                                    );
                                });
                        }
                    });
                    ui.add_space(8.0);
                }

                // Commit metadata grid (hash / author / email / date)
                Frame::new()
                    .fill(theme::BG_INSET)
                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        meta_kv(ui, "Commit", &detail.commit.hash, true);
                        meta_kv(
                            ui,
                            "Author",
                            &format!("{} <{}>", detail.commit.author, detail.commit.author_email),
                            false,
                        );
                        meta_kv(
                            ui,
                            "Date",
                            &format!("{} ({})", detail.commit.authored, detail.commit.relative_time),
                            false,
                        );
                    });

                if !detail.parsed_body.prose.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(&detail.parsed_body.prose)
                            .size(12.5)
                            .color(theme::TEXT_SECONDARY),
                    );
                }

                // Structured [Key]:{Value} blocks
                if !detail.parsed_body.structured_fields.is_empty() {
                    ui.add_space(10.0);
                    for (key, value) in &detail.parsed_body.structured_fields {
                        Frame::new()
                            .fill(theme::BG_SURFACE)
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("[{key}]"))
                                            .monospace()
                                            .size(11.5)
                                            .strong()
                                            .color(theme::BLUE),
                                    );
                                    ui.label(
                                        RichText::new(value)
                                            .size(12.0)
                                            .color(theme::TEXT_PRIMARY),
                                    );
                                });
                            });
                        ui.add_space(4.0);
                    }
                }

                // Co-authored-by trailers
                if !detail.parsed_body.co_authors.is_empty() {
                    ui.add_space(8.0);
                    for co in &detail.parsed_body.co_authors {
                        ui.label(
                            RichText::new(format!("Co-authored-by: {co}"))
                                .monospace()
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                        );
                    }
                }
            });
        });
}

fn render_changed_file_node(
    ui: &mut Ui,
    node: &ChangedFileTreeNode,
    depth: usize,
    selected_file: Option<&str>,
    collapsed_dirs: &HashSet<String>,
    clicked_file: &mut Option<String>,
    toggled_dir: &mut Option<String>,
) {
    let collapsed = collapsed_dirs.contains(&node.path);
    let selected = !node.is_dir && selected_file == Some(node.path.as_str());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());

    let bg = if selected {
        theme::ACCENT_BG
    } else if response.hovered() {
        theme::BG_HOVER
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
            !collapsed,
            theme::TEXT_MUTED,
        );
        let folder = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 18.0, rect.center().y),
            vec2(12.0, 12.0),
        );
        theme::paint_icon(ui.painter(), folder, Icon::Folder, theme::TEXT_SECONDARY);

        let name_x = rect.left() + indent + 29.0;
        let max_w = (rect.right() - name_x - 36.0).max(20.0);
        let font = FontId::proportional(12.0);
        let display = theme::truncate_text_to_width(ui.painter(), &node.name, font.clone(), max_w);
        ui.painter().text(
            egui::pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            display,
            font,
            theme::TEXT_SECONDARY,
        );

        // Directory changed file count badge
        ui.painter().text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{} files", node.file_count),
            FontId::proportional(10.5),
            theme::TEXT_MUTED,
        );
    } else {
        let file_icon = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 14.0, rect.center().y),
            vec2(11.0, 11.0),
        );
        theme::paint_icon(ui.painter(), file_icon, Icon::File, theme::TEXT_MUTED);

        let name_x = rect.left() + indent + 25.0;
        let max_w = (rect.right() - name_x - 28.0).max(20.0);
        let font = FontId::proportional(12.0);
        let display = theme::truncate_text_to_width(ui.painter(), &node.name, font.clone(), max_w);
        ui.painter().text(
            egui::pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            display,
            font,
            if selected {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            },
        );

        if let Some(status) = &node.status {
            let color = match status.chars().next() {
                Some('A') => theme::GREEN,
                Some('D') => theme::RED,
                Some('R') => theme::PURPLE,
                _ => theme::BLUE,
            };
            ui.painter().text(
                egui::pos2(rect.right() - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                status,
                FontId::monospace(11.0),
                color,
            );
        }
    }

    if response.clicked() {
        if node.is_dir {
            *toggled_dir = Some(node.path.clone());
        } else {
            *clicked_file = Some(node.path.clone());
        }
    }

    if node.is_dir && !collapsed {
        for child in &node.children {
            render_changed_file_node(
                ui,
                child,
                depth + 1,
                selected_file,
                collapsed_dirs,
                clicked_file,
                toggled_dir,
            );
        }
    }
}

fn meta_kv(ui: &mut Ui, key: &str, value: &str, mono: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{key}:"))
                .size(11.5)
                .color(theme::TEXT_MUTED),
        );
        let rt = RichText::new(value).size(11.5).color(theme::TEXT_SECONDARY);
        ui.label(if mono { rt.monospace() } else { rt });
    });
}
