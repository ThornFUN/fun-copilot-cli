use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use egui::{
    Align, Align2, CentralPanel, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText,
    Sense, Stroke, Ui, vec2,
};

use crate::files::ProjectFilesCache;
use crate::git::ProjectGitCache;
use crate::model::{
    ActiveView, PanelLayout, Project, Session, SessionMode, WorkspaceState, WorkspaceStore,
};
use crate::terminal::TerminalSession;
use crate::theme::{self, Icon};
use crate::ui::files_view::{self, FilesViewAction};
use crate::ui::git_view;
use crate::ui::modals::{self, ModalAction, ModalState};
use crate::ui::sidebar::{self, SidebarAction};
use crate::ui::terminal_view::{self, TerminalAction};

pub struct AgentConsoleApp {
    store: WorkspaceStore,
    state: WorkspaceState,
    search_query: String,
    modal: ModalState,
    terminal_errors: HashMap<(usize, usize), String>,
    terminal_focused: bool,
    layout_dirty: bool,
    git_caches: HashMap<PathBuf, ProjectGitCache>,
    files_caches: HashMap<PathBuf, ProjectFilesCache>,
}

impl AgentConsoleApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let _ = theme::install_system_cjk_font(&cc.egui_ctx);

        let store = WorkspaceStore::default_store();
        let fallback_dir = std::env::current_dir()
            .ok()
            .filter(|p| p != std::path::Path::new("/"))
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        let mut state = store.load(fallback_dir);
        state.layout.clamp();
        theme::apply_theme(&cc.egui_ctx, state.theme);

        let mut app = Self {
            store,
            state,
            search_query: String::new(),
            modal: ModalState::None,
            terminal_errors: HashMap::new(),
            terminal_focused: true,
            layout_dirty: false,
            git_caches: HashMap::new(),
            files_caches: HashMap::new(),
        };

        if !app.state.projects.is_empty() {
            let proj_idx = app
                .state
                .active_project
                .min(app.state.projects.len().saturating_sub(1));
            let sess_idx = app.state.projects[proj_idx].active_session;
            app.set_active_project(proj_idx, Some(sess_idx));
        }

        app
    }

    /// Unified project linkage entry point (PRD §3.5):
    /// Clicking project header, clicking session, creating project, or creating session
    /// all funnel through here so Terminal path, Git 3-pane, Files tree/tabs/breadcrumb
    /// stay strictly in sync with lazy per-project caching.
    fn set_active_project(&mut self, project_idx: usize, session_idx: Option<usize>) {
        if project_idx >= self.state.projects.len() {
            return;
        }
        self.state.active_project = project_idx;

        let target_session_idx = {
            let project = &mut self.state.projects[project_idx];
            if project.sessions.is_empty() {
                project.active_session = 0;
                None
            } else {
                let idx = session_idx
                    .unwrap_or(project.active_session)
                    .min(project.sessions.len().saturating_sub(1));
                project.active_session = idx;
                Some(idx)
            }
        };

        let project_dir = self.state.projects[project_idx].dir.clone();

        // Ensure terminal PTY exists for the active session
        if let Some(s_idx) = target_session_idx {
            self.ensure_terminal_spawned(project_idx, s_idx, None);
        }

        // Ensure only the currently active view's cache is initialized (keep Git/Files lazy)
        match self.state.active_view {
            ActiveView::Git => self.ensure_git_cache(&project_dir),
            ActiveView::Files => self.ensure_files_cache(&project_dir),
            ActiveView::Terminal => {}
        }

        self.save_workspace();
    }

    fn ensure_terminal_spawned(
        &mut self,
        project_idx: usize,
        session_idx: usize,
        initial_prompt: Option<&str>,
    ) {
        let Some(project) = self.state.projects.get_mut(project_idx) else {
            return;
        };
        let project_dir = project.dir.clone();
        let Some(session) = project.sessions.get_mut(session_idx) else {
            return;
        };

        if session.terminal.is_some() {
            return;
        }

        match TerminalSession::spawn(&project_dir) {
            Ok(mut term) => {
                if session.launch_copilot {
                    let _ = term.launch_copilot(session.mode, initial_prompt);
                }
                session.terminal = Some(term);
                self.terminal_errors.remove(&(project_idx, session_idx));
            }
            Err(err) => {
                self.terminal_errors
                    .insert((project_idx, session_idx), err);
            }
        }
    }

    fn ensure_git_cache(&mut self, project_dir: &PathBuf) {
        if !self.git_caches.contains_key(project_dir) {
            let cache = ProjectGitCache::start_load(project_dir);
            self.git_caches.insert(project_dir.clone(), cache);
        }
    }

    fn ensure_files_cache(&mut self, project_dir: &PathBuf) {
        if !self.files_caches.contains_key(project_dir) {
            let cache = ProjectFilesCache::load(project_dir);
            self.files_caches.insert(project_dir.clone(), cache);
        }
    }

    fn save_workspace(&self) {
        let _ = self.store.save(&self.state);
    }

    fn handle_sidebar_actions(&mut self, actions: Vec<SidebarAction>) {
        for action in actions {
            match action {
                SidebarAction::OpenNewProjectModal => {
                    self.modal = ModalState::NewProject {
                        name: String::new(),
                        directory: String::new(),
                        error: None,
                    };
                }
                SidebarAction::OpenNewSessionModal(project_idx) => {
                    if self.state.projects.is_empty() {
                        self.modal = ModalState::NewProject {
                            name: String::new(),
                            directory: String::new(),
                            error: Some("请先创建一个项目".to_string()),
                        };
                    } else {
                        let idx = project_idx
                            .unwrap_or(self.state.active_project)
                            .min(self.state.projects.len().saturating_sub(1));
                        self.modal = ModalState::NewSession {
                            project_idx: idx,
                            initial_prompt: String::new(),
                            mode: SessionMode::default(),
                            auto_launch_copilot: false,
                            error: None,
                        };
                    }
                }
                SidebarAction::SelectProject(project_idx) => {
                    self.set_active_project(project_idx, None);
                }
                SidebarAction::ToggleProjectCollapse(project_idx) => {
                    if let Some(p) = self.state.projects.get_mut(project_idx) {
                        p.collapsed = !p.collapsed;
                        self.save_workspace();
                    }
                }
                SidebarAction::SelectSession {
                    project_idx,
                    session_idx,
                } => {
                    self.state.active_view = ActiveView::Terminal;
                    self.terminal_focused = true;
                    self.set_active_project(project_idx, Some(session_idx));
                }
                SidebarAction::RenameProject(project_idx) => {
                    if let Some(p) = self.state.projects.get(project_idx) {
                        self.modal = ModalState::RenameProject {
                            project_idx,
                            name: p.name.clone(),
                            error: None,
                        };
                    }
                }
                SidebarAction::DeleteProject(project_idx) => {
                    if let Some(removed) = self.state.remove_project(project_idx) {
                        let still_referenced = self
                            .state
                            .projects
                            .iter()
                            .any(|project| project.dir == removed.dir);
                        if !still_referenced {
                            self.git_caches.remove(&removed.dir);
                            self.files_caches.remove(&removed.dir);
                        }
                        self.terminal_errors.clear();

                        if self.state.projects.is_empty() {
                            self.save_workspace();
                        } else {
                            let next_idx = self.state.active_project;
                            self.set_active_project(next_idx, None);
                        }
                    }
                }
                SidebarAction::RenameSession {
                    project_idx,
                    session_idx,
                } => {
                    if let Some(s) = self
                        .state
                        .projects
                        .get(project_idx)
                        .and_then(|p| p.sessions.get(session_idx))
                    {
                        self.modal = ModalState::RenameSession {
                            project_idx,
                            session_idx,
                            title: s.title.clone(),
                            error: None,
                        };
                    }
                }
                SidebarAction::DeleteSession {
                    project_idx,
                    session_idx,
                } => {
                    if let Some(project) = self.state.projects.get_mut(project_idx)
                        && project.remove_session(session_idx).is_some()
                    {
                        self.terminal_errors.clear();
                        if project_idx == self.state.active_project {
                            let next_sess = project.active_session;
                            self.set_active_project(project_idx, Some(next_sess));
                        } else {
                            self.save_workspace();
                        }
                    }
                }
                SidebarAction::ReorderProject { from, insert_at } => {
                    if self.state.reorder_project(from, insert_at) {
                        self.terminal_errors.clear();
                        self.save_workspace();
                    }
                }
                SidebarAction::ReorderSession {
                    project_idx,
                    from,
                    insert_at,
                } => {
                    if let Some(project) = self.state.projects.get_mut(project_idx)
                        && project.reorder_session(from, insert_at)
                    {
                        self.terminal_errors.clear();
                        self.save_workspace();
                    }
                }
            }
        }
    }

    fn switch_view(&mut self, view: ActiveView) {
        self.state.active_view = view;
        if let Some(dir) = self
            .state
            .projects
            .get(self.state.active_project)
            .map(|p| p.dir.clone())
        {
            match view {
                ActiveView::Git => self.ensure_git_cache(&dir),
                ActiveView::Files => self.ensure_files_cache(&dir),
                ActiveView::Terminal => self.terminal_focused = true,
            }
        }
        self.save_workspace();
    }

    fn handle_modal_action(&mut self, action: ModalAction) {
        match action {
            ModalAction::CreateProject { name, directory } => {
                let mut project = Project::new(name, directory);
                project.sessions.push(Session::new(
                    "默认终端会话".to_string(),
                    SessionMode::default(),
                    false,
                ));
                project.active_session = 0;
                self.state.projects.push(project);
                let new_idx = self.state.projects.len() - 1;
                self.state.active_view = ActiveView::Terminal;
                self.set_active_project(new_idx, Some(0));
            }
            ModalAction::CreateSession {
                project_idx,
                initial_prompt,
                mode,
                auto_launch_copilot,
            } => {
                if let Some(project) = self.state.projects.get_mut(project_idx) {
                    let title = if initial_prompt.trim().is_empty() {
                        format!("会话 #{}", project.sessions.len() + 1)
                    } else {
                        initial_prompt.lines().next().unwrap_or("新会话").to_string()
                    };
                    project
                        .sessions
                        .push(Session::new(title, mode, auto_launch_copilot));
                    let new_sess_idx = project.sessions.len() - 1;
                    project.collapsed = false;
                    project.active_session = new_sess_idx;

                    self.state.active_project = project_idx;
                    self.state.active_view = ActiveView::Terminal;
                    self.terminal_focused = true;

                    let prompt_opt = if initial_prompt.trim().is_empty() {
                        None
                    } else {
                        Some(initial_prompt.as_str())
                    };
                    self.ensure_terminal_spawned(project_idx, new_sess_idx, prompt_opt);
                    let dir = self.state.projects[project_idx].dir.clone();
                    match self.state.active_view {
                        ActiveView::Git => self.ensure_git_cache(&dir),
                        ActiveView::Files => self.ensure_files_cache(&dir),
                        ActiveView::Terminal => {}
                    }
                    self.save_workspace();
                }
            }
            ModalAction::CommitRenameProject { project_idx, name } => {
                if let Some(p) = self.state.projects.get_mut(project_idx) {
                    p.name = name;
                    self.save_workspace();
                }
            }
            ModalAction::CommitRenameSession {
                project_idx,
                session_idx,
                title,
            } => {
                if let Some(s) = self
                    .state
                    .projects
                    .get_mut(project_idx)
                    .and_then(|p| p.sessions.get_mut(session_idx))
                {
                    s.title = title;
                    self.save_workspace();
                }
            }
            ModalAction::CreateFile { relative_path } => {
                if let Some(dir) = self
                    .state
                    .projects
                    .get(self.state.active_project)
                    .map(|p| p.dir.clone())
                {
                    self.ensure_files_cache(&dir);
                    match crate::files::create_new_file(&dir, &relative_path) {
                        Ok(target) => {
                            if let Some(cache) = self.files_caches.get_mut(&dir) {
                                cache.refresh();
                                cache.open_file(&target);
                            }
                        }
                        Err(msg) => {
                            if let Some(cache) = self.files_caches.get_mut(&dir) {
                                cache.error = Some(msg);
                            }
                        }
                    }
                }
            }
        }
    }

    fn handle_terminal_action(
        &mut self,
        active_proj_idx: usize,
        active_sess_idx: usize,
        action: TerminalAction,
    ) {
        match action {
            TerminalAction::RestartShell => {
                if let Some(sess) = self
                    .state
                    .projects
                    .get_mut(active_proj_idx)
                    .and_then(|p| p.active_session_mut())
                {
                    sess.terminal = None;
                }
                self.ensure_terminal_spawned(active_proj_idx, active_sess_idx, None);
            }
            TerminalAction::LaunchCopilot => {
                if let Some(sess) = self
                    .state
                    .projects
                    .get_mut(active_proj_idx)
                    .and_then(|p| p.active_session_mut())
                {
                    let mode = sess.mode;
                    if let Some(term) = sess.terminal.as_mut() {
                        let _ = term.launch_copilot(mode, None);
                    }
                }
            }
            TerminalAction::SendInterrupt => {
                if let Some(term) = self
                    .state
                    .projects
                    .get_mut(active_proj_idx)
                    .and_then(|p| p.active_session_mut())
                    .and_then(|s| s.terminal.as_mut())
                {
                    let _ = term.send(&[0x03]);
                }
            }
            TerminalAction::SendClear => {
                if let Some(term) = self
                    .state
                    .projects
                    .get_mut(active_proj_idx)
                    .and_then(|p| p.active_session_mut())
                    .and_then(|s| s.terminal.as_mut())
                {
                    let _ = term.send(b"clear\r");
                }
            }
            TerminalAction::CreateNewSession => {
                if !self.state.projects.is_empty() {
                    self.modal = ModalState::NewSession {
                        project_idx: active_proj_idx,
                        initial_prompt: String::new(),
                        mode: SessionMode::default(),
                        auto_launch_copilot: false,
                        error: None,
                    };
                }
            }
            TerminalAction::OpenFileAt { path, line } => {
                if let Some(dir) = self
                    .state
                    .projects
                    .get(active_proj_idx)
                    .map(|p| p.dir.clone())
                {
                    self.state.active_view = ActiveView::Files;
                    self.ensure_files_cache(&dir);
                    if let Some(cache) = self.files_caches.get_mut(&dir) {
                        cache.open_file(&path);
                        cache.locate_file(&path);
                        if let Some(line_1based) = line {
                            cache.pending_scroll_line = Some(line_1based.saturating_sub(1));
                            if let Some(doc) = cache.active_doc_mut() {
                                doc.fast_text_preview = true;
                            }
                        }
                    }
                    self.save_workspace();
                }
            }
            TerminalAction::FontSizeChanged => {
                self.save_workspace();
            }
        }
    }

    fn toggle_sidebar(&mut self) {
        self.state.layout.sidebar_collapsed = !self.state.layout.sidebar_collapsed;
        self.save_workspace();
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        let (
            toggle_sidebar,
            new_session,
            close_session,
            prev_session,
            next_session,
            show_files,
            show_git,
            show_terminal,
            quick_open,
        ) = ctx.input(|i| {
            let primary = if cfg!(target_os = "macos") {
                i.modifiers.mac_cmd && !i.modifiers.ctrl && !i.modifiers.alt
            } else {
                i.modifiers.ctrl && i.modifiers.shift && !i.modifiers.alt
            };
            let shifted = if cfg!(target_os = "macos") {
                primary && i.modifiers.shift
            } else {
                primary
            };
            let unshifted = if cfg!(target_os = "macos") {
                primary && !i.modifiers.shift
            } else {
                primary
            };
            (
                unshifted && i.key_pressed(egui::Key::B),
                unshifted && i.key_pressed(egui::Key::T),
                unshifted && i.key_pressed(egui::Key::W),
                unshifted && i.key_pressed(egui::Key::OpenBracket),
                unshifted && i.key_pressed(egui::Key::CloseBracket),
                shifted && i.key_pressed(egui::Key::E),
                shifted && i.key_pressed(egui::Key::G),
                shifted && i.key_pressed(egui::Key::T),
                unshifted && i.key_pressed(egui::Key::P),
            )
        });

        if toggle_sidebar {
            self.toggle_sidebar();
            return;
        }
        if show_files {
            self.switch_view(ActiveView::Files);
            return;
        }
        if show_git {
            self.switch_view(ActiveView::Git);
            return;
        }
        if show_terminal {
            self.switch_view(ActiveView::Terminal);
            return;
        }
        if quick_open {
            if let Some(dir) = self
                .state
                .projects
                .get(self.state.active_project)
                .map(|p| p.dir.clone())
            {
                self.switch_view(ActiveView::Files);
                if let Some(cache) = self.files_caches.get_mut(&dir) {
                    cache.open_quick_open();
                }
            }
            return;
        }

        let proj_idx = self.state.active_project;
        if new_session {
            if !self.state.projects.is_empty() {
                self.modal = ModalState::NewSession {
                    project_idx: proj_idx,
                    initial_prompt: String::new(),
                    mode: SessionMode::default(),
                    auto_launch_copilot: false,
                    error: None,
                };
            }
            return;
        }

        if close_session {
            if let Some(project) = self.state.projects.get_mut(proj_idx)
                && project.sessions.len() > 1
            {
                let sess_idx = project.active_session;
                if project.remove_session(sess_idx).is_some() {
                    self.terminal_errors.clear();
                    let next_sess = project.active_session;
                    self.set_active_project(proj_idx, Some(next_sess));
                }
            }
            return;
        }

        if (prev_session || next_session)
            && let Some(project) = self.state.projects.get(proj_idx)
            && project.sessions.len() > 1
        {
            let len = project.sessions.len();
            let cur = project.active_session.min(len - 1);
            let target = if prev_session {
                if cur == 0 { len - 1 } else { cur - 1 }
            } else {
                (cur + 1) % len
            };
            self.set_active_project(proj_idx, Some(target));
        }
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.state.theme = self.state.theme.toggle();
        theme::apply_theme(ctx, self.state.theme);
        for project in &mut self.state.projects {
            for session in &mut project.sessions {
                if let Some(term) = session.terminal.as_mut() {
                    term.notify_theme_changed(self.state.theme);
                }
            }
        }
        self.save_workspace();
    }

    /// Single-row unified top toolbar: view tabs on the left + active view controls/icons on the right.
    fn render_unified_toolbar(&mut self, ui: &mut Ui) {
        let active_proj_idx = self.state.active_project;
        let active_sess_idx = self
            .state
            .projects
            .get(active_proj_idx)
            .map(|p| p.active_session)
            .unwrap_or(0);
        let active_dir = self
            .state
            .projects
            .get(active_proj_idx)
            .map(|p| p.dir.clone());

        if let Some(dir) = &active_dir {
            match self.state.active_view {
                ActiveView::Git => self.ensure_git_cache(dir),
                ActiveView::Files => self.ensure_files_cache(dir),
                ActiveView::Terminal => {}
            }
        }

        let mut toggle_sidebar_clicked = false;
        let mut toggle_theme_clicked = false;
        let mut switch_to = None;
        let mut term_action = None;
        let mut files_action = None;

        Frame::new()
            .fill(theme::bg_surface())
            .inner_margin(Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let collapsed = self.state.layout.sidebar_collapsed;
                    let tooltip = if cfg!(target_os = "macos") {
                        if collapsed {
                            "展开导航栏 (⌘B)"
                        } else {
                            "折叠导航栏 (⌘B)"
                        }
                    } else if collapsed {
                        "展开导航栏 (Ctrl+Shift+B)"
                    } else {
                        "折叠导航栏 (Ctrl+Shift+B)"
                    };
                    if theme::toolbar_icon_button_accent(
                        ui,
                        Icon::SidebarToggle,
                        tooltip,
                        collapsed,
                    ) {
                        toggle_sidebar_clicked = true;
                    }
                    ui.add_space(2.0);
                    let (theme_icon, theme_tooltip) = match self.state.theme {
                        crate::model::ThemeMode::Dark => {
                            (Icon::Sun, "切换为浅色主题 (Android Studio Light)")
                        }
                        crate::model::ThemeMode::Light => (Icon::Moon, "切换为深色主题"),
                    };
                    if theme::toolbar_icon_button(ui, theme_icon, theme_tooltip) {
                        toggle_theme_clicked = true;
                    }
                    ui.add_space(4.0);
                    let (sep_rect, _) =
                        ui.allocate_exact_size(vec2(1.0, 16.0), Sense::hover());
                    ui.painter().line_segment(
                        [sep_rect.center_top(), sep_rect.center_bottom()],
                        Stroke::new(1.0, theme::border_strong()),
                    );
                    ui.add_space(6.0);

                    let tabs = [
                        (ActiveView::Terminal, Icon::Terminal, "Terminal"),
                        (ActiveView::Git, Icon::GitBranch, "Git"),
                        (ActiveView::Files, Icon::Folder, "Files"),
                    ];
                    for (view, icon, label) in tabs {
                        let active = self.state.active_view == view;
                        if top_tab_button(ui, icon, label, active).clicked() {
                            switch_to = Some(view);
                        }
                        ui.add_space(4.0);
                    }

                    match self.state.active_view {
                        ActiveView::Terminal => {
                            let proj = self.state.projects.get(active_proj_idx);
                            let name = proj.map(|p| p.name.as_str());
                            let dir = proj.map(|p| p.dir.as_path());
                            let has_session = proj.and_then(|p| p.active_session()).is_some();
                            term_action = terminal_view::render_terminal_toolbar_controls(
                                ui,
                                name,
                                dir,
                                has_session,
                            );
                        }
                        ActiveView::Git => {
                            ui.add_space(4.0);
                            let (sep_rect, _) =
                                ui.allocate_exact_size(vec2(1.0, 16.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep_rect.center_top(), sep_rect.center_bottom()],
                                Stroke::new(1.0, theme::border_strong()),
                            );
                            ui.add_space(8.0);
                            if let Some(dir) = &active_dir
                                && let Some(cache) = self.git_caches.get_mut(dir)
                            {
                                git_view::render_git_toolbar_controls(ui, dir, cache);
                            }
                        }
                        ActiveView::Files => {
                            ui.add_space(4.0);
                            let (sep_rect, _) =
                                ui.allocate_exact_size(vec2(1.0, 16.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep_rect.center_top(), sep_rect.center_bottom()],
                                Stroke::new(1.0, theme::border_strong()),
                            );
                            ui.add_space(8.0);
                            if let Some(dir) = &active_dir
                                && let Some(cache) = self.files_caches.get_mut(dir)
                            {
                                files_action =
                                    files_view::render_files_toolbar_controls(ui, cache);
                            }
                        }
                    }
                });
            });

        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.top()),
                egui::pos2(rect.right(), rect.top()),
            ],
            Stroke::new(1.0, theme::border()),
        );

        if toggle_sidebar_clicked {
            self.toggle_sidebar();
        }
        if toggle_theme_clicked {
            let ctx = ui.ctx().clone();
            self.toggle_theme(&ctx);
        }
        if let Some(view) = switch_to {
            self.switch_view(view);
        }
        if let Some(action) = term_action {
            self.handle_terminal_action(active_proj_idx, active_sess_idx, action);
        }
        if let Some(FilesViewAction::OpenNewFileModal) = files_action {
            self.modal = ModalState::NewFile {
                relative_path: String::new(),
                error: None,
            };
        }
    }

    fn render_main_card(&mut self, ui: &mut Ui) {
        let modal_open = !matches!(self.modal, ModalState::None);

        Frame::new()
            .fill(theme::bg_surface())
            .corner_radius(CornerRadius::same(theme::RADIUS_XL))
            .stroke(Stroke::new(1.0, theme::border()))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.render_unified_toolbar(ui);

                    let active_proj_idx = self.state.active_project;
                    let active_dir = self
                        .state
                        .projects
                        .get(active_proj_idx)
                        .map(|p| p.dir.clone());

                    match self.state.active_view {
                        ActiveView::Terminal => {
                            let active_sess_idx = self
                                .state
                                .projects
                                .get(active_proj_idx)
                                .map(|p| p.active_session)
                                .unwrap_or(0);
                            let err_msg = self
                                .terminal_errors
                                .get(&(active_proj_idx, active_sess_idx))
                                .cloned();

                            let mut font_size = self.state.terminal_font_size;
                            let term_action = if let Some(project) =
                                self.state.projects.get_mut(active_proj_idx)
                            {
                                let dir = project.dir.clone();
                                let sess = project.active_session_mut();
                                terminal_view::render_terminal_view(
                                    ui,
                                    Some(dir.as_path()),
                                    sess,
                                    err_msg.as_deref(),
                                    &mut self.terminal_focused,
                                    modal_open,
                                    (active_proj_idx, active_sess_idx),
                                    &mut font_size,
                                )
                            } else {
                                terminal_view::render_terminal_view(
                                    ui,
                                    None,
                                    None,
                                    None,
                                    &mut self.terminal_focused,
                                    modal_open,
                                    (0, 0),
                                    &mut font_size,
                                )
                            };
                            self.state.terminal_font_size = font_size;

                            if let Some(action) = term_action {
                                self.handle_terminal_action(
                                    active_proj_idx,
                                    active_sess_idx,
                                    action,
                                );
                            }
                        }

                        ActiveView::Git => {
                            if let Some(dir) = active_dir {
                                self.ensure_git_cache(&dir);
                                let mut layout_changed = false;
                                if let Some(cache) = self.git_caches.get_mut(&dir) {
                                    layout_changed = git_view::render_git_view(
                                        ui,
                                        &dir,
                                        cache,
                                        &mut self.state.layout,
                                    );
                                }
                                if layout_changed {
                                    self.layout_dirty = true;
                                }
                            } else {
                                empty_project_placeholder(ui);
                            }
                        }

                        ActiveView::Files => {
                            if let Some(dir) = active_dir {
                                self.ensure_files_cache(&dir);
                                let mut layout_changed = false;
                                if let Some(cache) = self.files_caches.get_mut(&dir) {
                                    layout_changed = files_view::render_files_view(
                                        ui,
                                        cache,
                                        &mut self.state.layout,
                                        modal_open,
                                    );
                                }
                                if layout_changed {
                                    self.layout_dirty = true;
                                }
                            } else {
                                empty_project_placeholder(ui);
                            }
                        }
                    }
                });
            });
    }
}

