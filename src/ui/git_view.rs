use std::collections::HashSet;
use std::path::Path;

use egui::{
    Align, Align2, Area, Color32, ComboBox, CornerRadius, FontId, Frame, Id, Key, Layout, Margin,
    Order, RichText, ScrollArea, Sense, Stroke, TextEdit, TextFormat, Ui, pos2, vec2,
};

use crate::git::{
    ChangedFileTreeNode, DiffLineKind, FileDiffModalState, GitViewTab, ProjectGitCache,
    RefTreeNode, SideBySideRow, diff_hunk_row_indices, inline_diff_spans,
};
use crate::model::{PanelLayout, ThemeMode};
use crate::theme::{self, Icon};

/// Renders compact Git controls inside the single unified top toolbar row.
pub fn render_git_toolbar_controls(
    ui: &mut Ui,
    project_dir: &Path,
    cache: &mut ProjectGitCache,
) {
    let uncommitted_count = cache.local_changes.total_count();

    // Android Studio style Commit / Log view switcher
    Frame::new()
        .fill(theme::bg_inset())
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .stroke(Stroke::new(1.0, theme::border()))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                let changes_label = if uncommitted_count > 0 {
                    format!("Commit ({uncommitted_count})")
                } else {
                    "Commit".to_string()
                };
                if git_subtab_button(
                    ui,
                    &changes_label,
                    cache.view_tab == GitViewTab::Changes,
                    uncommitted_count > 0,
                ) {
                    cache.view_tab = GitViewTab::Changes;
                    cache.start_refresh_local_changes();
                }
                if git_subtab_button(ui, "Log", cache.view_tab == GitViewTab::Log, false) {
                    cache.view_tab = GitViewTab::Log;
                }
            });
        });

    ui.add_space(6.0);

    if cache.view_tab == GitViewTab::Log {
        let current_ref_label = cache
            .selected_ref
            .as_deref()
            .unwrap_or("全部分支")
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
            .unwrap_or("全部分支")
            .to_string();

        let mut ref_changed = false;
        ComboBox::from_id_salt("git-ref-filter")
            .width(130.0)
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
            cache.start_refresh_commits();
        }

        ui.add_space(6.0);

        Frame::new()
            .fill(theme::bg_inset())
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .stroke(Stroke::new(1.0, theme::border()))
            .inner_margin(Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    theme::paint_icon(ui.painter(), icon_rect, Icon::Search, theme::text_muted());
                    let resp = ui.add(
                        TextEdit::singleline(&mut cache.query)
                            .frame(Frame::NONE)
                            .desired_width(150.0)
                            .font(FontId::proportional(11.5))
                            .hint_text(
                                RichText::new("搜索提交/作者/哈希...").color(theme::text_muted()),
                            ),
                    );
                    if resp.changed() {
                        cache.apply_search_filter_async();
                    }
                    if !cache.query.is_empty() && ui.small_button("×").clicked() {
                        cache.query.clear();
                        cache.apply_search_filter_async();
                    }
                });
            });
    } else {
        ui.label(
            RichText::new(format!(
                "Changes {} · Unversioned {}",
                cache.local_changes.tracked.len(),
                cache.local_changes.unversioned.len()
            ))
            .size(11.5)
            .color(theme::text_muted()),
        );
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if theme::toolbar_icon_button(ui, Icon::Refresh, "刷新 Git 状态与历史") {
            cache.start_reload(project_dir);
        }
        if cache.is_loading() {
            ui.add_space(6.0);
            ui.label(
                RichText::new("加载中...")
                    .size(11.0)
                    .color(theme::blue()),
            );
        }
        if let Some(repo) = &cache.repository {
            ui.add_space(6.0);
            let count_text = if cache.view_tab == GitViewTab::Log {
                format!("{} 条", cache.commits.len())
            } else {
                format!("{uncommitted_count} 个未提交")
            };
            ui.label(
                RichText::new(count_text)
                    .size(11.0)
                    .color(theme::text_muted()),
            );
            if !repo.branch.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(&repo.branch)
                        .monospace()
                        .size(11.0)
                        .color(theme::green()),
                )
                .on_hover_text(format!("HEAD: {}", repo.branch));
            }
        }
    });
}

fn git_subtab_button(ui: &mut Ui, label: &str, active: bool, emphasize: bool) -> bool {
    let fill = if active {
        theme::blue_bg()
    } else {
        Color32::TRANSPARENT
    };
    let text_color = if active {
        theme::blue()
    } else if emphasize {
        theme::text_primary()
    } else {
        theme::text_secondary()
    };
    let stroke = if active {
        Stroke::new(1.0, theme::blue().linear_multiply(0.45))
    } else {
        Stroke::NONE
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).strong().color(text_color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(4))
            .min_size(vec2(0.0, 20.0)),
    )
    .clicked()
}

pub fn render_git_view(
    ui: &mut Ui,
    project_dir: &Path,
    cache: &mut ProjectGitCache,
    layout: &mut PanelLayout,
) -> bool {
    let mut layout_changed = false;

    ui.vertical(|ui| {

        if let Some(err) = &cache.error {
            Frame::new()
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("无法读取 Git 仓库：{err}"))
                            .size(13.0)
                            .color(theme::orange()),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("当前目录：{}", project_dir.display()))
                            .monospace()
                            .size(12.0)
                            .color(theme::text_muted()),
                    );
                });
            return;
        }

        if cache.repository.is_none() && cache.loading_repo {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("正在加载 Git 仓库...")
                        .size(13.0)
                        .color(theme::text_muted()),
                );
            });
            return;
        }

        let total_w = ui.available_width();
        let total_h = ui.available_height().max(120.0);
        layout.clamp();

        if cache.view_tab == GitViewTab::Changes {
            if render_local_changes_view(ui, cache, layout, total_w, total_h) {
                layout_changed = true;
            }
            return;
        }

        // 3-column layout with 2 draggable splitters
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

    if cache.diff_modal.is_some() {
        render_diff_modal(ui.ctx(), cache);
    }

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
        cache.start_refresh_commits();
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
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let bg = if selected {
        theme::accent_bg()
    } else if response.hovered() {
        theme::bg_hover()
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
            theme::text_muted(),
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
                theme::green()
            } else if is_tag {
                theme::orange()
            } else {
                theme::text_muted()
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
            theme::text_primary()
        } else if has_children {
            theme::text_muted()
        } else {
            theme::text_secondary()
        },
    );

    response
}

