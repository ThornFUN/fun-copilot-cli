use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, Vec2, vec2,
};

use crate::model::{ActiveView, Project, Session, SessionStatus};
use crate::theme::{self, Icon};

#[derive(Debug)]
pub enum SidebarAction {
    OpenNewProjectModal,
    OpenNewSessionModal(Option<usize>),
    SelectProject(usize),
    ToggleProjectCollapse(usize),
    SelectSession {
        project_idx: usize,
        session_idx: usize,
    },
    RenameProject(usize),
    DeleteProject(usize),
    RenameSession {
        project_idx: usize,
        session_idx: usize,
    },
    DeleteSession {
        project_idx: usize,
        session_idx: usize,
    },
    SwitchView(ActiveView),
}

pub fn render_sidebar(
    ui: &mut Ui,
    projects: &[Project],
    active_project: usize,
    active_view: ActiveView,
    search_query: &mut String,
) -> Vec<SidebarAction> {
    let mut actions = Vec::new();

    Frame::new()
        .fill(theme::BG_SURFACE)
        .corner_radius(CornerRadius::same(theme::RADIUS_XL))
        .stroke(Stroke::new(1.0, theme::BORDER))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.vertical(|ui| {
                // Header: Projects + action buttons
                Frame::new()
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Projects")
                                    .size(15.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_action_button(ui, Icon::MessagePlus, "新建会话").clicked() {
                                    actions.push(SidebarAction::OpenNewSessionModal(Some(
                                        active_project,
                                    )));
                                }
                                ui.add_space(4.0);
                                if icon_action_button(ui, Icon::FolderPlus, "新建项目").clicked() {
                                    actions.push(SidebarAction::OpenNewProjectModal);
                                }
                            });
                        });

                        ui.add_space(10.0);

                        // Search bar
                        Frame::new()
                            .fill(theme::BG_INSET)
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (icon_rect, _) =
                                        ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                                    theme::paint_icon(
                                        ui.painter(),
                                        icon_rect,
                                        Icon::Search,
                                        theme::TEXT_MUTED,
                                    );
                                    ui.add(
                                        TextEdit::singleline(search_query)
                                            .frame(Frame::NONE)
                                            .desired_width(f32::INFINITY)
                                            .font(FontId::proportional(12.5))
                                            .hint_text(
                                                RichText::new("搜索项目或会话...")
                                                    .color(theme::TEXT_MUTED),
                                            ),
                                    );
                                });
                            });
                    });

                // Divider
                paint_divider(ui);

                // Project + Session list
                let dock_height = 54.0;
                let list_height = (ui.available_height() - dock_height).max(80.0);
                ScrollArea::vertical()
                    .id_salt("sidebar-project-tree")
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                let query = search_query.trim().to_lowercase();
                                let mut any_visible = false;

                                for (project_idx, project) in projects.iter().enumerate() {
                                    let dir_str = project.dir.display().to_string().to_lowercase();
                                    let project_matches = query.is_empty()
                                        || project.name.to_lowercase().contains(&query)
                                        || dir_str.contains(&query);

                                    let matching_sessions: Vec<(usize, &Session)> =
                                        if project_matches {
                                            project.sessions.iter().enumerate().collect()
                                        } else {
                                            project
                                                .sessions
                                                .iter()
                                                .enumerate()
                                                .filter(|(_, s)| {
                                                    s.title.to_lowercase().contains(&query)
                                                })
                                                .collect()
                                        };

                                    if !project_matches && matching_sessions.is_empty() {
                                        continue;
                                    }
                                    any_visible = true;

                                    let is_active_project = project_idx == active_project;
                                    render_project_group(
                                        ui,
                                        project_idx,
                                        project,
                                        &matching_sessions,
                                        is_active_project,
                                        !query.is_empty(),
                                        &mut actions,
                                    );
                                    ui.add_space(6.0);
                                }

                                if !any_visible {
                                    ui.add_space(24.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new(if query.is_empty() {
                                                "暂无项目，点击右上角新建项目"
                                            } else {
                                                "未找到匹配的项目或会话"
                                            })
                                            .size(12.5)
                                            .color(theme::TEXT_MUTED),
                                        );
                                    });
                                }
                            });
                    });

                // Bottom dock divider + Git / Files quick buttons
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    Frame::new()
                        .inner_margin(Margin::symmetric(10, 10))
                        .show(ui, |ui| {
                            let width = ui.available_width();
                            let btn_width = ((width - 8.0) / 2.0).max(60.0);
                            ui.horizontal(|ui| {
                                if dock_button(
                                    ui,
                                    Icon::GitBranch,
                                    "Git",
                                    active_view == ActiveView::Git,
                                    btn_width,
                                )
                                .clicked()
                                {
                                    actions.push(SidebarAction::SwitchView(ActiveView::Git));
                                }
                                ui.add_space(8.0);
                                if dock_button(
                                    ui,
                                    Icon::Folder,
                                    "Files",
                                    active_view == ActiveView::Files,
                                    btn_width,
                                )
                                .clicked()
                                {
                                    actions.push(SidebarAction::SwitchView(ActiveView::Files));
                                }
                            });
                        });
                    paint_divider(ui);
                });
            });
        });

    actions
}

