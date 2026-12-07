use std::path::PathBuf;

use egui::{
    Align, Color32, ComboBox, CornerRadius, Frame, Layout, Margin, RichText, Stroke, TextEdit,
    Window,
};

use crate::model::{Project, SessionMode};
use crate::theme;

#[derive(Clone, Debug)]
pub enum ModalState {
    None,
    NewProject {
        name: String,
        directory: String,
        error: Option<String>,
    },
    NewSession {
        project_idx: usize,
        initial_prompt: String,
        mode: SessionMode,
        auto_launch_copilot: bool,
        error: Option<String>,
    },
    RenameProject {
        project_idx: usize,
        name: String,
        error: Option<String>,
    },
    RenameSession {
        project_idx: usize,
        session_idx: usize,
        title: String,
        error: Option<String>,
    },
    NewFile {
        relative_path: String,
        error: Option<String>,
    },
}

pub enum ModalAction {
    CreateProject {
        name: String,
        directory: PathBuf,
    },
    CreateSession {
        project_idx: usize,
        initial_prompt: String,
        mode: SessionMode,
        auto_launch_copilot: bool,
    },
    CommitRenameProject {
        project_idx: usize,
        name: String,
    },
    CommitRenameSession {
        project_idx: usize,
        session_idx: usize,
        title: String,
    },
    CreateFile {
        relative_path: String,
    },
}

