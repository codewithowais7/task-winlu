//! The licences of Task Winlu and of everything that is part of it.

use super::scroll;
use super::theme::Palette;
use eframe::egui::{Label, RichText, ScrollArea, TextStyle, Ui};

/// Task Winlu's own licence, then those of the libraries.
const TEXT: &str = concat!(include_str!("../../LICENSE"), "\n", include_str!("../../packaging/third-party-licenses.txt"));

/// Room for the longest line and the scroll bar.
pub const WIDTH: f32 = 680.0;

/// The text fills the window, but for `rest`. Only the lines on screen cost anything.
pub fn show(ui: &mut Ui, p: &Palette, rest: f32) {
    let lines: Vec<&str> = TEXT.lines().collect();
    let height = ui.text_style_height(&TextStyle::Small);
    let room = (ui.ctx().content_rect().height() - rest).max(4.0 * height);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let out = ScrollArea::both().max_height(room).auto_shrink(false).show_rows(ui, height, lines.len(), |ui, seen| {
            ui.set_min_width(WIDTH - 20.0);
            for line in &lines[seen] {
                ui.add(Label::new(RichText::new(*line).small().color(p.text)).extend().selectable(true));
            }
        });
        scroll::hold(ui, &out);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use eframe::egui::{self, Event, Shape, vec2};

    /// The lines on screen after a turn of the mouse wheel.
    fn seen(wheel: f32) -> Vec<String> {
        let ctx = egui::Context::default();
        let p = Palette::pick(&Config::default(), true, None);
        let mut lines = Vec::new();
        for i in 0..40 {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0));
            let mut input = egui::RawInput { time: Some(f64::from(i) / 30.0), screen_rect: Some(area), ..Default::default() };
            input.events.push(Event::PointerMoved(area.center()));
            if i == 2 {
                let (unit, phase, source) = (egui::MouseWheelUnit::Point, egui::TouchPhase::Move, egui::MouseWheelSource::Unknown);
                input.events.push(Event::MouseWheel { unit, delta: vec2(0.0, wheel), phase, source, modifiers: Default::default() });
            }
            let out = ctx.run_ui(input, |ui| show(ui, &p, 100.0));
            let text = |s: &egui::epaint::ClippedShape| match &s.shape {
                Shape::Text(t) if s.clip_rect.intersects(t.visual_bounding_rect()) => Some(t.galley.text().to_owned()),
                _ => None,
            };
            lines = out.shapes.iter().filter_map(text).collect();
            out.drop_without_applying_deltas();
        }
        lines
    }

    #[test]
    fn every_licence_can_be_read() {
        let first = seen(0.0);
        assert!(first.iter().any(|l| l.contains("Mohammad Owais")), "Task Winlu's own comes first: {first:?}");
        assert!(first.len() < 60, "lays out {} lines, not only the ones on screen", first.len());
        let last = seen(-1e6);
        assert_eq!(last.last().map(String::as_str), TEXT.trim_end().lines().last());
    }
}
