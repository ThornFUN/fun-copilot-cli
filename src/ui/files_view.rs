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

pub fn render_files_view(
    ui: &mut Ui,
    cache: &mut ProjectFilesCache,
    layout: &mut PanelLayout,
    modal_open: bool,
) -> (Option<FilesViewAction>, bool) {
    let mut action = None;
    let mut layout_changed = false;

    // Cmd+S / Ctrl+S save shortcut
    if !modal_open
        && ui.ctx().input(|i| {
            i.modifiers.command && i.key_pressed(egui::Key::S)
        })
    {
        cache.save_active_doc();
    }

    ui.vertical(|ui| {
        // Toolbar: Breadcrumb + actions
        Frame::new()
            .fill(theme::BG_SURFACE)
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    theme::paint_icon(ui.painter(), icon_rect, Icon::Folder, theme::BLUE);
                    ui.add_space(4.0);

                    let breadcrumb = if let Some(active) = &cache.active_doc {
                        if let Ok(rel) = active.strip_prefix(&cache.root_dir) {
                            format!(
                                "{} / {}",
                                theme::abbreviate_home(&cache.root_dir),
                                rel.display()
                            )
                        } else {
                            theme::abbreviate_home(active)
                        }
                    } else {
                        theme::abbreviate_home(&cache.root_dir)
                    };
                    ui.label(
                        RichText::new(breadcrumb)
                            .monospace()
                            .size(12.0)
                            .color(theme::TEXT_PRIMARY),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let is_dirty = cache
                            .active_doc
                            .as_ref()
                            .and_then(|p| cache.open_docs.iter().find(|d| &d.path == p))
                            .is_some_and(|d| d.is_dirty());

                        if toolbar_btn(ui, if is_dirty { "保存 ●" } else { "保存" }, is_dirty).clicked()
                        {
                            cache.save_active_doc();
                        }
                        ui.add_space(4.0);
                        if toolbar_btn(ui, "新建文件", false).clicked() {
                            action = Some(FilesViewAction::OpenNewFileModal);
                        }
                        ui.add_space(4.0);
                        if toolbar_btn(ui, "全部折叠", false).clicked() {
                            cache.collapse_all();
                        }
                        ui.add_space(4.0);
                        if toolbar_btn(ui, "刷新", false).clicked() {
                            cache.refresh();
                        }

                        // Markdown preview/edit toggle
                        if let Some(doc) = cache.active_doc_mut()
                            && matches!(doc.kind, DocumentKind::Markdown)
                        {
                            ui.add_space(8.0);
                            let label = if doc.markdown_preview {
                                "切换编辑"
                            } else {
                                "切换预览"
                            };
                            if toolbar_btn(ui, label, !doc.markdown_preview).clicked() {
                                doc.markdown_preview = !doc.markdown_preview;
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
                .fill(theme::RED_BG)
                .inner_margin(Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(err).size(12.0).color(theme::RED));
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

    (action, layout_changed)
}

fn render_file_tree_pane(ui: &mut Ui, cache: &mut ProjectFilesCache, height: f32) {
    let mut toggle_dir: Option<PathBuf> = None;
    let mut open_file: Option<PathBuf> = None;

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
                        &mut toggle_dir,
                        &mut open_file,
                    );
                }
            });
        });

    if let Some(dir) = toggle_dir {
        cache.toggle_dir(&dir);
    }
    if let Some(file) = open_file {
        cache.open_file(&file);
    }
}

fn render_tree_node(
    ui: &mut Ui,
    node: &FileTreeNode,
    depth: usize,
    selected_path: Option<&PathBuf>,
    toggle_dir: &mut Option<PathBuf>,
    open_file: &mut Option<PathBuf>,
) {
    let selected = selected_path == Some(&node.path);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 25.0), Sense::click());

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
            !node.collapsed,
            theme::TEXT_MUTED,
        );
        let folder = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 18.0, rect.center().y),
            vec2(12.0, 12.0),
        );
        theme::paint_icon(ui.painter(), folder, Icon::Folder, theme::TEXT_SECONDARY);
    } else {
        let file_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + indent + 16.0, rect.center().y),
            vec2(11.0, 11.0),
        );
        theme::paint_icon(ui.painter(), file_rect, Icon::File, theme::TEXT_MUTED);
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
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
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

    if response.clicked() {
        if node.is_dir {
            *toggle_dir = Some(node.path.clone());
        } else {
            *open_file = Some(node.path.clone());
        }
    }

    if node.is_dir && !node.collapsed {
        for child in &node.children {
            render_tree_node(ui, child, depth + 1, selected_path, toggle_dir, open_file);
        }
    }
}

fn render_editor_pane(ui: &mut Ui, cache: &mut ProjectFilesCache, total_h: f32) {
    if cache.open_docs.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("从左侧文件树选择文件开始查看或编辑")
                    .size(13.0)
                    .color(theme::TEXT_MUTED),
            );
        });
        return;
    }

    let mut select_tab: Option<PathBuf> = None;
    let mut close_tab: Option<PathBuf> = None;

    // Multi-tab bar
    Frame::new()
        .fill(theme::BG_SURFACE)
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
                                    theme::BG_TERMINAL
                                } else {
                                    theme::BG_INSET
                                })
                                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                .stroke(Stroke::new(
                                    1.0,
                                    if active {
                                        theme::ACCENT_BORDER
                                    } else {
                                        theme::BORDER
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
                                                            theme::TEXT_PRIMARY
                                                        } else {
                                                            theme::TEXT_SECONDARY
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
                                                        .color(theme::TEXT_MUTED),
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
        Stroke::new(1.0, theme::BORDER),
    );

    // Editor / Preview body
    let body_h = (total_h - 38.0).max(100.0);
    let Some(doc) = cache.active_doc_mut() else {
        return;
    };

    ScrollArea::vertical()
        .id_salt(("files-editor-body", &doc.path))
        .max_height(body_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match &doc.kind {
                    DocumentKind::Image(img) => {
                        let texture = doc.texture.get_or_insert_with(|| {
                            ui.ctx().load_texture(
                                doc.path.display().to_string(),
                                img.clone(),
                                TextureOptions::LINEAR,
                            )
                        });
                        let max_w = ui.available_width().min(900.0);
                        let size = texture.size_vec2();
                        let scale = if size.x > max_w { max_w / size.x } else { 1.0 };
                        ui.image((texture.id(), size * scale));
                    }
                    DocumentKind::Markdown if doc.markdown_preview => {
                        files::render_markdown(ui, &doc.content);
                    }
                    DocumentKind::Markdown | DocumentKind::Text => {
                        ui.add(
                            TextEdit::multiline(&mut doc.content)
                                .font(FontId::monospace(13.0))
                                .code_editor()
                                .frame(Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .desired_rows(32),
                        );
                    }
                }
            });
        });
}

fn toolbar_btn(ui: &mut Ui, label: &str, accent: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.0).color(if accent {
            Color32::WHITE
        } else {
            theme::TEXT_SECONDARY
        }))
        .fill(if accent { theme::ACCENT } else { theme::BG_INSET })
        .stroke(Stroke::new(
            1.0,
            if accent { theme::ACCENT } else { theme::BORDER },
        ))
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .min_size(vec2(0.0, 24.0)),
    )
}