pub fn render_modals(
    ctx: &egui::Context,
    backdrop_id: egui::Id,
    modal: &mut ModalState,
    projects: &[Project],
) -> Option<ModalAction> {
    if matches!(modal, ModalState::None) {
        return None;
    }

    // Dimmed backdrop
    let screen = ctx.content_rect();
    egui::Area::new(backdrop_id)
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, theme::modal_backdrop());
        });

    let mut action = None;
    let mut should_close = false;
    let max_modal_w = (screen.width() - 32.0).max(260.0);

    match modal {
        ModalState::None => {}
        ModalState::NewProject {
            name,
            directory,
            error,
        } => {
            Window::new("新建项目")
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .fixed_size([440.0_f32.min(max_modal_w), 220.0])
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.label(RichText::new("项目名称").size(12.5).color(theme::text_secondary()));
                    ui.add_space(4.0);
                    ui.add(
                        TextEdit::singleline(name)
                            .desired_width(f32::INFINITY)
                            .hint_text("例如：fun-copilot-cli"),
                    );
                    ui.add_space(12.0);

                    ui.label(
                        RichText::new("项目目录（本地路径）")
                            .size(12.5)
                            .color(theme::text_secondary()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(directory)
                                .desired_width(ui.available_width() - 78.0)
                                .hint_text("~/AIProjects/my-project"),
                        );
                        if ui.button("浏览...").clicked()
                            && let Some(chosen) = theme::choose_folder("选择项目目录", None)
                        {
                            if name.trim().is_empty()
                                && let Some(base) = chosen.file_name()
                            {
                                *name = base.to_string_lossy().into_owned();
                            }
                            *directory = chosen.display().to_string();
                            *error = None;
                        }
                    });

                    if let Some(msg) = error.as_deref() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(msg).size(12.0).color(theme::red()));
                    }

                    ui.add_space(18.0);
                    let enter_submitted = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, "创建项目").clicked() || enter_submitted {
                            let clean_name = name.trim();
                            let expanded = theme::expand_tilde(directory.trim());
                            if clean_name.is_empty() {
                                *error = Some("请输入项目名称".to_string());
                            } else if directory.trim().is_empty() {
                                *error = Some("请输入或选择项目目录".to_string());
                            } else if !expanded.is_dir() {
                                *error = Some(format!("目录不存在：{}", expanded.display()));
                            } else {
                                action = Some(ModalAction::CreateProject {
                                    name: clean_name.to_string(),
                                    directory: expanded,
                                });
                                should_close = true;
                            }
                        }
                        if ui.button("取消").clicked() {
                            should_close = true;
                        }
                    });
                });
        }

        ModalState::NewSession {
            project_idx,
            initial_prompt,
            mode,
            auto_launch_copilot,
            error,
        } => {
            Window::new("新建会话")
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .fixed_size([460.0_f32.min(max_modal_w), 290.0])
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.label(RichText::new("所属项目").size(12.5).color(theme::text_secondary()));
                    ui.add_space(4.0);
                    let selected_name = projects
                        .get(*project_idx)
                        .map(|p| p.name.as_str())
                        .unwrap_or("请选择项目");
                    ComboBox::from_id_salt("new-session-project-combo")
                        .width(ui.available_width())
                        .selected_text(selected_name)
                        .show_ui(ui, |ui| {
                            for (idx, p) in projects.iter().enumerate() {
                                ui.selectable_value(project_idx, idx, &p.name);
                            }
                        });

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("首句对话 / 会话标题")
                            .size(12.5)
                            .color(theme::text_secondary()),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        TextEdit::multiline(initial_prompt)
                            .desired_width(f32::INFINITY)
                            .desired_rows(3)
                            .hint_text("输入首句对话，将自动作为会话名称（可留空使用默认名称）"),
                    );

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut mode.autopilot, "autopilot");
                        ui.add_space(12.0);
                        ui.checkbox(&mut mode.allow_all, "allow-all");
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        auto_launch_copilot,
                        "在终端中自动启动 copilot CLI（携带以上模式参数）",
                    );

                    if let Some(msg) = error.as_deref() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(msg).size(12.0).color(theme::red()));
                    }

                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, "创建会话").clicked() {
                            if *project_idx >= projects.len() {
                                *error = Some("请先选择一个项目".to_string());
                            } else {
                                action = Some(ModalAction::CreateSession {
                                    project_idx: *project_idx,
                                    initial_prompt: initial_prompt.trim().to_string(),
                                    mode: *mode,
                                    auto_launch_copilot: *auto_launch_copilot,
                                });
                                should_close = true;
                            }
                        }
                        if ui.button("取消").clicked() {
                            should_close = true;
                        }
                    });
                });
        }

        ModalState::RenameProject {
            project_idx,
            name,
            error,
        } => {
            Window::new("重命名项目")
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .fixed_size([380.0_f32.min(max_modal_w), 150.0])
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.label(RichText::new("新项目名称").size(12.5).color(theme::text_secondary()));
                    ui.add_space(6.0);
                    ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY));
                    if let Some(msg) = error.as_deref() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(12.0).color(theme::red()));
                    }
                    ui.add_space(16.0);
                    let enter_submitted = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, "保存").clicked() || enter_submitted {
                            let clean = name.trim();
                            if clean.is_empty() {
                                *error = Some("名称不能为空".to_string());
                            } else {
                                action = Some(ModalAction::CommitRenameProject {
                                    project_idx: *project_idx,
                                    name: clean.to_string(),
                                });
                                should_close = true;
                            }
                        }
                        if ui.button("取消").clicked() {
                            should_close = true;
                        }
                    });
                });
        }

        ModalState::RenameSession {
            project_idx,
            session_idx,
            title,
            error,
        } => {
            Window::new("重命名会话")
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .fixed_size([380.0_f32.min(max_modal_w), 150.0])
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.label(RichText::new("新会话标题").size(12.5).color(theme::text_secondary()));
                    ui.add_space(6.0);
                    ui.add(TextEdit::singleline(title).desired_width(f32::INFINITY));
                    if let Some(msg) = error.as_deref() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(12.0).color(theme::red()));
                    }
                    ui.add_space(16.0);
                    let enter_submitted = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, "保存").clicked() || enter_submitted {
                            let clean = title.trim();
                            if clean.is_empty() {
                                *error = Some("标题不能为空".to_string());
                            } else {
                                action = Some(ModalAction::CommitRenameSession {
                                    project_idx: *project_idx,
                                    session_idx: *session_idx,
                                    title: clean.to_string(),
                                });
                                should_close = true;
                            }
                        }
                        if ui.button("取消").clicked() {
                            should_close = true;
                        }
                    });
                });
        }

        ModalState::NewFile {
            relative_path,
            error,
        } => {
            Window::new("新建文件")
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .fixed_size([400.0_f32.min(max_modal_w), 160.0])
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("相对路径（基于当前项目根目录）")
                            .size(12.5)
                            .color(theme::text_secondary()),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        TextEdit::singleline(relative_path)
                            .desired_width(f32::INFINITY)
                            .hint_text("例如：docs/notes.md"),
                    );
                    if let Some(msg) = error.as_deref() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(12.0).color(theme::red()));
                    }
                    ui.add_space(16.0);
                    let enter_submitted = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_button(ui, "创建").clicked() || enter_submitted {
                            let clean = relative_path.trim();
                            match crate::files::validate_new_file_relative_path(clean) {
                                Ok(_) => {
                                    action = Some(ModalAction::CreateFile {
                                        relative_path: clean.to_string(),
                                    });
                                    should_close = true;
                                }
                                Err(msg) => {
                                    *error = Some(msg);
                                }
                            }
                        }
                        if ui.button("取消").clicked() {
                            should_close = true;
                        }
                    });
                });
        }
    }

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        should_close = true;
    }
    if should_close {
        *modal = ModalState::None;
    }

    action
}

fn modal_frame() -> Frame {
    Frame::new()
        .fill(theme::bg_surface())
        .corner_radius(CornerRadius::same(theme::RADIUS_LG))
        .stroke(Stroke::new(1.0, theme::border_strong()))
        .inner_margin(Margin::same(18))
}

fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
            .fill(theme::accent())
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .min_size(egui::vec2(84.0, 28.0)),
    )
}
