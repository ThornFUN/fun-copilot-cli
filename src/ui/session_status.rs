use std::f32::consts::TAU;
use std::time::Duration;

use egui::{Align2, FontId, Rect, Shape, Stroke, Ui, vec2};

use crate::model::SessionStatus;
use crate::theme;

pub const RING_SIZE: f32 = 40.0;

pub fn paint_status_ring(ui: &Ui, rect: Rect, status: SessionStatus) {
    let color = match status {
        SessionStatus::Ready => theme::green(),
        SessionStatus::Processing => theme::orange(),
        SessionStatus::Selecting => theme::accent(),
    };
    let label = match status {
        SessionStatus::Ready => "就绪",
        SessionStatus::Processing => "处理中",
        SessionStatus::Selecting => "选择中",
    };
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.5 - 2.0;
    let stroke = Stroke::new(2.0, color);

    if status != SessionStatus::Ready {
        let start = ui.ctx().input(|input| input.time) as f32 * 2.8;
        let arc = TAU * 0.76;
        let points = (0..=32)
            .map(|index| {
                let angle = start + arc * index as f32 / 32.0;
                center + vec2(angle.cos() * radius, angle.sin() * radius)
            })
            .collect();
        ui.painter().add(Shape::line(points, stroke));
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }

    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(9.0),
        color,
    );
}
