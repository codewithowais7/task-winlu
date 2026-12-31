//! Small building blocks shared by the pages.

use super::icons::{self, Icon};
use super::theme::{Palette, strong};
use crate::telemetry::history::Point;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Mesh, Rect, Response, RichText, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

pub fn card(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.panel)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(14)
}

pub fn icon_button(ui: &mut Ui, p: &Palette, icon: Icon, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::click());
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    icons::paint(ui.painter(), rect.shrink(6.0), icon, if hot { p.text } else { p.muted });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_text(tip)
}

/// A row of mutually exclusive choices. Returns true when the choice changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, p: &Palette, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    egui::Frame::new().fill(p.raised).corner_radius(8).inner_margin(3).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal(|ui| {
            // In a right-to-left row the first widget lands on the right.
            let mut order: Vec<&(T, &str)> = options.iter().collect();
            if ui.layout().prefer_right_to_left() {
                order.reverse();
            }
            for (v, label) in order {
                let on = value == v;
                let text = RichText::new(*label).color(if on { p.text } else { p.muted });
                let b = egui::Button::new(text)
                    .fill(match (on, p.dark) {
                        (false, _) => Color32::TRANSPARENT,
                        (true, true) => p.hover.lerp_to_gamma(p.text, 0.10),
                        (true, false) => p.panel,
                    })
                    .min_size(vec2(0.0, 24.0));
                let r = ui.add(b);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
                if r.clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

pub fn toggle(ui: &mut Ui, p: &Palette, on: bool, label: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(34.0, 20.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, label));
    let t = ui.ctx().animate_bool_responsive(r.id, on);
    let alpha = if ui.is_enabled() { 1.0 } else { 0.4 };
    let track = if on { p.accent } else { p.hover };
    ui.painter().rect_filled(rect, 10.0, track.gamma_multiply(alpha));
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    let knob = if on { Color32::WHITE } else { p.muted };
    ui.painter().circle_filled(pos2(x, rect.center().y), 6.5, knob.gamma_multiply(alpha));
    r
}

/// Coloured dot plus text: state is never shown by colour alone.
pub fn status(ui: &mut Ui, p: &Palette, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, color);
        ui.add(egui::Label::new(RichText::new(text).color(p.text)).truncate());
    });
}

/// Label above value, laid out in as many columns as fit.
pub fn facts(ui: &mut Ui, p: &Palette, items: &[(&str, String)]) {
    let cols = ((ui.available_width() / 150.0) as usize).clamp(1, 6);
    let width = ui.available_width() / cols as f32 - 10.0;
    for row in items.chunks(cols) {
        ui.horizontal_top(|ui| {
            for (k, v) in row {
                ui.allocate_ui(vec2(width, 42.0), |ui| {
                    ui.set_width(width);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(*k).small().color(p.muted));
                        ui.add(egui::Label::new(RichText::new(v).font(strong(14.5)).color(p.text)).truncate().selectable(true))
                            .on_hover_text(v);
                    });
                });
            }
        });
    }
}

pub fn empty(ui: &mut Ui, p: &Palette, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.35).min(200.0));
        ui.label(RichText::new(title).font(strong(16.0)).color(p.text));
        ui.label(RichText::new(hint).color(p.muted));
    });
}

/// Filled line without axes. Missing data stays blank.
pub fn sparkline(ui: &Ui, rect: Rect, points: &[Point], max: f32, color: Color32) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let max = max.max(1e-6);
    // Never draw more points than the area can show; keep the peak of each step.
    let step = (n as f32 / (rect.width() / 1.5).max(2.0)).ceil() as usize;
    let mut run: Vec<egui::Pos2> = Vec::new();
    let flush = |run: &mut Vec<egui::Pos2>| {
        if run.len() > 1 {
            let mut m = Mesh::default();
            for q in run.iter() {
                let i = m.vertices.len() as u32;
                let strength = (rect.bottom() - q.y) / rect.height().max(1.0);
                m.colored_vertex(*q, color.gamma_multiply(0.08 + 0.32 * strength));
                m.colored_vertex(pos2(q.x, rect.bottom()), color.gamma_multiply(0.03));
                if i > 0 {
                    m.add_triangle(i - 2, i - 1, i);
                    m.add_triangle(i - 1, i, i + 1);
                }
            }
            ui.painter().add(Shape::mesh(m));
            ui.painter().add(Shape::line(std::mem::take(run), Stroke::new(1.5, color)));
        }
        run.clear();
    };
    for (i, group) in points.chunks(step.max(1)).enumerate() {
        let v = group.iter().map(|q| q.avg).filter(|v| !v.is_nan()).fold(f32::NAN, f32::max);
        if v.is_nan() {
            flush(&mut run);
            continue;
        }
        let x = rect.left() + rect.width() * (i * step) as f32 / (n - 1) as f32;
        run.push(pos2(x.min(rect.right()), rect.bottom() - rect.height() * (v / max).clamp(0.0, 1.0)));
    }
    flush(&mut run);
}

/// One line of text. What does not fit in `rect` ends in "…".
pub fn text_in(ui: &Ui, rect: Rect, align: Align2, text: &str, size: f32, color: Color32) {
    font_in(ui, rect, align, text, FontId::proportional(size), color);
}

/// Like [`text_in`], in any font. Returns where the text is.
pub fn font_in(ui: &Ui, rect: Rect, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let at = align.anchor_size(align.pos_in_rect(&rect), galley.size());
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(at.min, galley, color);
    at
}