fn render_commit_history_pane(ui: &mut Ui, cache: &mut ProjectGitCache, height: f32) {
    let mut clicked_hash: Option<String> = None;
    let mut jump_to_changes = false;
    let uncommitted_count = cache.local_changes.total_count();

    ScrollArea::vertical()
        .id_salt("git-commit-history-scroll")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(6)).show(ui, |ui| {
                if uncommitted_count > 0 {
                    let width = ui.available_width();
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
                    let bg = if resp.hovered() {
                        theme::blue_bg()
                    } else {
                        theme::bg_inset()
                    };
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(theme::RADIUS_SM),
                        bg,
                    );
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(theme::RADIUS_SM),
                        Stroke::new(1.0, theme::blue().linear_multiply(0.35)),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().circle_filled(
                        pos2(rect.left() + 14.0, rect.center().y),
                        4.0,
                        theme::orange(),
                    );
                    ui.painter().text(
                        pos2(rect.left() + 26.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("未提交的本地变动（{uncommitted_count} 个文件）"),
                        FontId::proportional(12.0),
                        theme::text_primary(),
                    );
                    ui.painter().text(
                        pos2(rect.right() - 10.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        "查看 →",
                        FontId::proportional(11.0),
                        theme::blue(),
                    );
                    if resp.clicked() {
                        jump_to_changes = true;
                    }
                    ui.add_space(4.0);
                }

                if cache.loading_commits && cache.commits.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("正在加载提交记录...")
                                .size(12.5)
                                .color(theme::text_muted()),
                        );
                    });
                }

                for (index, commit) in cache.commits.iter().enumerate() {
                    let selected = cache.selected_commit.as_deref() == Some(commit.hash.as_str());
                    let is_merge = commit.parents.len() > 1;
                    let width = ui.available_width();
                    let row_h = 46.0;
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(width, row_h), Sense::click());

                    if !ui.is_rect_visible(rect) {
                        continue;
                    }

                    let bg = if selected {
                        theme::accent_bg()
                    } else if response.hovered() {
                        theme::bg_hover()
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);

                    // Vertical green rail & node dot
                    let rail_x = rect.left() + 14.0;
                    let rail_color = theme::green().gamma_multiply(0.55);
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
                    let dot_color = if is_merge { theme::purple() } else { theme::green() };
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
                            theme::text_primary()
                        } else if is_merge {
                            theme::text_muted()
                        } else {
                            theme::text_secondary()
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
                        theme::text_muted(),
                    );

                    if response.clicked() {
                        clicked_hash = Some(commit.hash.clone());
                    }
                }
            });
        });

    if jump_to_changes {
        cache.view_tab = GitViewTab::Changes;
        cache.start_refresh_local_changes();
    } else if let Some(hash) = clicked_hash {
        cache.start_select_commit(&hash);
    }
}

fn render_commit_detail_pane(ui: &mut Ui, cache: &mut ProjectGitCache, total_h: f32) {
    let Some(detail) = cache.detail.as_ref() else {
        let msg = if cache.loading_detail || cache.loading_commits {
            "正在加载提交详情..."
        } else {
            "选择一条提交查看变更文件与详情"
        };
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new(msg)
                    .size(13.0)
                    .color(theme::text_muted()),
            );
        });
        return;
    };

    let max_top = (total_h - 160.0).max(80.0);
    let min_top = 160.0_f32.min(max_top);
    let top_h = (total_h * 0.48).clamp(min_top, max_top);
    let bottom_h = (total_h - top_h - 2.0).max(120.0);

    // Top half: Vertically indented Changed File Tree + File Diff
    let mut clicked_file: Option<String> = None;
    let mut double_clicked_file: Option<String> = None;
    let mut toggled_dir: Option<String> = None;

    ScrollArea::vertical()
        .id_salt("git-changed-files-scroll")
        .max_height(top_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("变更文件（{}）", detail.files.len()))
                            .size(12.0)
                            .strong()
                            .color(theme::text_secondary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("双击文件展开对比")
                                .size(11.0)
                                .color(theme::text_muted()),
                        );
                    });
                });
                ui.add_space(6.0);

                for node in &detail.file_tree {
                    render_changed_file_node(
                        ui,
                        node,
                        0,
                        cache.selected_file.as_deref(),
                        &cache.collapsed_file_dirs,
                        &mut clicked_file,
                        &mut double_clicked_file,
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
                        .color(theme::text_muted()),
                    );
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(theme::bg_code_block())
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .stroke(Stroke::new(1.0, theme::border()))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            const MAX_DIFF_LINES: usize = 200;
                            let mut total_lines = 0usize;
                            for line in cache.diff.lines() {
                                total_lines += 1;
                                if total_lines > MAX_DIFF_LINES {
                                    continue;
                                }
                                let color = if line.starts_with('+') && !line.starts_with("+++") {
                                    theme::green()
                                } else if line.starts_with('-') && !line.starts_with("---") {
                                    theme::red()
                                } else if line.starts_with("@@") {
                                    theme::blue()
                                } else {
                                    theme::text_secondary()
                                };
                                ui.label(
                                    RichText::new(line)
                                        .monospace()
                                        .size(11.5)
                                        .color(color),
                                );
                            }
                            if total_lines > MAX_DIFF_LINES {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "… Diff 已截断，仅显示前 {MAX_DIFF_LINES} / {total_lines} 行"
                                    ))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                                );
                            }
                        });
                }
            });
        });

    // Divider between top changed files & bottom commit metadata
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::border()),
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
                        .color(theme::text_primary()),
                );
                ui.add_space(6.0);

                // Ref / branch tags
                if !detail.commit.refs.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for tag in &detail.commit.refs {
                            Frame::new()
                                .fill(theme::blue_bg())
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(7, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(tag)
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::blue()),
                                    );
                                });
                        }
                    });
                    ui.add_space(8.0);
                }

                // Commit metadata grid (hash / author / email / date)
                Frame::new()
                    .fill(theme::bg_inset())
                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                    .stroke(Stroke::new(1.0, theme::border()))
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
                            .color(theme::text_secondary()),
                    );
                }

                // Structured [Key]:{Value} blocks
                if !detail.parsed_body.structured_fields.is_empty() {
                    ui.add_space(10.0);
                    for (key, value) in &detail.parsed_body.structured_fields {
                        Frame::new()
                            .fill(theme::bg_surface())
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .stroke(Stroke::new(1.0, theme::border()))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("[{key}]"))
                                            .monospace()
                                            .size(11.5)
                                            .strong()
                                            .color(theme::blue()),
                                    );
                                    ui.label(
                                        RichText::new(value)
                                            .size(12.0)
                                            .color(theme::text_primary()),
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
                                .color(theme::text_muted()),
                        );
                    }
                }
            });
        });

    if let Some(dir) = toggled_dir
        && !cache.collapsed_file_dirs.remove(&dir)
    {
        cache.collapsed_file_dirs.insert(dir);
    }
    if let Some(file) = double_clicked_file {
        cache.start_open_diff_modal(&file, true);
    } else if let Some(file) = clicked_file {
        cache.start_select_file(&file);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_changed_file_node(
    ui: &mut Ui,
    node: &ChangedFileTreeNode,
    depth: usize,
    selected_file: Option<&str>,
    collapsed_dirs: &HashSet<String>,
    clicked_file: &mut Option<String>,
    double_clicked_file: &mut Option<String>,
    toggled_dir: &mut Option<String>,
) {
    let collapsed = collapsed_dirs.contains(&node.path);
    let selected = !node.is_dir && selected_file == Some(node.path.as_str());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());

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
            !collapsed,
            theme::text_muted(),
        );
        let folder = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 18.0, rect.center().y),
            vec2(12.0, 12.0),
        );
        theme::paint_icon(ui.painter(), folder, Icon::Folder, theme::text_secondary());

        let name_x = rect.left() + indent + 29.0;
        let max_w = (rect.right() - name_x - 36.0).max(20.0);
        let font = FontId::proportional(12.0);
        let display = theme::truncate_text_to_width(ui.painter(), &node.name, font.clone(), max_w);
        ui.painter().text(
            egui::pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            display,
            font,
            theme::text_secondary(),
        );

        // Directory changed file count badge
        ui.painter().text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{} files", node.file_count),
            FontId::proportional(10.5),
            theme::text_muted(),
        );
    } else {
        let file_icon = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 14.0, rect.center().y),
            vec2(11.0, 11.0),
        );
        theme::paint_icon(ui.painter(), file_icon, Icon::File, theme::text_muted());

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
                theme::text_primary()
            } else {
                theme::text_secondary()
            },
        );

        if let Some(status) = &node.status {
            let color = match status.chars().next() {
                Some('A') => theme::green(),
                Some('D') => theme::red(),
                Some('R') => theme::purple(),
                _ => theme::blue(),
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

    if response.double_clicked() {
        if node.is_dir {
            *toggled_dir = Some(node.path.clone());
        } else {
            *double_clicked_file = Some(node.path.clone());
        }
    } else if response.clicked() {
        if node.is_dir {
            *toggled_dir = Some(node.path.clone());
        } else {
            *clicked_file = Some(node.path.clone());
        }
    }

    if !node.is_dir {
        response.on_hover_text("单击查看简要 Diff，双击打开左右文本对比");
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
                double_clicked_file,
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
                .color(theme::text_muted()),
        );
        let rt = RichText::new(value).size(11.5).color(theme::text_secondary());
        ui.label(if mono { rt.monospace() } else { rt });
    });
}