#[allow(clippy::too_many_arguments)]
fn render_project_group(
    ui: &mut Ui,
    project_idx: usize,
    project: &Project,
    visible_sessions: &[(usize, &Session)],
    is_active_project: bool,
    force_expand: bool,
    actions: &mut Vec<SidebarAction>,
) {
    let row_width = ui.available_width();
    let row_height = 46.0;
    let (rect, response) = ui.allocate_exact_size(vec2(row_width, row_height), Sense::click());

    let bg = if is_active_project {
        theme::BG_ELEVATED
    } else if response.hovered() {
        theme::BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    if is_active_project {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0, theme::BORDER_STRONG),
            egui::StrokeKind::Inside,
        );
    }

    let collapsed = project.collapsed && !force_expand;
    let chevron_center = egui::pos2(rect.left() + 14.0, rect.top() + 15.0);
    let chevron_rect = egui::Rect::from_center_size(chevron_center, vec2(10.0, 10.0));
    let chevron_resp = ui.interact(
        chevron_rect.expand(5.0),
        ui.scope_id().with(("proj-toggle", project_idx)),
        Sense::click(),
    );
    theme::paint_chevron(ui.painter(), chevron_center, !collapsed, theme::TEXT_MUTED);

    let folder_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 31.0, rect.top() + 15.0),
        vec2(13.0, 13.0),
    );
    theme::paint_icon(
        ui.painter(),
        folder_rect,
        Icon::Folder,
        if is_active_project {
            theme::BLUE
        } else {
            theme::TEXT_SECONDARY
        },
    );

    // Session count badge on the right
    let count_text = project.sessions.len().to_string();
    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 30.0, rect.top() + 7.0),
        vec2(22.0, 16.0),
    );
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(8), theme::BG_INSET);
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        count_text,
        FontId::proportional(11.0),
        theme::TEXT_MUTED,
    );

    // Project name (single line truncated)
    let name_max_w = (rect.width() - 80.0).max(40.0);
    let name_font = FontId::proportional(13.0);
    let display_name =
        theme::truncate_text_to_width(ui.painter(), &project.name, name_font.clone(), name_max_w);
    ui.painter().text(
        egui::pos2(rect.left() + 44.0, rect.top() + 15.0),
        Align2::LEFT_CENTER,
        display_name,
        name_font,
        theme::TEXT_PRIMARY,
    );

    // Monospace abbreviated directory on second line
    let dir_max_w = (rect.width() - 56.0).max(40.0);
    let dir_font = FontId::monospace(11.0);
    let short_dir = theme::abbreviate_home(&project.dir);
    let display_dir =
        theme::truncate_text_to_width(ui.painter(), &short_dir, dir_font.clone(), dir_max_w);
    ui.painter().text(
        egui::pos2(rect.left() + 44.0, rect.top() + 33.0),
        Align2::LEFT_CENTER,
        display_dir,
        dir_font,
        theme::TEXT_MUTED,
    );

    if chevron_resp.clicked() {
        actions.push(SidebarAction::ToggleProjectCollapse(project_idx));
    } else if response.clicked() {
        actions.push(SidebarAction::SelectProject(project_idx));
    }

    response.context_menu(|ui| {
        if ui.button("新建会话").clicked() {
            actions.push(SidebarAction::OpenNewSessionModal(Some(project_idx)));
            ui.close();
        }
        if ui.button("重命名项目").clicked() {
            actions.push(SidebarAction::RenameProject(project_idx));
            ui.close();
        }
        if ui.button("删除项目").clicked() {
            actions.push(SidebarAction::DeleteProject(project_idx));
            ui.close();
        }
    });

    if !collapsed {
        ui.add_space(3.0);
        for &(session_idx, session) in visible_sessions {
            let is_active = is_active_project && project.active_session == session_idx;
            render_session_row(ui, project_idx, session_idx, session, is_active, actions);
            ui.add_space(2.0);
        }
    }
}

