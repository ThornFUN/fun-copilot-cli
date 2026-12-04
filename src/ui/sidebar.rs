use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, vec2,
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
    ReorderProject {
        from: usize,
        insert_at: usize,
    },
    ReorderSession {
        project_idx: usize,
        from: usize,
        insert_at: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragItem {
    Project { from: usize },
    Session { project_idx: usize, from: usize },
}

pub fn render_sidebar(
    ui: &mut Ui,
    projects: &[Project],
    active_project: usize,
    _active_view: ActiveView,
    search_query: &mut String,
) -> Vec<SidebarAction> {
    let mut actions = Vec::new();

    Frame::new()
        .fill(theme::bg_surface())
        .corner_radius(CornerRadius::same(theme::RADIUS_XL))
        .stroke(Stroke::new(1.0, theme::border()))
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
                                    .color(theme::text_primary()),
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
                            .fill(theme::bg_inset())
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .stroke(Stroke::new(1.0, theme::border()))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (icon_rect, _) =
                                        ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                                    theme::paint_icon(
                                        ui.painter(),
                                        icon_rect,
                                        Icon::Search,
                                        theme::text_muted(),
                                    );
                                    ui.add(
                                        TextEdit::singleline(search_query)
                                            .frame(Frame::NONE)
                                            .desired_width(f32::INFINITY)
                                            .font(FontId::proportional(12.5))
                                            .hint_text(
                                                RichText::new("搜索项目或会话...")
                                                    .color(theme::text_muted()),
                                            ),
                                    );
                                });
                            });
                    });

                // Divider
                paint_divider(ui);

                // Project + Session list fills full height (no bottom dock)
                let drag_id = ui.scope_id().with("sidebar-drag-item");
                let mut active_drag = ui.ctx().data(|d| d.get_temp::<DragItem>(drag_id));
                let mut project_rects: Vec<(usize, egui::Rect)> = Vec::new();
                let mut session_rects: Vec<(usize, usize, egui::Rect)> = Vec::new();

                let list_height = ui.available_height().max(80.0);
                ScrollArea::vertical()
                    .id_salt("sidebar-project-tree")
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                let query = search_query.trim().to_lowercase();
                                if !query.is_empty() {
                                    active_drag = None;
                                }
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
                                    let group_rect = render_project_group(
                                        ui,
                                        project_idx,
                                        project,
                                        &matching_sessions,
                                        is_active_project,
                                        !query.is_empty(),
                                        &mut active_drag,
                                        &mut session_rects,
                                        &mut actions,
                                    );
                                    project_rects.push((project_idx, group_rect));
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
                                            .color(theme::text_muted()),
                                        );
                                    });
                                }

                                // Drag-and-drop drop indicator, ghost pill, and release commit
                                if let Some(drag) = active_drag {
                                    let escape =
                                        ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
                                    let primary_down =
                                        ui.ctx().input(|i| i.pointer.primary_down());

                                    if escape {
                                        active_drag = None;
                                    } else if let Some(pointer) =
                                        ui.ctx().pointer_interact_pos()
                                    {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                        match drag {
                                            DragItem::Project { from } => {
                                                let drop_target = compute_drop_target(
                                                    &project_rects,
                                                    pointer.y,
                                                );
                                                if let Some((insert_at, line_y, x_range)) =
                                                    drop_target
                                                {
                                                    if insert_at != from && insert_at != from + 1 {
                                                        paint_drop_indicator(
                                                            ui.painter(),
                                                            x_range,
                                                            line_y,
                                                        );
                                                    }
                                                    if !primary_down {
                                                        if insert_at != from
                                                            && insert_at != from + 1
                                                        {
                                                            actions.push(
                                                                SidebarAction::ReorderProject {
                                                                    from,
                                                                    insert_at,
                                                                },
                                                            );
                                                        }
                                                        active_drag = None;
                                                    }
                                                } else if !primary_down {
                                                    active_drag = None;
                                                }

                                                if let Some(proj) = projects.get(from) {
                                                    paint_drag_ghost(
                                                        ui.ctx(),
                                                        drag_id.with("ghost"),
                                                        pointer,
                                                        &proj.name,
                                                    );
                                                }
                                            }
                                            DragItem::Session { project_idx, from } => {
                                                let scoped: Vec<(usize, egui::Rect)> =
                                                    session_rects
                                                        .iter()
                                                        .filter(|(p, _, _)| *p == project_idx)
                                                        .map(|(_, s, r)| (*s, *r))
                                                        .collect();
                                                let drop_target =
                                                    compute_drop_target(&scoped, pointer.y);
                                                if let Some((insert_at, line_y, x_range)) =
                                                    drop_target
                                                {
                                                    if insert_at != from && insert_at != from + 1 {
                                                        paint_drop_indicator(
                                                            ui.painter(),
                                                            x_range,
                                                            line_y,
                                                        );
                                                    }
                                                    if !primary_down {
                                                        if insert_at != from
                                                            && insert_at != from + 1
                                                        {
                                                            actions.push(
                                                                SidebarAction::ReorderSession {
                                                                    project_idx,
                                                                    from,
                                                                    insert_at,
                                                                },
                                                            );
                                                        }
                                                        active_drag = None;
                                                    }
                                                } else if !primary_down {
                                                    active_drag = None;
                                                }

                                                if let Some(sess) = projects
                                                    .get(project_idx)
                                                    .and_then(|p| p.sessions.get(from))
                                                {
                                                    paint_drag_ghost(
                                                        ui.ctx(),
                                                        drag_id.with("ghost"),
                                                        pointer,
                                                        &sess.title,
                                                    );
                                                }
                                            }
                                        }
                                    } else if !primary_down {
                                        active_drag = None;
                                    }
                                }
                            });
                    });

                ui.ctx().data_mut(|d| {
                    if let Some(drag) = active_drag {
                        d.insert_temp(drag_id, drag);
                    } else {
                        d.remove::<DragItem>(drag_id);
                    }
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
    active_drag: &mut Option<DragItem>,
    session_rects: &mut Vec<(usize, usize, egui::Rect)>,
    actions: &mut Vec<SidebarAction>,
) -> egui::Rect {
    let row_width = ui.available_width();
    let row_height = if theme::is_mobile_mode() { 52.0 } else { 46.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(row_width, row_height), Sense::click_and_drag());
    let is_dragging_self = matches!(active_drag, Some(DragItem::Project { from }) if *from == project_idx);

    let bg = if is_dragging_self {
        theme::accent_bg()
    } else if is_active_project {
        theme::bg_elevated()
    } else if response.hovered() && active_drag.is_none() {
        theme::bg_hover()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    if is_active_project {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0, theme::border_strong()),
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
    theme::paint_chevron(ui.painter(), chevron_center, !collapsed, theme::text_muted());

    let folder_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 31.0, rect.top() + 15.0),
        vec2(13.0, 13.0),
    );
    theme::paint_icon(
        ui.painter(),
        folder_rect,
        Icon::Folder,
        if is_active_project {
            theme::blue()
        } else {
            theme::text_secondary()
        },
    );

    // Session count badge on the right
    let count_text = project.sessions.len().to_string();
    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 30.0, rect.top() + 7.0),
        vec2(22.0, 16.0),
    );
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(8), theme::bg_inset());
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        count_text,
        FontId::proportional(11.0),
        theme::text_muted(),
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
        theme::text_primary(),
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
        theme::text_muted(),
    );

    if !force_expand && response.drag_started() && !chevron_resp.hovered() {
        *active_drag = Some(DragItem::Project { from: project_idx });
    }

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

    let mut group_rect = rect;
    if !collapsed {
        ui.add_space(3.0);
        for &(session_idx, session) in visible_sessions {
            let is_active = is_active_project && project.active_session == session_idx;
            let row_rect = render_session_row(
                ui,
                project_idx,
                session_idx,
                session,
                is_active,
                if force_expand { None } else { Some(active_drag) },
                actions,
            );
            session_rects.push((project_idx, session_idx, row_rect));
            group_rect = group_rect.union(row_rect);
            ui.add_space(2.0);
        }
    }

    group_rect
}