struct DiffPalette {
    added_bg: Color32,
    added_gutter: Color32,
    removed_bg: Color32,
    removed_gutter: Color32,
    modified_left_bg: Color32,
    modified_left_inline: Color32,
    modified_left_gutter: Color32,
    modified_right_bg: Color32,
    modified_right_inline: Color32,
    modified_right_gutter: Color32,
    empty_bg: Color32,
    hunk_bg: Color32,
    gutter_bg: Color32,
    gutter_text: Color32,
    code_bg: Color32,
    code_text: Color32,
    divider: Color32,
}

impl DiffPalette {
    fn current() -> Self {
        match theme::current_mode() {
            ThemeMode::Light => Self {
                added_bg: Color32::from_rgb(0xE6, 0xF6, 0xE6),
                added_gutter: Color32::from_rgb(0xD2, 0xEE, 0xD2),
                removed_bg: Color32::from_rgb(0xFD, 0xEC, 0xEC),
                removed_gutter: Color32::from_rgb(0xF8, 0xD7, 0xD7),
                modified_left_bg: Color32::from_rgb(0xFD, 0xEE, 0xEE),
                modified_left_inline: Color32::from_rgb(0xF6, 0xBD, 0xBD),
                modified_left_gutter: Color32::from_rgb(0xF8, 0xDA, 0xDA),
                modified_right_bg: Color32::from_rgb(0xE8, 0xF3, 0xFF),
                modified_right_inline: Color32::from_rgb(0xB8, 0xDA, 0xFF),
                modified_right_gutter: Color32::from_rgb(0xD4, 0xE8, 0xFF),
                empty_bg: Color32::from_rgb(0xEE, 0xEF, 0xF4),
                hunk_bg: Color32::from_rgb(0xE7, 0xEE, 0xFA),
                gutter_bg: Color32::from_rgb(0xF1, 0xF2, 0xF6),
                gutter_text: Color32::from_rgb(0x76, 0x7A, 0x85),
                code_bg: theme::bg_terminal(),
                code_text: theme::text_primary(),
                divider: theme::border(),
            },
            ThemeMode::Dark => Self {
                added_bg: Color32::from_rgb(0x1C, 0x33, 0x24),
                added_gutter: Color32::from_rgb(0x23, 0x41, 0x2D),
                removed_bg: Color32::from_rgb(0x3A, 0x20, 0x23),
                removed_gutter: Color32::from_rgb(0x4A, 0x27, 0x2B),
                modified_left_bg: Color32::from_rgb(0x39, 0x21, 0x24),
                modified_left_inline: Color32::from_rgb(0x6E, 0x2E, 0x35),
                modified_left_gutter: Color32::from_rgb(0x49, 0x28, 0x2C),
                modified_right_bg: Color32::from_rgb(0x1B, 0x2E, 0x44),
                modified_right_inline: Color32::from_rgb(0x29, 0x4E, 0x78),
                modified_right_gutter: Color32::from_rgb(0x22, 0x3A, 0x56),
                empty_bg: Color32::from_rgb(0x17, 0x1A, 0x21),
                hunk_bg: Color32::from_rgb(0x1F, 0x29, 0x3B),
                gutter_bg: Color32::from_rgb(0x15, 0x18, 0x1E),
                gutter_text: Color32::from_rgb(0x6E, 0x76, 0x85),
                code_bg: theme::bg_terminal(),
                code_text: theme::text_primary(),
                divider: theme::border(),
            },
        }
    }
}

