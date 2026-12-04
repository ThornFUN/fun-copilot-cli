mod app;
mod files;
mod git;
mod model;
mod terminal;
mod theme;
mod ui;

use app::AgentConsoleApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([960.0, 620.0])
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
