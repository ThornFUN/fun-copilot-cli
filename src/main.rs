mod app;
mod files;
mod git;
mod model;
mod terminal;
mod theme;
mod ui;

use app::AgentConsoleApp;

fn cleanup_legacy_mobile_approval_hook() {
    if let Some(home) = std::env::var_os("HOME") {
        let hook_path = std::path::PathBuf::from(home)
            .join(".copilot")
            .join("hooks")
            .join("fun-copilot-mobile-approval.json");
        let _ = std::fs::remove_file(hook_path);
    }
}

fn cleanup_stale_clipboard_images() {
    let temp_dir = std::env::temp_dir();
    let max_age = std::time::Duration::from_secs(24 * 60 * 60);
    let now = std::time::SystemTime::now();
    let Ok(entries) = std::fs::read_dir(&temp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("copilot-paste-") || !name.ends_with(".png") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(modified) = meta.modified()
            && now.duration_since(modified).unwrap_or_default() > max_age
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn main() -> eframe::Result {
    cleanup_legacy_mobile_approval_hook();
    cleanup_stale_clipboard_images();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([640.0, 480.0])
            .with_fullsize_content_view(true)
            .with_title_shown(false)
            .with_titlebar_shown(true)
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "fun-copilot-cli",
        options,
        Box::new(|context| Ok(Box::new(AgentConsoleApp::new(context)))),
    )
}