fn render_session_row(
    ui: &mut Ui,
    project_idx: usize,
    session_idx: usize,
    session: &Session,
    is_active: bool,
    active_drag: Option<&mut Option<DragItem>>,
    actions: &mut Vec<SidebarAction>,
) -> egui::Rect {
    let status = session.effective_status();
    let is_processing = matches!(status, SessionStatus::Processing { .. });
    let mobile = theme::is_mobile_mode();
    let row_height = match (mobile, is_processing) {
        (true, true) => 44.0,
        (true, false) => 38.0,
        (false, true) => 38.0,
        (false, false) => 32.0,
    };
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
        Sense::click_and_drag(),
    );

    let current_drag = active_drag.as_deref().and_then(|d| *d);
    let is_dragging_self = matches!(
        current_drag,
        Some(DragItem::Session {
            project_idx: p,
            from,
        }) if p == project_idx && from == session_idx
    );

    let bg = if is_dragging_self || is_active {
        theme::accent_bg()
    } else if response.hovered() && current_drag.is_none() {
        theme::bg_hover()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    if is_active || is_dragging_self {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0, theme::accent_border()),
            egui::StrokeKind::Inside,
        );
    }

    let center_y = rect.top() + 16.0;

    // 1. Status dot
    let dot_color = match status {
        SessionStatus::Ready => theme::green(),
        SessionStatus::Processing { .. } => theme::orange(),
    };
    ui.painter()
        .circle_filled(egui::pos2(rect.left() + 12.0, center_y), 3.5, dot_color);

    // 3. Status badge on right
    let (badge_text, badge_fg, badge_bg, progress_pct) = match status {
        SessionStatus::Ready => ("✓ 就绪".to_string(), theme::green(), theme::green_bg(), None),
        SessionStatus::Processing { progress } => (
            format!("处理中 {progress}%"),
            theme::orange(),
            theme::orange_bg(),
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
            theme::text_primary()
        } else {
            theme::text_secondary()
        },
    );

    // Progress bar for processing sessions
    if let Some(pct) = progress_pct {
        let bar_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 10.0, rect.bottom() - 6.0),
            egui::pos2(rect.right() - 10.0, rect.bottom() - 3.0),
        );
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), theme::bg_inset());
        let fill_w = bar_rect.width() * (f32::from(pct.min(100)) / 100.0);
        let fill_rect = egui::Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height()));
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(2), theme::orange());
    }

    if response.drag_started()
        && let Some(drag_slot) = active_drag
    {
        *drag_slot = Some(DragItem::Session {
            project_idx,
            from: session_idx,
        });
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

    rect
}