fn render_session_row(
    ui: &mut Ui,
    project_idx: usize,
    session_idx: usize,
    session: &Session,
    is_active: bool,
    actions: &mut Vec<SidebarAction>,
) {
    let status = session.effective_status();
    let is_processing = matches!(status, SessionStatus::Processing { .. });
    let row_height = if is_processing { 38.0 } else { 32.0 };
    let indent = 16.0;
    let total_width = ui.available_width();
    let (full_rect, _) = ui.allocate_exact_size(vec2(total_width, row_height), Sense::hover());
    let rect = egui::Rect::from_min_max(
        egui::pos2(full_rect.left() + indent, full_rect.top()),
        full_rect.max,
    );
    let response = ui.interact(
        rect,
        ui.scope_id().with(("session-row", project_idx, session_idx)),
        Sense::click(),
    );

    let bg = if is_active {
        theme::ACCENT_BG
    } else if response.hovered() {
        theme::BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    if is_active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0, theme::ACCENT_BORDER),
            egui::StrokeKind::Inside,
        );
    }

    let center_y = rect.top() + 16.0;

    // 1. Status dot
    let dot_color = match status {
        SessionStatus::Ready => theme::GREEN,
        SessionStatus::Processing { .. } => theme::ORANGE,
    };
    ui.painter()
        .circle_filled(egui::pos2(rect.left() + 12.0, center_y), 3.5, dot_color);

    // 3. Status badge on right
    let (badge_text, badge_fg, badge_bg, progress_pct) = match status {
        SessionStatus::Ready => ("✓ 就绪".to_string(), theme::GREEN, theme::GREEN_BG, None),
        SessionStatus::Processing { progress } => (
            format!("处理中 {progress}%"),
            theme::ORANGE,
            theme::ORANGE_BG,
            Some(progress),
        ),
    };

    let badge_font = FontId::proportional(10.5);
    let badge_galley = ui
        .painter()
        .layout_no_wrap(badge_text.clone(), badge_font.clone(), badge_fg);
    let badge_w = badge_galley.size().x + 12.0;
    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - badge_w - 6.0, center_y - 9.0),
        vec2(badge_w, 18.0),
    );
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(9), badge_bg);
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        badge_text,
        badge_font,
        badge_fg,
    );

    // 2. Single-line ellipsized session title (NO mode pills, NO timestamp)
    let title_left = rect.left() + 24.0;
    let title_max_w = (badge_rect.left() - title_left - 8.0).max(24.0);
    let title_font = FontId::proportional(12.5);
    let display_title =
        theme::truncate_text_to_width(ui.painter(), &session.title, title_font.clone(), title_max_w);
    ui.painter().text(
        egui::pos2(title_left, center_y),
        Align2::LEFT_CENTER,
        display_title,
        title_font,
        if is_active {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );

    // Progress bar for processing sessions
    if let Some(pct) = progress_pct {
        let bar_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 10.0, rect.bottom() - 6.0),
            egui::pos2(rect.right() - 10.0, rect.bottom() - 3.0),
        );
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), theme::BG_INSET);
        let fill_w = bar_rect.width() * (f32::from(pct.min(100)) / 100.0);
        let fill_rect = egui::Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height()));
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(2), theme::ORANGE);
    }

    if response.clicked() {
        actions.push(SidebarAction::SelectSession {
            project_idx,
            session_idx,
        });
    }

    response.context_menu(|ui| {
        if ui.button("重命名会话").clicked() {
            actions.push(SidebarAction::RenameSession {
                project_idx,
                session_idx,
            });
            ui.close();
        }
        if ui.button("删除会话").clicked() {
            actions.push(SidebarAction::DeleteSession {
                project_idx,
                session_idx,
            });
            ui.close();
        }
    });
}

fn icon_action_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let bg = if response.hovered() {
        theme::BG_HOVER
    } else {
        theme::BG_INSET
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    theme::paint_icon(
        ui.painter(),
        rect.shrink(6.0),
        icon,
        if response.hovered() {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        },
    );
    response.on_hover_text(tooltip)
}

fn dock_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, width: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let bg = if active {
        theme::ACCENT_BG
    } else if response.hovered() {
        theme::BG_HOVER
    } else {
        theme::BG_INSET
    };
    let border = if active {
        theme::ACCENT_BORDER
    } else {
        theme::BORDER
    };
    let fg = if active {
        theme::TEXT_PRIMARY
    } else {
        theme::TEXT_SECONDARY
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x - 20.0, rect.center().y),
        vec2(13.0, 13.0),
    );
    theme::paint_icon(ui.painter(), icon_rect, icon, fg);
    ui.painter().text(
        egui::pos2(rect.center().x + 6.0, rect.center().y),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );
    response
}

fn paint_divider(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    ui.painter().hline(
        rect.x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::BORDER),
    );
    ui.add_space(1.0);
}