fn render_diff_modal(ctx: &egui::Context, cache: &mut ProjectGitCache) {
    let mut close_modal = ctx.input(|i| i.key_pressed(Key::Escape));
    let mut switch_file: Option<(String, bool)> = None;

    let screen_rect = ctx.content_rect();

    // Dimmed backdrop (click outside modal closes it)
    Area::new(Id::unique("git-diff-modal-backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen_rect.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_response(screen_rect.size(), Sense::click());
            ui.painter()
                .rect_filled(screen_rect, CornerRadius::ZERO, theme::modal_backdrop());
            if resp.clicked() {
                close_modal = true;
            }
        });

    let modal_w = (screen_rect.width() * 0.92).clamp(640.0, 1600.0);
    let modal_h = (screen_rect.height() * 0.88).clamp(420.0, 1100.0);
    let modal_pos = pos2(
        screen_rect.center().x - modal_w * 0.5,
        screen_rect.center().y - modal_h * 0.5,
    );

    let Some(modal_is_wt) = cache.diff_modal.as_ref().map(|m| m.is_working_tree) else {
        return;
    };

    let file_list: Vec<String> = if modal_is_wt {
        cache.local_changes.all_paths()
    } else {
        cache
            .detail
            .as_ref()
            .map(|d| d.files.iter().map(|f| f.path.clone()).collect())
            .unwrap_or_default()
    };

    if cache.diff_split_ratio <= 0.0 {
        cache.diff_split_ratio = 0.5;
    }
    let mut split_ratio = cache.diff_split_ratio.clamp(0.15, 0.85);

    let Some(modal) = cache.diff_modal.as_ref() else {
        return;
    };

    let current_idx = file_list.iter().position(|p| p == &modal.file_path);
    let prev_file = current_idx
        .and_then(|idx| idx.checked_sub(1))
        .and_then(|idx| file_list.get(idx))
        .cloned();
    let next_file = current_idx
        .and_then(|idx| file_list.get(idx + 1))
        .cloned();

    let is_light = theme::current_mode() == ThemeMode::Light;
    Area::new(Id::unique("git-diff-modal-dialog"))
        .order(Order::Foreground)
        .fixed_pos(modal_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::bg_modal())
                .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                .stroke(Stroke::new(1.0, theme::border_strong()))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(if is_light { 38 } else { 140 }),
                })
                .show(ui, |ui| {
                    ui.set_width(modal_w);
                    ui.set_height(modal_h);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                    let hunk_rows = diff_hunk_row_indices(&modal.rows);
                    let mut hunk_cursor = cache.diff_hunk_cursor;
                    let mut scroll_to_row = cache.pending_diff_scroll_row.take();
                    render_diff_modal_header(
                        ui,
                        modal,
                        current_idx,
                        file_list.len(),
                        prev_file.as_deref(),
                        next_file.as_deref(),
                        &hunk_rows,
                        &mut hunk_cursor,
                        &mut scroll_to_row,
                        &mut switch_file,
                        &mut close_modal,
                    );
                    cache.diff_hunk_cursor = hunk_cursor;

                    // Header / body divider
                    ui.painter().hline(
                        ui.available_rect_before_wrap().x_range(),
                        ui.cursor().top(),
                        Stroke::new(1.0, theme::border()),
                    );

                    let body_h = (modal_h - 86.0).max(120.0);
                    render_side_by_side_diff_panes(
                        ui,
                        modal,
                        modal_w,
                        body_h,
                        &mut split_ratio,
                        "git-diff-modal-center-splitter",
                        scroll_to_row,
                    );
                });
        });

    cache.diff_split_ratio = split_ratio;

    if close_modal {
        cache.diff_modal = None;
    } else if let Some((path, full_ctx)) = switch_file {
        if modal_is_wt {
            cache.start_open_local_diff_modal(&path, full_ctx);
        } else {
            cache.start_open_diff_modal(&path, full_ctx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_diff_modal_header(
    ui: &mut Ui,
    modal: &FileDiffModalState,
    current_idx: Option<usize>,
    total_files: usize,
    prev_file: Option<&str>,
    next_file: Option<&str>,
    hunk_rows: &[usize],
    hunk_cursor: &mut usize,
    scroll_to_row: &mut Option<usize>,
    switch_file: &mut Option<(String, bool)>,
    close_modal: &mut bool,
) {
    Frame::new()
        .fill(theme::bg_elevated())
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);

                // Status badge (M / A / D / R)
                let (status_color, status_bg) = match modal.status.chars().next() {
                    Some('A') => (theme::green(), theme::green_bg()),
                    Some('D') => (theme::red(), theme::red_bg()),
                    Some('R') => (theme::purple(), theme::accent_bg()),
                    _ => (theme::blue(), theme::blue_bg()),
                };
                Frame::new()
                    .fill(status_bg)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&modal.status)
                                .monospace()
                                .size(11.5)
                                .strong()
                                .color(status_color),
                        );
                    });

                // File path
                ui.label(
                    RichText::new(&modal.file_path)
                        .monospace()
                        .size(13.0)
                        .strong()
                        .color(theme::text_primary()),
                );

                // +added / -removed stats
                if modal.added_count > 0 {
                    ui.label(
                        RichText::new(format!("+{}", modal.added_count))
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(theme::green()),
                    );
                }
                if modal.removed_count > 0 {
                    ui.label(
                        RichText::new(format!("-{}", modal.removed_count))
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(theme::red()),
                    );
                }

                // Right-aligned controls
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

                    let close_btn = ui.add(
                        egui::Button::new(
                            RichText::new("关闭 (Esc)")
                                .size(12.0)
                                .color(theme::text_primary()),
                        )
                        .fill(theme::bg_surface())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                    );
                    if close_btn.clicked() {
                        *close_modal = true;
                    }

                    if !hunk_rows.is_empty() {
                        if *hunk_cursor >= hunk_rows.len() {
                            *hunk_cursor = 0;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("↓").size(12.0))
                                    .fill(theme::bg_surface())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                            )
                            .on_hover_text("下一处差异块")
                            .clicked()
                        {
                            *hunk_cursor = (*hunk_cursor + 1) % hunk_rows.len();
                            *scroll_to_row = Some(hunk_rows[*hunk_cursor]);
                        }
                        ui.label(
                            RichText::new(format!("{}/{} 处", *hunk_cursor + 1, hunk_rows.len()))
                                .size(11.0)
                                .monospace()
                                .color(theme::text_muted()),
                        );
                        if ui
                            .add(
                                egui::Button::new(RichText::new("↑").size(12.0))
                                    .fill(theme::bg_surface())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                            )
                            .on_hover_text("上一处差异块")
                            .clicked()
                        {
                            *hunk_cursor = if *hunk_cursor == 0 {
                                hunk_rows.len() - 1
                            } else {
                                *hunk_cursor - 1
                            };
                            *scroll_to_row = Some(hunk_rows[*hunk_cursor]);
                        }
                    }

                    let toggle_label = if modal.full_context {
                        "仅看改动 (±5行)"
                    } else {
                        "展开完整文件"
                    };
                    let toggle_btn = ui.add(
                        egui::Button::new(
                            RichText::new(toggle_label)
                                .size(12.0)
                                .color(theme::text_primary()),
                        )
                        .fill(theme::bg_surface())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                    );
                    if toggle_btn.clicked() {
                        *switch_file = Some((modal.file_path.clone(), !modal.full_context));
                    }

                    if total_files > 1 {
                        let next_btn = ui.add_enabled(
                            next_file.is_some(),
                            egui::Button::new(
                                RichText::new("下一个 →")
                                    .size(12.0)
                                    .color(theme::text_primary()),
                            )
                            .fill(theme::bg_surface())
                            .stroke(Stroke::new(1.0, theme::border()))
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                        );
                        if next_btn.clicked()
                            && let Some(next) = next_file
                        {
                            *switch_file = Some((next.to_string(), modal.full_context));
                        }

                        if let Some(idx) = current_idx {
                            ui.label(
                                RichText::new(format!("{}/{}", idx + 1, total_files))
                                    .monospace()
                                    .size(11.5)
                                    .color(theme::text_muted()),
                            );
                        }

                        let prev_btn = ui.add_enabled(
                            prev_file.is_some(),
                            egui::Button::new(
                                RichText::new("← 上一个")
                                    .size(12.0)
                                    .color(theme::text_primary()),
                            )
                            .fill(theme::bg_surface())
                            .stroke(Stroke::new(1.0, theme::border()))
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                        );
                        if prev_btn.clicked()
                            && let Some(prev) = prev_file
                        {
                            *switch_file = Some((prev.to_string(), modal.full_context));
                        }
                    }
                });
            });
        });
}

fn render_side_by_side_diff_panes(
    ui: &mut Ui,
    modal: &FileDiffModalState,
    total_w: f32,
    body_h: f32,
    split_ratio: &mut f32,
    splitter_id: &str,
    scroll_to_row: Option<usize>,
) {
    let ratio = split_ratio.clamp(0.15, 0.85);
    let top_y = ui.cursor().top();
    let left_x = ui.cursor().left();

    render_diff_modal_columns_bar(ui, modal, total_w, ratio);

    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::border()),
    );

    render_diff_modal_body(ui, modal, total_w, body_h, ratio, scroll_to_row);

    // Full-height interactive center drag handle (10px hit target centered on the divider)
    let bottom_y = (top_y + 27.0 + body_h).max(ui.cursor().top());
    let mid_x = left_x + (total_w * ratio).floor();
    let hit_rect = egui::Rect::from_min_max(
        pos2(mid_x - 5.0, top_y),
        pos2(mid_x + 5.0, bottom_y),
    );
    let resp = ui.interact(
        hit_rect,
        ui.scope_id().with(splitter_id),
        Sense::click_and_drag(),
    );
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        ui.painter().vline(
            mid_x,
            top_y..=bottom_y,
            Stroke::new(2.0, theme::accent()),
        );
    }
    if resp.double_clicked() {
        *split_ratio = 0.5;
    } else if resp.dragged() && total_w > 1.0 {
        if let Some(pointer) = resp.interact_pointer_pos() {
            *split_ratio = ((pointer.x - left_x) / total_w).clamp(0.15, 0.85);
        } else {
            let delta = resp.drag_delta().x / total_w;
            *split_ratio = (ratio + delta).clamp(0.15, 0.85);
        }
    }
    resp.on_hover_text("拖拽调整左右对比宽度，双击恢复 50/50");
}