fn compute_drop_target(
    items: &[(usize, egui::Rect)],
    pointer_y: f32,
) -> Option<(usize, f32, egui::Rangef)> {
    if items.len() < 2 {
        return None;
    }
    for &(idx, rect) in items {
        if pointer_y < rect.center().y {
            return Some((idx, rect.top() - 2.0, rect.x_range()));
        }
    }
    let &(last_idx, last_rect) = items.last()?;
    Some((last_idx + 1, last_rect.bottom() + 2.0, last_rect.x_range()))
}

fn paint_drop_indicator(painter: &egui::Painter, x_range: egui::Rangef, y: f32) {
    let left = egui::pos2(x_range.min + 4.0, y);
    let right = egui::pos2(x_range.max - 4.0, y);
    painter.line_segment([left, right], Stroke::new(2.0, theme::accent()));
    painter.circle_filled(left, 3.0, theme::accent());
    painter.circle_filled(right, 3.0, theme::accent());
}

fn paint_drag_ghost(ctx: &egui::Context, ghost_id: egui::Id, pointer: egui::Pos2, label: &str) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, ghost_id));
    let font = FontId::proportional(12.0);
    let truncated = theme::truncate_text_to_width(&painter, label, font.clone(), 180.0);
    let galley = painter.layout_no_wrap(truncated, font, theme::text_primary());
    let pad = vec2(10.0, 6.0);
    let size = galley.size() + pad * 2.0;
    let rect = egui::Rect::from_min_size(pointer + vec2(14.0, 10.0), size);
    painter.rect_filled(rect, CornerRadius::same(6), theme::bg_elevated());
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, theme::accent()),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, theme::text_primary());
}

fn icon_action_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let bg = if response.hovered() {
        theme::bg_hover()
    } else {
        theme::bg_inset()
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    theme::paint_icon(
        ui.painter(),
        rect.shrink(6.0),
        icon,
        if response.hovered() {
            theme::text_primary()
        } else {
            theme::text_secondary()
        },
    );
    response.on_hover_text(tooltip)
}

fn paint_divider(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    ui.painter().hline(
        rect.x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, theme::border()),
    );
    ui.add_space(1.0);
}