impl eframe::App for AgentConsoleApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Drain PTY output for all active terminals so screen & status stay live
        let mut any_pty_output = false;
        let mut any_processing = false;
        for project in &mut self.state.projects {
            for session in &mut project.sessions {
                if let Some(term) = session.terminal.as_mut()
                    && term.poll().unwrap_or(false)
                {
                    any_pty_output = true;
                }
                if matches!(
                    session.effective_status(),
                    crate::model::SessionStatus::Processing { .. }
                ) {
                    any_processing = true;
                }
            }
        }

        // Drain background Git & Files task results so UI updates immediately without blocking
        let mut any_bg_updated = false;
        let mut any_bg_loading = false;
        for cache in self.git_caches.values_mut() {
            if cache.poll() {
                any_bg_updated = true;
            }
            if cache.is_loading() {
                any_bg_loading = true;
            }
        }
        for cache in self.files_caches.values_mut() {
            if cache.poll() {
                any_bg_updated = true;
            }
            if cache.is_loading() {
                any_bg_loading = true;
            }
        }

        // Persist layout changes once the user releases pointer drag instead of every frame
        if self.layout_dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.layout_dirty = false;
            self.save_workspace();
        }

        // Adaptive repaint cadence: immediate on active PTY/bg output, 32ms while processing/loading, 250ms when idle
        let repaint_interval = if any_pty_output || any_bg_updated {
            Duration::from_millis(16)
        } else if any_processing || any_bg_loading {
            Duration::from_millis(32)
        } else {
            Duration::from_millis(250)
        };
        ctx.request_repaint_after(repaint_interval);

        // Modal overlay
        let backdrop_id = ui.scope_id().with("modal-backdrop");
        if let Some(action) =
            modals::render_modals(&ctx, backdrop_id, &mut self.modal, &self.state.projects)
        {
            self.handle_modal_action(action);
        }

        // Global shortcuts (Cmd+<key> on macOS; Ctrl+Shift+<key> elsewhere to avoid terminal Ctrl collisions)
        if matches!(self.modal, ModalState::None) {
            self.handle_global_shortcuts(&ctx);
        }

        // Main outer canvas with macOS titlebar safe-area inset at top so traffic lights never overlap cards
        let pad = theme::OUTER_PADDING as i8;
        let top_pad = if cfg!(target_os = "macos") { 36 } else { pad };
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::bg_canvas())
                    .inner_margin(Margin {
                        left: pad,
                        right: pad,
                        top: top_pad,
                        bottom: pad,
                    }),
            )
            .show(ui, |ui| {
                let total_width = ui.available_width();
                let total_height = ui.available_height();

                if self.state.layout.sidebar_collapsed {
                    ui.allocate_ui_with_layout(
                        vec2(total_width, total_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            self.render_main_card(ui);
                        },
                    );
                } else {
                    let splitter_w = theme::SPLITTER_WIDTH;
                    let max_sidebar_w = PanelLayout::SIDEBAR_MAX
                        .min((total_width - 360.0).max(PanelLayout::SIDEBAR_MIN));
                    let sidebar_w = self
                        .state
                        .layout
                        .sidebar_width
                        .clamp(PanelLayout::SIDEBAR_MIN, max_sidebar_w);
                    let main_w = (total_width - sidebar_w - splitter_w).max(200.0);

                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;

                        let sidebar_actions = ui
                            .allocate_ui_with_layout(
                                vec2(sidebar_w, total_height),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    sidebar::render_sidebar(
                                        ui,
                                        &self.state.projects,
                                        self.state.active_project,
                                        self.state.active_view,
                                        &mut self.search_query,
                                    )
                                },
                            )
                            .inner;
                        self.handle_sidebar_actions(sidebar_actions);

                        if theme::vertical_splitter(
                            ui,
                            "sidebar-main-splitter",
                            &mut self.state.layout.sidebar_width,
                            PanelLayout::SIDEBAR_MIN,
                            max_sidebar_w,
                        ) {
                            self.layout_dirty = true;
                        }

                        ui.allocate_ui_with_layout(
                            vec2(main_w, total_height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                self.render_main_card(ui);
                            },
                        );
                    });
                }
            });
    }
}

fn top_tab_button(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> egui::Response {
    let width = if label.len() <= 5 { 68.0 } else { 86.0 };
    let height = 26.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());

    let fill = if active {
        theme::accent()
    } else if response.hovered() {
        theme::bg_hover()
    } else {
        theme::bg_inset()
    };
    let fg = if active {
        Color32::WHITE
    } else {
        theme::text_secondary()
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), fill);
    if !active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            Stroke::new(1.0, theme::border()),
            egui::StrokeKind::Inside,
        );
    }

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        vec2(13.0, 13.0),
    );
    theme::paint_icon(ui.painter(), icon_rect, icon, fg);
    ui.painter().text(
        egui::pos2(rect.left() + 31.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );

    response
}

fn empty_project_placeholder(ui: &mut Ui) {
    ui.centered_and_justified(|ui| {
        ui.label(
            RichText::new("请先在左侧选择或创建一个项目")
                .size(14.0)
                .color(theme::text_muted()),
        );
    });
}