fn render_diff_modal_columns_bar(
    ui: &mut Ui,
    modal: &FileDiffModalState,
    modal_w: f32,
    split_ratio: f32,
) {
    let left_w = (modal_w * split_ratio).floor();
    let bar_h = 26.0;
    let (rect, _) = ui.allocate_exact_size(vec2(modal_w, bar_h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, theme::bg_inset());

    let (left_label, right_label) = if modal.is_working_tree {
        if modal.status == "U" {
            (
                "未跟踪新文件 · 空".to_string(),
                "工作区 · Unversioned".to_string(),
            )
        } else {
            (
                "修改前 · HEAD (版本库)".to_string(),
                "修改后 · Working Tree (未提交)".to_string(),
            )
        }
    } else {
        let parent_short = modal
            .parent_hash
            .as_deref()
            .map(|h| &h[..h.len().min(7)])
            .unwrap_or("空文件");
        let commit_short = &modal.commit_hash[..modal.commit_hash.len().min(7)];
        (
            format!("修改前 · Parent ({parent_short})"),
            format!("修改后 · Commit ({commit_short})"),
        )
    };

    let mid_x = rect.left() + left_w;
    let left_clip = egui::Rect::from_min_max(rect.min, pos2(mid_x - 4.0, rect.max.y));
    painter.with_clip_rect(left_clip).text(
        pos2(rect.left() + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        left_label,
        FontId::proportional(11.5),
        theme::text_secondary(),
    );

    painter.vline(
        mid_x,
        rect.y_range(),
        Stroke::new(1.0, theme::border()),
    );

    let right_clip = egui::Rect::from_min_max(pos2(mid_x + 4.0, rect.min.y), rect.max);
    painter.with_clip_rect(right_clip).text(
        pos2(mid_x + 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        right_label,
        FontId::proportional(11.5),
        theme::text_secondary(),
    );
}

fn render_diff_modal_body(
    ui: &mut Ui,
    modal: &FileDiffModalState,
    modal_w: f32,
    body_h: f32,
    split_ratio: f32,
    scroll_to_row: Option<usize>,
) {
    if let Some(err) = &modal.error {
        ui.allocate_ui_with_layout(
            vec2(modal_w, body_h),
            Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| {
                ui.label(RichText::new(format!("加载 Diff 失败：{err}")).color(theme::red()));
            },
        );
        return;
    }

    if modal.is_binary {
        ui.allocate_ui_with_layout(
            vec2(modal_w, body_h),
            Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| {
                ui.label(
                    RichText::new("该文件为二进制文件，不支持文本左右对比")
                        .size(13.0)
                        .color(theme::text_muted()),
                );
            },
        );
        return;
    }

    if modal.rows.is_empty() {
        ui.allocate_ui_with_layout(
            vec2(modal_w, body_h),
            Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| {
                ui.label(
                    RichText::new("无文本内容改动（可能仅变更了文件权限或重命名）")
                        .size(13.0)
                        .color(theme::text_muted()),
                );
            },
        );
        return;
    }

    let palette = DiffPalette::current();
    let row_h = 20.0;
    let font = FontId::monospace(12.0);
    let gutter_font = FontId::monospace(11.0);

    let left_col_w = (modal_w * split_ratio).floor();

    let mut scroll = ScrollArea::vertical()
        .id_salt(("git-side-by-side-diff", &modal.commit_hash, &modal.file_path, modal.full_context))
        .max_height(body_h)
        .auto_shrink([false, false]);
    if let Some(target_row) = scroll_to_row {
        scroll = scroll.vertical_scroll_offset(target_row.saturating_sub(2) as f32 * row_h);
    }
    scroll.show_rows(ui, row_h, modal.rows.len(), |ui, row_range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let avail_w = ui.available_width();
            for row_idx in row_range {
                let row = &modal.rows[row_idx];
                paint_side_by_side_row(
                    ui,
                    row,
                    avail_w,
                    row_h,
                    left_col_w,
                    &palette,
                    &font,
                    &gutter_font,
                );
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_side_by_side_row(
    ui: &mut Ui,
    row: &SideBySideRow,
    total_w: f32,
    row_h: f32,
    left_col_w: f32,
    palette: &DiffPalette,
    font: &FontId,
    gutter_font: &FontId,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, row_h), Sense::hover());
    let painter = ui.painter();

    if row.kind == DiffLineKind::HunkHeader {
        painter.rect_filled(rect, CornerRadius::ZERO, palette.hunk_bg);
        painter.text(
            pos2(rect.left() + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            &row.left_text,
            gutter_font.clone(),
            theme::blue(),
        );
        return;
    }

    let left_w = left_col_w.clamp(60.0, (total_w - 60.0).max(60.0));
    let gutter_w = 46.0;
    let mid_x = rect.left() + left_w;

    let left_gutter_rect = egui::Rect::from_min_max(
        rect.min,
        pos2(rect.left() + gutter_w, rect.max.y),
    );
    let left_code_rect = egui::Rect::from_min_max(
        pos2(rect.left() + gutter_w, rect.min.y),
        pos2(mid_x, rect.max.y),
    );
    let right_gutter_rect = egui::Rect::from_min_max(
        pos2(mid_x + 1.0, rect.min.y),
        pos2(mid_x + 1.0 + gutter_w, rect.max.y),
    );
    let right_code_rect = egui::Rect::from_min_max(
        pos2(mid_x + 1.0 + gutter_w, rect.min.y),
        rect.max,
    );

    let (left_g_bg, left_c_bg, right_g_bg, right_c_bg) = match row.kind {
        DiffLineKind::Context => (
            palette.gutter_bg,
            palette.code_bg,
            palette.gutter_bg,
            palette.code_bg,
        ),
        DiffLineKind::Added => (
            palette.empty_bg,
            palette.empty_bg,
            palette.added_gutter,
            palette.added_bg,
        ),
        DiffLineKind::Removed => (
            palette.removed_gutter,
            palette.removed_bg,
            palette.empty_bg,
            palette.empty_bg,
        ),
        DiffLineKind::Modified => (
            palette.modified_left_gutter,
            palette.modified_left_bg,
            palette.modified_right_gutter,
            palette.modified_right_bg,
        ),
        DiffLineKind::HunkHeader => unreachable!(),
    };

    painter.rect_filled(left_gutter_rect, CornerRadius::ZERO, left_g_bg);
    painter.rect_filled(left_code_rect, CornerRadius::ZERO, left_c_bg);
    painter.rect_filled(right_gutter_rect, CornerRadius::ZERO, right_g_bg);
    painter.rect_filled(right_code_rect, CornerRadius::ZERO, right_c_bg);

    // Center divider & gutter borders
    painter.vline(mid_x, rect.y_range(), Stroke::new(1.0, palette.divider));
    painter.vline(
        left_gutter_rect.right(),
        rect.y_range(),
        Stroke::new(1.0, palette.divider.linear_multiply(0.6)),
    );
    painter.vline(
        right_gutter_rect.right(),
        rect.y_range(),
        Stroke::new(1.0, palette.divider.linear_multiply(0.6)),
    );

    // Line numbers
    if let Some(num) = row.left_num {
        painter.text(
            pos2(left_gutter_rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            num.to_string(),
            gutter_font.clone(),
            palette.gutter_text,
        );
    }
    if let Some(num) = row.right_num {
        painter.text(
            pos2(right_gutter_rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            num.to_string(),
            gutter_font.clone(),
            palette.gutter_text,
        );
    }

    // Inline character-level diff highlight on Modified rows
    let (left_hi, right_hi) = if row.kind == DiffLineKind::Modified {
        let (l, r) = inline_diff_spans(&row.left_text, &row.right_text);
        (
            Some((l, palette.modified_left_inline)),
            Some((r, palette.modified_right_inline)),
        )
    } else {
        (None, None)
    };

    paint_diff_code_cell(
        ui,
        left_code_rect,
        &row.left_text,
        left_hi,
        font,
        palette.code_text,
    );
    paint_diff_code_cell(
        ui,
        right_code_rect,
        &row.right_text,
        right_hi,
        font,
        palette.code_text,
    );
}

fn paint_diff_code_cell(
    ui: &Ui,
    cell_rect: egui::Rect,
    text: &str,
    highlight: Option<((usize, usize), Color32)>,
    font: &FontId,
    text_color: Color32,
) {
    if text.is_empty() {
        return;
    }

    let mut job = egui::text::LayoutJob::default();
    let normal_fmt = TextFormat::simple(font.clone(), text_color);

    if let Some(((start, end), hi_bg)) = highlight
        && start < end
        && end <= text.len()
        && text.is_char_boundary(start)
        && text.is_char_boundary(end)
    {
        if start > 0 {
            job.append(&text[..start], 0.0, normal_fmt.clone());
        }
        let mut hi_fmt = normal_fmt.clone();
        hi_fmt.background = hi_bg;
        job.append(&text[start..end], 0.0, hi_fmt);
        if end < text.len() {
            job.append(&text[end..], 0.0, normal_fmt);
        }
    } else {
        job.append(text, 0.0, normal_fmt);
    }

    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let text_pos = pos2(
        cell_rect.left() + 8.0,
        cell_rect.center().y - galley.size().y * 0.5,
    );
    ui.painter()
        .with_clip_rect(cell_rect)
        .galley(text_pos, galley, text_color);
}

fn render_local_changes_view(
    ui: &mut Ui,
    cache: &mut ProjectGitCache,
    layout: &mut PanelLayout,
    total_w: f32,
    total_h: f32,
) -> bool {
    let mut layout_changed = false;
    let left_w = layout
        .git_commits_width
        .clamp(240.0, (total_w * 0.45).max(260.0));
    let right_w = (total_w - left_w - 8.0).max(260.0);

    let mut clicked_file: Option<String> = None;
    let mut double_clicked_file: Option<String> = None;
    let mut toggled_dir: Option<String> = None;
    let mut toggle_full_ctx: Option<(String, bool)> = None;
    let mut open_fullscreen: Option<(String, bool)> = None;
    let mut stage_path: Option<String> = None;
    let mut unstage_path: Option<String> = None;
    let mut ask_discard: Option<(String, bool)> = None;
    let mut do_stage_all = false;
    let mut do_commit = false;
    if cache.diff_split_ratio <= 0.0 {
        cache.diff_split_ratio = 0.5;
    }
    let mut split_ratio = cache.diff_split_ratio.clamp(0.15, 0.85);
    let commit_panel_h = 132.0_f32;
    let tree_scroll_h = (total_h - commit_panel_h).max(100.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        // Left column: Android Studio style Changes + Unversioned Files tree + Commit box
        ui.allocate_ui_with_layout(
            vec2(left_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                ScrollArea::vertical()
                    .id_salt("git-local-changes-tree-scroll")
                    .max_height(tree_scroll_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new().inner_margin(Margin::same(10)).show(ui, |ui| {
                            if cache.local_changes.total_count() == 0 {
                                let msg = if cache.loading_local_changes {
                                    "正在扫描本地变动..."
                                } else {
                                    "工作区干净，暂无未提交的文件变动"
                                };
                                ui.add_space(24.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(msg)
                                            .size(13.0)
                                            .color(theme::text_muted()),
                                    );
                                });
                                return;
                            }

                            // Section 1: Changes (tracked modified/added/deleted)
                            let changes_key = "__section:changes".to_string();
                            let changes_collapsed =
                                cache.collapsed_local_dirs.contains(&changes_key);
                            if render_local_section_header(
                                ui,
                                "Changes",
                                cache.local_changes.tracked.len(),
                                !changes_collapsed,
                                true,
                            ) {
                                toggled_dir = Some(changes_key);
                            }

                            if !changes_collapsed {
                                if cache.local_changes.tracked_tree.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(22.0);
                                        ui.label(
                                            RichText::new("无已跟踪文件改动")
                                                .size(11.5)
                                                .color(theme::text_muted()),
                                        );
                                    });
                                } else {
                                    for node in &cache.local_changes.tracked_tree {
                                        render_local_file_node(
                                            ui,
                                            node,
                                            1,
                                            "tracked:",
                                            false,
                                            cache.selected_local_file.as_deref(),
                                            &cache.collapsed_local_dirs,
                                            &mut clicked_file,
                                            &mut double_clicked_file,
                                            &mut toggled_dir,
                                        );
                                    }
                                }
                            }

                            ui.add_space(8.0);

                            // Section 2: Unversioned Files (untracked)
                            if !cache.local_changes.unversioned.is_empty() {
                                let unv_key = "__section:unversioned".to_string();
                                let unv_collapsed = cache.collapsed_local_dirs.contains(&unv_key);
                                if render_local_section_header(
                                    ui,
                                    "Unversioned Files",
                                    cache.local_changes.unversioned.len(),
                                    !unv_collapsed,
                                    false,
                                ) {
                                    toggled_dir = Some(unv_key);
                                }

                                if !unv_collapsed {
                                    for node in &cache.local_changes.unversioned_tree {
                                        render_local_file_node(
                                            ui,
                                            node,
                                            1,
                                            "unversioned:",
                                            true,
                                            cache.selected_local_file.as_deref(),
                                            &cache.collapsed_local_dirs,
                                            &mut clicked_file,
                                            &mut double_clicked_file,
                                            &mut toggled_dir,
                                        );
                                    }
                                }
                            }
                        });
                    });

                // Bottom Commit panel
                ui.painter().hline(
                    ui.available_rect_before_wrap().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0, theme::border()),
                );
                Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_min_width((left_w - 20.0).max(160.0));
                        ui.add(
                            TextEdit::multiline(&mut cache.commit_message)
                                .hint_text("输入 Commit 提交信息...")
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(12.0)),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if let Some(status) = &cache.action_status {
                                ui.label(
                                    RichText::new(status)
                                        .size(11.0)
                                        .color(theme::green()),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let can_commit = !cache.action_in_flight
                                    && !cache.commit_message.trim().is_empty();
                                if ui
                                    .add_enabled(
                                        can_commit,
                                        egui::Button::new(
                                            RichText::new("Commit")
                                                .size(11.5)
                                                .color(Color32::WHITE),
                                        )
                                        .fill(theme::accent())
                                        .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                    )
                                    .clicked()
                                {
                                    do_commit = true;
                                }
                                if ui
                                    .add_enabled(
                                        !cache.action_in_flight
                                            && cache.local_changes.total_count() > 0,
                                        egui::Button::new(
                                            RichText::new("Stage 全部")
                                                .size(11.5)
                                                .color(theme::text_primary()),
                                        )
                                        .fill(theme::bg_inset())
                                        .stroke(Stroke::new(1.0, theme::border()))
                                        .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                    )
                                    .clicked()
                                {
                                    do_stage_all = true;
                                }
                            });
                        });
                    });
            },
        );

        // Draggable splitter
        if theme::vertical_splitter(
            ui,
            "git-local-changes-splitter",
            &mut layout.git_commits_width,
            240.0,
            600.0,
        ) {
            layout_changed = true;
        }

        // Right column: Live Side-by-Side Diff preview
        ui.allocate_ui_with_layout(
            vec2(right_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if let Some(preview) = &cache.local_diff_preview {
                    // Compact preview header bar
                    Frame::new()
                        .fill(theme::bg_elevated())
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(right_w);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                                let (status_color, status_bg) =
                                    local_status_colors(&preview.status);
                                Frame::new()
                                    .fill(status_bg)
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(&preview.status)
                                                .monospace()
                                                .size(11.0)
                                                .strong()
                                                .color(status_color),
                                        );
                                    });
                                ui.label(
                                    RichText::new(&preview.file_path)
                                        .monospace()
                                        .size(12.5)
                                        .strong()
                                        .color(theme::text_primary()),
                                );
                                if preview.added_count > 0 {
                                    ui.label(
                                        RichText::new(format!("+{}", preview.added_count))
                                            .monospace()
                                            .size(11.5)
                                            .strong()
                                            .color(theme::green()),
                                    );
                                }
                                if preview.removed_count > 0 {
                                    ui.label(
                                        RichText::new(format!("-{}", preview.removed_count))
                                            .monospace()
                                            .size(11.5)
                                            .strong()
                                            .color(theme::red()),
                                    );
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                                    let fs_btn = ui.add(
                                        egui::Button::new(
                                            RichText::new("全屏对比")
                                                .size(11.5)
                                                .color(theme::text_primary()),
                                        )
                                        .fill(theme::bg_surface())
                                        .stroke(Stroke::new(1.0, theme::border()))
                                        .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                    );
                                    if fs_btn.clicked() {
                                        open_fullscreen =
                                            Some((preview.file_path.clone(), preview.full_context));
                                    }

                                    let is_unv = preview.status == "U";
                                    if ui
                                        .add_enabled(
                                            !cache.action_in_flight,
                                            egui::Button::new(
                                                RichText::new("Discard")
                                                    .size(11.5)
                                                    .color(theme::red()),
                                            )
                                            .fill(theme::red_bg())
                                            .stroke(Stroke::new(1.0, theme::red().gamma_multiply(0.4)))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                        )
                                        .on_hover_text("丢弃该文件的本地修改（需二次确认）")
                                        .clicked()
                                    {
                                        ask_discard = Some((preview.file_path.clone(), is_unv));
                                    }

                                    if !is_unv
                                        && ui
                                            .add_enabled(
                                                !cache.action_in_flight,
                                                egui::Button::new(
                                                    RichText::new("Unstage")
                                                        .size(11.5)
                                                        .color(theme::text_primary()),
                                                )
                                                .fill(theme::bg_surface())
                                                .stroke(Stroke::new(1.0, theme::border()))
                                                .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                            )
                                            .clicked()
                                    {
                                        unstage_path = Some(preview.file_path.clone());
                                    }

                                    if ui
                                        .add_enabled(
                                            !cache.action_in_flight,
                                            egui::Button::new(
                                                RichText::new("Stage")
                                                    .size(11.5)
                                                    .color(theme::green()),
                                            )
                                            .fill(theme::green_bg())
                                            .stroke(Stroke::new(1.0, theme::green().gamma_multiply(0.4)))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                        )
                                        .clicked()
                                    {
                                        stage_path = Some(preview.file_path.clone());
                                    }

                                    if preview.status != "U" {
                                        let ctx_label = if preview.full_context {
                                            "仅看改动 (±5行)"
                                        } else {
                                            "展开完整文件"
                                        };
                                        let ctx_btn = ui.add(
                                            egui::Button::new(
                                                RichText::new(ctx_label)
                                                    .size(11.5)
                                                    .color(theme::text_primary()),
                                            )
                                            .fill(theme::bg_surface())
                                            .stroke(Stroke::new(1.0, theme::border()))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                        );
                                        if ctx_btn.clicked() {
                                            toggle_full_ctx = Some((
                                                preview.file_path.clone(),
                                                !preview.full_context,
                                            ));
                                        }
                                    }

                                    let hunk_rows = diff_hunk_row_indices(&preview.rows);
                                    if !hunk_rows.is_empty() {
                                        if cache.diff_hunk_cursor >= hunk_rows.len() {
                                            cache.diff_hunk_cursor = 0;
                                        }
                                        if ui
                                            .small_button("↓")
                                            .on_hover_text("下一处差异块")
                                            .clicked()
                                        {
                                            cache.diff_hunk_cursor =
                                                (cache.diff_hunk_cursor + 1) % hunk_rows.len();
                                            cache.pending_diff_scroll_row =
                                                Some(hunk_rows[cache.diff_hunk_cursor]);
                                        }
                                        ui.label(
                                            RichText::new(format!(
                                                "{}/{}",
                                                cache.diff_hunk_cursor + 1,
                                                hunk_rows.len()
                                            ))
                                            .size(11.0)
                                            .monospace()
                                            .color(theme::text_muted()),
                                        );
                                        if ui
                                            .small_button("↑")
                                            .on_hover_text("上一处差异块")
                                            .clicked()
                                        {
                                            cache.diff_hunk_cursor = if cache.diff_hunk_cursor == 0 {
                                                hunk_rows.len() - 1
                                            } else {
                                                cache.diff_hunk_cursor - 1
                                            };
                                            cache.pending_diff_scroll_row =
                                                Some(hunk_rows[cache.diff_hunk_cursor]);
                                        }
                                    }
                                });
                            });
                        });

                    ui.painter().hline(
                        ui.available_rect_before_wrap().x_range(),
                        ui.cursor().top(),
                        Stroke::new(1.0, theme::border()),
                    );

                    let body_h = (total_h - 66.0).max(120.0);
                    let scroll_row = cache.pending_diff_scroll_row.take();
                    render_side_by_side_diff_panes(
                        ui,
                        preview,
                        right_w,
                        body_h,
                        &mut split_ratio,
                        "git-local-diff-center-splitter",
                        scroll_row,
                    );
                } else {
                    let msg = if cache.loading_local_diff || cache.loading_local_changes {
                        "正在加载对比..."
                    } else {
                        "在左侧选择未提交的文件查看左右文本对比"
                    };
                    ui.allocate_ui_with_layout(
                        vec2(right_w, total_h),
                        Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.label(
                                RichText::new(msg)
                                    .size(13.0)
                                    .color(theme::text_muted()),
                            );
                        },
                    );
                }
            },
        );
    });

    cache.diff_split_ratio = split_ratio;

    if let Some(path) = stage_path {
        cache.start_stage_file(&path);
    } else if let Some(path) = unstage_path {
        cache.start_unstage_file(&path);
    } else if let Some(target) = ask_discard {
        cache.pending_discard = Some(target);
    } else if do_stage_all {
        cache.start_stage_all();
    } else if do_commit {
        cache.start_commit();
    }

    if let Some((path, is_unversioned)) = cache.pending_discard.clone() {
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("确认丢弃本地修改")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(380.0, 120.0))
            .show(ui.ctx(), |ui| {
                let desc = if is_unversioned {
                    format!("确定永久删除未跟踪文件 `{path}`？此操作不可撤销。")
                } else {
                    format!("确定丢弃 `{path}` 的未暂存修改？此操作不可撤销。")
                };
                ui.label(RichText::new(desc).size(12.5).color(theme::text_primary()));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("确认丢弃").color(Color32::WHITE),
                                )
                                .fill(theme::red())
                                .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                            )
                            .clicked()
                        {
                            confirm = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if confirm {
            cache.pending_discard = None;
            cache.start_discard_file(&path, is_unversioned);
        } else if cancel {
            cache.pending_discard = None;
        }
    }

    if let Some(dir) = toggled_dir
        && !cache.collapsed_local_dirs.remove(&dir)
    {
        cache.collapsed_local_dirs.insert(dir);
    }
    if let Some((path, full_ctx)) = open_fullscreen {
        cache.start_open_local_diff_modal(&path, full_ctx);
    } else if let Some((path, full_ctx)) = toggle_full_ctx {
        cache.start_select_local_file(&path, full_ctx);
    } else if let Some(file) = double_clicked_file {
        let full_ctx = cache
            .local_diff_preview
            .as_ref()
            .is_none_or(|d| d.full_context);
        cache.start_open_local_diff_modal(&file, full_ctx);
    } else if let Some(file) = clicked_file {
        let full_ctx = cache
            .local_diff_preview
            .as_ref()
            .is_none_or(|d| d.full_context);
        cache.start_select_local_file(&file, full_ctx);
    }

    layout_changed
}

