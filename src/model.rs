use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::terminal::TerminalSession;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ActiveView {
    #[default]
    Terminal,
    Git,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMode {
    pub autopilot: bool,
    pub allow_all: bool,
}

impl Default for SessionMode {
    fn default() -> Self {
        Self {
            autopilot: true,
            allow_all: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SessionStatus {
    #[default]
    Ready,
    Processing,
    Selecting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SessionTitleState {
    Pending,
    Generated,
    #[default]
    Manual,
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    pub title: String,
    #[serde(skip)]
    pub status: SessionStatus,
    #[serde(default)]
    pub mode: SessionMode,
    #[serde(default)]
    pub launch_copilot: bool,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub title_state: SessionTitleState,
    #[serde(skip)]
    pub model_name: Option<String>,
    #[serde(skip)]
    pub terminal: Option<TerminalSession>,
}

impl Session {
    pub fn new(title: String, mode: SessionMode, launch_copilot: bool) -> Self {
        Self {
            title: summarize_title(&title),
            status: SessionStatus::Ready,
            mode,
            launch_copilot,
            time: current_time_hm(),
            title_state: SessionTitleState::Pending,
            model_name: None,
            terminal: None,
        }
    }

    pub fn reset_title_lifecycle(&mut self) {
        self.title = "新会话".to_string();
        self.title_state = SessionTitleState::Pending;
    }

    pub fn set_manual_title(&mut self, title: String) {
        self.title = title;
        self.title_state = SessionTitleState::Manual;
    }

    pub fn set_generated_title(&mut self, input: &str) -> bool {
        if self.title_state != SessionTitleState::Pending {
            return false;
        }
        let title = summarize_title(input);
        if title == "新会话" {
            return false;
        }
        self.title = title;
        self.title_state = SessionTitleState::Generated;
        true
    }

    pub fn effective_status(&self) -> SessionStatus {
        if let Some(terminal) = &self.terminal {
            return terminal.session_status();
        }
        self.status
    }
}

#[derive(Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub sessions: Vec<Session>,
    #[serde(default)]
    pub active_session: usize,
}

impl Project {
    pub fn new(name: String, dir: PathBuf) -> Self {
        Self {
            name,
            dir,
            collapsed: false,
            sessions: Vec::new(),
            active_session: 0,
        }
    }

    #[allow(dead_code)]
    pub fn active_session(&self) -> Option<&Session> {
        self.sessions.get(self.active_session)
    }

    pub fn active_session_mut(&mut self) -> Option<&mut Session> {
        self.sessions.get_mut(self.active_session)
    }

    pub fn reorder_session(&mut self, from: usize, insert_at: usize) -> bool {
        reorder_vec_preserving_active(&mut self.sessions, &mut self.active_session, from, insert_at)
    }

    pub fn remove_session(&mut self, index: usize) -> Option<Session> {
        remove_vec_preserving_active(&mut self.sessions, &mut self.active_session, index)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PanelLayout {
    pub sidebar_width: f32,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    pub git_refs_width: f32,
    pub git_commits_width: f32,
    pub files_tree_width: f32,
}

impl Default for PanelLayout {
    fn default() -> Self {
        Self {
            sidebar_width: 312.0,
            sidebar_collapsed: false,
            git_refs_width: 220.0,
            git_commits_width: 360.0,
            files_tree_width: 280.0,
        }
    }
}

impl PanelLayout {
    pub const SIDEBAR_MIN: f32 = 270.0;
    pub const SIDEBAR_MAX: f32 = 420.0;
    pub const GIT_REFS_MIN: f32 = 160.0;
    pub const GIT_REFS_MAX: f32 = 360.0;
    pub const GIT_COMMITS_MIN: f32 = 240.0;
    pub const GIT_COMMITS_MAX: f32 = 620.0;
    pub const FILES_TREE_MIN: f32 = 180.0;
    pub const FILES_TREE_MAX: f32 = 480.0;

    pub fn clamp(&mut self) {
        self.sidebar_width = self.sidebar_width.clamp(Self::SIDEBAR_MIN, Self::SIDEBAR_MAX);
        self.git_refs_width = self
            .git_refs_width
            .clamp(Self::GIT_REFS_MIN, Self::GIT_REFS_MAX);
        self.git_commits_width = self
            .git_commits_width
            .clamp(Self::GIT_COMMITS_MIN, Self::GIT_COMMITS_MAX);
        self.files_tree_width = self
            .files_tree_width
            .clamp(Self::FILES_TREE_MIN, Self::FILES_TREE_MAX);
    }
}

pub const DEFAULT_TERMINAL_FONT_SIZE: f32 = 13.5;
pub const DEFAULT_MOBILE_TERMINAL_FONT_SIZE: f32 = 11.0;
pub const MIN_MOBILE_TERMINAL_FONT_SIZE: f32 = 8.0;
pub const MAX_MOBILE_TERMINAL_FONT_SIZE: f32 = 16.0;
pub const MIN_TERMINAL_FONT_SIZE: f32 = 10.0;
pub const MAX_TERMINAL_FONT_SIZE: f32 = 36.0;

pub const DEFAULT_UI_ZOOM: f32 = 1.0;
pub const DEFAULT_MOBILE_UI_ZOOM: f32 = 1.6;
pub const MIN_UI_ZOOM: f32 = 0.85;
pub const MAX_UI_ZOOM: f32 = 2.2;

fn default_terminal_font_size() -> f32 {
    DEFAULT_TERMINAL_FONT_SIZE
}

fn default_mobile_terminal_font_size() -> f32 {
    DEFAULT_MOBILE_TERMINAL_FONT_SIZE
}

fn default_ui_zoom() -> f32 {
    DEFAULT_UI_ZOOM
}

fn default_mobile_ui_zoom() -> f32 {
    DEFAULT_MOBILE_UI_ZOOM
}

pub fn clamp_ui_zoom(value: f32, fallback: f32) -> f32 {
    if !value.is_finite() {
        return fallback.clamp(MIN_UI_ZOOM, MAX_UI_ZOOM);
    }
    value.clamp(MIN_UI_ZOOM, MAX_UI_ZOOM)
}

#[derive(Serialize, Deserialize)]
pub struct WorkspaceState {
    pub projects: Vec<Project>,
    pub active_project: usize,
    #[serde(default)]
    pub active_view: ActiveView,
    #[serde(default)]
    pub layout: PanelLayout,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default = "default_terminal_font_size")]
    pub terminal_font_size: f32,
    #[serde(default = "default_mobile_terminal_font_size")]
    pub mobile_terminal_font_size: f32,
    #[serde(default = "default_ui_zoom")]
    pub ui_zoom: f32,
    #[serde(default)]
    pub mobile_mode: bool,
    #[serde(default = "default_mobile_ui_zoom")]
    pub mobile_ui_zoom: f32,
}

impl WorkspaceState {
    pub fn default_with_dir(dir: PathBuf) -> Self {
        let name = project_name_from_path(&dir);
        let mut project = Project::new(name, dir);
        project
            .sessions
            .push(Session::new("T1".to_string(), SessionMode::default(), false));
        Self {
            projects: vec![project],
            active_project: 0,
            active_view: ActiveView::Terminal,
            layout: PanelLayout::default(),
            theme: ThemeMode::default(),
            terminal_font_size: DEFAULT_TERMINAL_FONT_SIZE,
            mobile_terminal_font_size: DEFAULT_MOBILE_TERMINAL_FONT_SIZE,
            ui_zoom: DEFAULT_UI_ZOOM,
            mobile_mode: false,
            mobile_ui_zoom: DEFAULT_MOBILE_UI_ZOOM,
        }
    }

    pub fn reorder_project(&mut self, from: usize, insert_at: usize) -> bool {
        reorder_vec_preserving_active(&mut self.projects, &mut self.active_project, from, insert_at)
    }

    pub fn remove_project(&mut self, index: usize) -> Option<Project> {
        remove_vec_preserving_active(&mut self.projects, &mut self.active_project, index)
    }
}

fn remove_vec_preserving_active<T>(
    items: &mut Vec<T>,
    active: &mut usize,
    index: usize,
) -> Option<T> {
    if index >= items.len() {
        return None;
    }
    let removed = items.remove(index);
    if items.is_empty() {
        *active = 0;
    } else if index < *active {
        *active -= 1;
    } else if *active >= items.len() {
        *active = items.len() - 1;
    }
    Some(removed)
}

fn reorder_vec_preserving_active<T>(
    items: &mut Vec<T>,
    active: &mut usize,
    from: usize,
    insert_at: usize,
) -> bool {
    let len = items.len();
    if from >= len || insert_at > len || insert_at == from || insert_at == from + 1 {
        return false;
    }
    let item = items.remove(from);
    let dest = if insert_at > from {
        insert_at - 1
    } else {
        insert_at
    };
    items.insert(dest, item);

    if *active == from {
        *active = dest;
    } else if from < dest && *active > from && *active <= dest {
        *active -= 1;
    } else if dest < from && *active >= dest && *active < from {
        *active += 1;
    }
    true
}

pub struct WorkspaceStore {
    path: PathBuf,
}

impl WorkspaceStore {
    pub fn default_store() -> Self {
        let base = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        Self {
            path: base
                .join(".config")
                .join("fun-copilot-cli")
                .join("workspace.json"),
        }
    }

    #[allow(dead_code)]
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self, fallback_dir: PathBuf) -> WorkspaceState {
        let raw = fs::read_to_string(&self.path).or_else(|_| {
            // Migrate transparently from legacy ~/.config/agent-console/workspace.json if present
            let legacy = self
                .path
                .parent()
                .and_then(|p| p.parent())
                .map(|cfg| cfg.join("agent-console").join("workspace.json"));
            match legacy {
                Some(legacy_path) => fs::read_to_string(legacy_path),
                None => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
            }
        });
        let Ok(raw) = raw else {
            return WorkspaceState::default_with_dir(fallback_dir);
        };
        let Ok(mut state) = serde_json::from_str::<WorkspaceState>(&raw) else {
            return WorkspaceState::default_with_dir(fallback_dir);
        };
        if state.projects.is_empty() {
            return WorkspaceState::default_with_dir(fallback_dir);
        }
        if state.active_project >= state.projects.len() {
            state.active_project = 0;
        }
        for project in &mut state.projects {
            if !project.sessions.is_empty() && project.active_session >= project.sessions.len() {
                project.active_session = 0;
            }
        }
        state.layout.clamp();
        state.terminal_font_size = state
            .terminal_font_size
            .clamp(MIN_TERMINAL_FONT_SIZE, MAX_TERMINAL_FONT_SIZE);
        state.mobile_terminal_font_size = if state.mobile_terminal_font_size.is_finite()
            && state.mobile_terminal_font_size <= MAX_MOBILE_TERMINAL_FONT_SIZE
        {
            state
                .mobile_terminal_font_size
                .clamp(MIN_MOBILE_TERMINAL_FONT_SIZE, MAX_MOBILE_TERMINAL_FONT_SIZE)
        } else {
            // Migrate legacy pre-390pt font sizes (e.g. 18–24pt) to the compact 390pt default.
            DEFAULT_MOBILE_TERMINAL_FONT_SIZE
        };
        state.ui_zoom = clamp_ui_zoom(state.ui_zoom, DEFAULT_UI_ZOOM);
        state.mobile_ui_zoom = clamp_ui_zoom(state.mobile_ui_zoom, DEFAULT_MOBILE_UI_ZOOM);
        state
    }

    pub fn save(&self, state: &WorkspaceState) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建配置目录失败：{error}"))?;
        }
        let json = serde_json::to_string_pretty(state)
            .map_err(|error| format!("序列化工作区配置失败：{error}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|error| format!("写入临时配置失败：{error}"))?;
        fs::rename(&tmp, &self.path).map_err(|error| format!("保存工作区配置失败：{error}"))?;
        Ok(())
    }
}

pub fn project_name_from_path(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn summarize_title(input: &str) -> String {
    let first_line = input
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("新会话");
    first_line.to_string()
}

pub fn current_time_hm() -> String {
    if let Ok(output) = std::process::Command::new("date").arg("+%H:%M").output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if text.len() == 5 && text.as_bytes()[2] == b':' {
            return text;
        }
    }
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let hours = (secs / 3600) % 24;
    let minutes = (secs / 60) % 60;
    format!("{hours:02}:{minutes:02}")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{
        PanelLayout, Project, Session, SessionMode, WorkspaceState, WorkspaceStore, summarize_title,
    };

    #[test]
    fn summarizes_multiline_prompt_to_first_line() {
        assert_eq!(summarize_title("\n  重构项目结构\n第二行指令"), "重构项目结构");
    }

    #[test]
    fn generated_title_is_one_shot_until_title_lifecycle_resets() {
        let mut session = Session::new("会话 #1".to_string(), SessionMode::default(), true);
        assert!(session.set_generated_title("整理登录流程\n更多说明"));
        assert_eq!(session.title, "整理登录流程");
        assert!(!session.set_generated_title("后续请求"));

        session.set_manual_title("手动标题".to_string());
        assert!(!session.set_generated_title("后续请求"));
        assert_eq!(session.title, "手动标题");

        session.reset_title_lifecycle();
        assert_eq!(session.title, "新会话");
        assert!(session.set_generated_title("新的对话"));
        assert_eq!(session.title, "新的对话");
    }

    #[test]
    fn older_workspace_sessions_default_to_manual_titles() {
        let mut value = serde_json::to_value(WorkspaceState::default_with_dir(PathBuf::from(
            "/tmp/legacy",
        )))
        .expect("workspace should serialize");
        value["projects"][0]["sessions"][0]
            .as_object_mut()
            .expect("session should be an object")
            .remove("title_state");

        let loaded: WorkspaceState =
            serde_json::from_value(value).expect("older workspace should deserialize");
        assert_eq!(
            loaded.projects[0].sessions[0].title_state,
            super::SessionTitleState::Manual
        );
    }

    #[test]
    fn clamps_panel_layout_to_prd_bounds() {
        let mut layout = PanelLayout {
            sidebar_width: 100.0,
            sidebar_collapsed: false,
            git_refs_width: 900.0,
            git_commits_width: 50.0,
            files_tree_width: 999.0,
        };
        layout.clamp();
        assert_eq!(layout.sidebar_width, PanelLayout::SIDEBAR_MIN);
        assert_eq!(layout.git_refs_width, PanelLayout::GIT_REFS_MAX);
        assert_eq!(layout.git_commits_width, PanelLayout::GIT_COMMITS_MIN);
        assert_eq!(layout.files_tree_width, PanelLayout::FILES_TREE_MAX);
    }

    #[test]
    fn saves_and_restores_workspace_state() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file = std::env::temp_dir().join(format!("fun-copilot-cli-test-{unique}.json"));
        let store = WorkspaceStore::with_path(file.clone());

        let mut state = WorkspaceState::default_with_dir(PathBuf::from("/tmp/demo"));
        state.layout.git_refs_width = 250.0;
        state.layout.sidebar_collapsed = true;
        state.theme = super::ThemeMode::Light;
        assert!(state.projects[0].sessions[0].mode == SessionMode::default());
        store.save(&state).expect("save should succeed");

        let loaded = store.load(PathBuf::from("/tmp/fallback"));
        assert_eq!(loaded.projects.len(), 1);
        assert_eq!(loaded.projects[0].name, "demo");
        assert_eq!(loaded.layout.git_refs_width, 250.0);
        assert!(loaded.layout.sidebar_collapsed);
        assert_eq!(loaded.theme, super::ThemeMode::Light);

        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn reorders_projects_and_preserves_active_selection() {
        let mut state = WorkspaceState::default_with_dir(PathBuf::from("/tmp/p0"));
        state.projects.push(Project::new("p1".to_string(), PathBuf::from("/tmp/p1")));
        state.projects.push(Project::new("p2".to_string(), PathBuf::from("/tmp/p2")));
        state.active_project = 1; // p1

        // Move p0 to end (insert_at = 3 -> dest = 2)
        assert!(state.reorder_project(0, 3));
        assert_eq!(state.projects[0].name, "p1");
        assert_eq!(state.projects[1].name, "p2");
        assert_eq!(state.projects[2].name, "p0");
        assert_eq!(state.active_project, 0); // still p1

        // Move active p1 to before p0 (insert_at = 2 -> dest = 1)
        assert!(state.reorder_project(0, 2));
        assert_eq!(state.projects[0].name, "p2");
        assert_eq!(state.projects[1].name, "p1");
        assert_eq!(state.projects[2].name, "p0");
        assert_eq!(state.active_project, 1); // still p1

        // No-op moves return false
        assert!(!state.reorder_project(1, 1));
        assert!(!state.reorder_project(1, 2));
    }

    #[test]
    fn reorders_sessions_and_preserves_active_session() {
        let mut proj = Project::new("demo".to_string(), PathBuf::from("/tmp/demo"));
        proj.sessions.push(Session::new("T1".to_string(), SessionMode::default(), false));
        proj.sessions.push(Session::new("T2".to_string(), SessionMode::default(), false));
        proj.sessions.push(Session::new("T3".to_string(), SessionMode::default(), false));
        proj.active_session = 2; // T3

        // Move T3 to top (insert_at = 0)
        assert!(proj.reorder_session(2, 0));
        assert_eq!(proj.sessions[0].title, "T3");
        assert_eq!(proj.sessions[1].title, "T1");
        assert_eq!(proj.sessions[2].title, "T2");
        assert_eq!(proj.active_session, 0); // still T3
    }

    #[test]
    fn removes_project_and_session_preserving_active_item() {
        let mut state = WorkspaceState::default_with_dir(PathBuf::from("/tmp/p0"));
        state.projects.push(Project::new("p1".to_string(), PathBuf::from("/tmp/p1")));
        state.projects.push(Project::new("p2".to_string(), PathBuf::from("/tmp/p2")));
        state.active_project = 2; // p2

        // Deleting an earlier project must decrement active_project so p2 stays active
        let removed = state.remove_project(0).expect("p0 removed");
        assert_eq!(removed.name, "p0");
        assert_eq!(state.active_project, 1);
        assert_eq!(state.projects[state.active_project].name, "p2");

        // Deleting active last project clamps to new last item
        let removed = state.remove_project(1).expect("p2 removed");
        assert_eq!(removed.name, "p2");
        assert_eq!(state.active_project, 0);
        assert_eq!(state.projects[0].name, "p1");

        let mut proj = Project::new("demo".to_string(), PathBuf::from("/tmp/demo"));
        proj.sessions.push(Session::new("T1".to_string(), SessionMode::default(), false));
        proj.sessions.push(Session::new("T2".to_string(), SessionMode::default(), false));
        proj.sessions.push(Session::new("T3".to_string(), SessionMode::default(), false));
        proj.active_session = 2; // T3

        proj.remove_session(0).expect("T1 removed");
        assert_eq!(proj.active_session, 1);
        assert_eq!(proj.sessions[proj.active_session].title, "T3");
    }

    #[test]
    fn defaults_and_clamps_terminal_font_size() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("fun-copilot-cli-font-{unique}.json"));
        let store = WorkspaceStore { path: path.clone() };

        let mut state = WorkspaceState::default_with_dir(PathBuf::from("/tmp/p0"));
        assert!((state.terminal_font_size - super::DEFAULT_TERMINAL_FONT_SIZE).abs() < 0.01);

        state.terminal_font_size = 99.0;
        store.save(&state).expect("save should work");
        let loaded = store.load(PathBuf::from("/tmp/p0"));
        assert_eq!(loaded.terminal_font_size, super::MAX_TERMINAL_FONT_SIZE);

        state.terminal_font_size = 2.0;
        store.save(&state).expect("save should work");
        let loaded = store.load(PathBuf::from("/tmp/p0"));
        assert_eq!(loaded.terminal_font_size, super::MIN_TERMINAL_FONT_SIZE);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn defaults_and_clamps_ui_zoom_and_mobile_mode() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("fun-copilot-cli-zoom-{unique}.json"));
        let store = WorkspaceStore { path: path.clone() };

        let mut state = WorkspaceState::default_with_dir(PathBuf::from("/tmp/p0"));
        assert!(!state.mobile_mode);
        assert!((state.ui_zoom - super::DEFAULT_UI_ZOOM).abs() < 0.001);
        assert!((state.mobile_ui_zoom - super::DEFAULT_MOBILE_UI_ZOOM).abs() < 0.001);

        state.mobile_mode = true;
        state.ui_zoom = 9.0;
        state.mobile_ui_zoom = 0.1;
        store.save(&state).expect("save should work");
        let loaded = store.load(PathBuf::from("/tmp/p0"));
        assert!(loaded.mobile_mode);
        assert_eq!(loaded.ui_zoom, super::MAX_UI_ZOOM);
        assert_eq!(loaded.mobile_ui_zoom, super::MIN_UI_ZOOM);

        let _ = std::fs::remove_file(path);
    }
}