fn render_local_section_header(
    ui: &mut Ui,
    title: &str,
    count: usize,
    expanded: bool,
    bold: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), theme::bg_hover());
    }
    theme::paint_chevron(
        ui.painter(),
        pos2(rect.left() + 8.0, rect.center().y),
        expanded,
        theme::text_muted(),
    );
    let label = if bold {
        RichText::new(title).size(12.5).strong()
    } else {
        RichText::new(title).size(12.5)
    };
    let galley = ui.painter().layout_no_wrap(
        label.text().to_string(),
        FontId::proportional(if bold { 12.5 } else { 12.0 }),
        theme::text_primary(),
    );
    let title_w = galley.size().x;
    ui.painter().galley(
        pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
        galley,
        theme::text_primary(),
    );
    ui.painter().text(
        pos2(rect.left() + 28.0 + title_w, rect.center().y),
        Align2::LEFT_CENTER,
        format!("{count} files"),
        FontId::proportional(11.0),
        theme::text_muted(),
    );
    response.clicked()
}

fn local_status_colors(status: &str) -> (Color32, Color32) {
    match status.chars().next() {
        Some('A') => (theme::green(), theme::green_bg()),
        Some('D') => (theme::red(), theme::red_bg()),
        Some('R') => (theme::purple(), theme::accent_bg()),
        Some('U') => {
            let unv = if theme::current_mode() == ThemeMode::Light {
                Color32::from_rgb(0xB8, 0x3B, 0x2A)
            } else {
                Color32::from_rgb(0xE0, 0x7A, 0x6B)
            };
            (unv, theme::red_bg())
        }
        _ => (theme::blue(), theme::blue_bg()),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_local_file_node(
    ui: &mut Ui,
    node: &ChangedFileTreeNode,
    depth: usize,
    key_prefix: &str,
    is_unversioned: bool,
    selected_file: Option<&str>,
    collapsed_dirs: &HashSet<String>,
    clicked_file: &mut Option<String>,
    double_clicked_file: &mut Option<String>,
    toggled_dir: &mut Option<String>,
) {
    let dir_key = format!("{key_prefix}{}", node.path);
    let collapsed = collapsed_dirs.contains(&dir_key);
    let selected = !node.is_dir && selected_file == Some(node.path.as_str());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());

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
            pos2(rect.left() + indent + 4.0, rect.center().y),
            !collapsed,
            theme::text_muted(),
        );
        let folder = egui::Rect::from_center_size(
            pos2(rect.left() + indent + 18.0, rect.center().y),
            vec2(12.0, 12.0),
        );
        theme::paint_icon(ui.painter(), folder, Icon::Folder, theme::text_secondary());

        let name_x = rect.left() + indent + 29.0;
        let max_w = (rect.right() - name_x - 42.0).max(20.0);
        let font = FontId::proportional(12.0);
        let display = theme::truncate_text_to_width(ui.painter(), &node.name, font.clone(), max_w);
        ui.painter().text(
            pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            display,
            font,
            theme::text_primary(),
        );
        ui.painter().text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{} files", node.file_count),
            FontId::proportional(10.5),
            theme::text_muted(),
        );
    } else {
        let file_icon = egui::Rect::from_center_size(
            pos2(rect.left() + indent + 14.0, rect.center().y),
            vec2(11.0, 11.0),
        );
        let status_str = node.status.as_deref().unwrap_or(if is_unversioned { "U" } else { "M" });
        let (status_color, _) = local_status_colors(status_str);
        theme::paint_icon(ui.painter(), file_icon, Icon::File, status_color);

        let name_x = rect.left() + indent + 25.0;
        let max_w = (rect.right() - name_x - 28.0).max(20.0);
        let font = FontId::proportional(12.0);
        let display = theme::truncate_text_to_width(ui.painter(), &node.name, font.clone(), max_w);
        let text_color = if is_unversioned {
            status_color
        } else if selected {
            theme::text_primary()
        } else {
            status_color
        };
        ui.painter().text(
            pos2(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            display,
            font,
            text_color,
        );
        ui.painter().text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            status_str,
            FontId::monospace(11.0),
            status_color,
        );
    }

    if response.double_clicked() {
        if node.is_dir {
            *toggled_dir = Some(dir_key);
        } else {
            *double_clicked_file = Some(node.path.clone());
        }
    } else if response.clicked() {
        if node.is_dir {
            *toggled_dir = Some(dir_key);
        } else {
            *clicked_file = Some(node.path.clone());
        }
    }

    if !node.is_dir {
        response.on_hover_text("单击预览左右对比，双击全屏展开对比");
    }

    if node.is_dir && !collapsed {
        for child in &node.children {
            render_local_file_node(
                ui,
                child,
                depth + 1,
                key_prefix,
                is_unversioned,
                selected_file,
                collapsed_dirs,
                clicked_file,
                double_clicked_file,
                toggled_dir,
            );
        }
    }
}
