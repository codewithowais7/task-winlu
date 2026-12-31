//! Small building blocks shared by the pages.

use super::icons::{self, Icon};
use super::theme::{Palette, strong};
use crate::telemetry::history::Point;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Mesh, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use eframe::epaint::{PathShape, PathStroke};

fn focus_ring(ui: &Ui, p: &Palette, r: &Response, rect: Rect) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    }
}

pub fn icon_button(ui: &mut Ui, p: &Palette, icon: Icon, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, 3.0, p.hover);
    }
    focus_ring(ui, p, &r, rect);
    icons::paint(ui.painter(), rect.shrink(5.0), icon, if r.hovered() { p.text } else { p.muted });
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_text(tip)
}

/// The one button that does what the page is for.
pub fn main_button(ui: &mut Ui, p: &Palette, label: &str) -> Response {
    let text = RichText::new(label).font(strong(14.5));
    if ui.is_enabled() { ui.add(egui::Button::new(text.color(p.on_accent)).fill(p.accent)) } else { ui.button(text) }
}

/// A tab that opens onto the page below it.
pub fn tab(ui: &mut Ui, p: &Palette, label: &str, on: bool, pad: f32, tip: &str) -> Response {
    let font = strong(15.0);
    let width = text_width(ui, label, font.clone());
    let (rect, r) = ui.allocate_exact_size(vec2(width + 2.0 * pad, 34.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
    if on {
        let top = egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 };
        ui.painter().rect_filled(rect, top, p.panel);
    }
    focus_ring(ui, p, &r, rect);
    let color = if on || r.hovered() { p.text } else { p.muted };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, color);
    r.on_hover_text(tip)
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

/// A row of words of which one is chosen. Returns true when the choice changed.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, p: &Palette, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        // In a right-to-left row the first widget lands on the right.
        let mut order: Vec<&(T, &str)> = options.iter().collect();
        if ui.layout().prefer_right_to_left() {
            order.reverse();
        }
        for (v, label) in order {
            let on = value == v;
            // Always as wide as the bold word, so nothing moves when the choice changes.
            let width = text_width(ui, label, strong(14.5));
            let (rect, r) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
            let color = if on || r.hovered() { p.text } else { p.muted };
            let font = if on { strong(14.5) } else { FontId::proportional(14.5) };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, *label, font, color);
            if on {
                let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.max);
                ui.painter().rect_filled(line, 0.0, p.accent);
            }
            focus_ring(ui, p, &r, rect.expand2(vec2(4.0, 1.0)));
            if r.clicked() && !on {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

pub fn toggle(ui: &mut Ui, p: &Palette, on: bool, label: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, label));
    let t = ui.ctx().animate_bool_responsive(r.id, on);
    let fade = if ui.is_enabled() { 1.0 } else { 0.4 };
    let (track, knob) = if on { (p.accent, p.on_accent) } else { (p.hover, p.muted) };
    ui.painter().rect_filled(rect, 3.0, track.gamma_multiply(fade));
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
    let at = Rect::from_center_size(pos2(x, rect.center().y), vec2(12.0, 12.0));
    ui.painter().rect_filled(at, 1.5, knob.gamma_multiply(fade));
    focus_ring(ui, p, &r, rect.expand(3.0));
    r
}

/// Name and value on one line, in as many columns as fit. Reads downwards.
pub fn facts(ui: &mut Ui, p: &Palette, items: &[(&str, String)]) {
    const GAP: f32 = 40.0;
    let room = ui.available_width();
    let cols = (((room + GAP) / (230.0 + GAP)) as usize).clamp(1, 4);
    let width = (room - GAP * (cols - 1) as f32) / cols as f32;
    let rows = items.len().div_ceil(cols);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
        for y in 0..rows {
            ui.horizontal(|ui| {
                for (k, v) in items.iter().skip(y).step_by(rows) {
                    ui.allocate_ui(vec2(width, 26.0), |ui| fact(ui, p, k, v, width));
                }
            });
        }
    });
}

fn fact(ui: &mut Ui, p: &Palette, k: &str, v: &str, width: f32) {
    ui.set_min_size(vec2(width, 26.0));
    let rect = ui.max_rect();
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border));
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(k).color(p.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(v).color(p.text)).truncate().selectable(true)).on_hover_text(v);
        });
    });
}

pub fn empty(ui: &mut Ui, p: &Palette, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.35).min(200.0));
        ui.label(RichText::new(title).font(strong(17.0)).color(p.text));
        ui.label(RichText::new(hint).color(p.muted));
    });
}

/// Filled line without axes. Missing data stays blank. With `load`, `max` stands for a full
/// load and the line takes the colour of its height. Otherwise it is grey.
pub fn sparkline(ui: &Ui, p: &Palette, rect: Rect, points: &[Point], max: f32, load: bool) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let (p, max) = (*p, max.max(1e-6));
    let at = move |y: f32| if load { p.burn((rect.bottom() - y) / rect.height().max(1.0)) } else { p.muted };
    // Never draw more points than the area can show; keep the peak of each step.
    let step = (n as f32 / (rect.width() / 1.5).max(2.0)).ceil() as usize;
    let mut run: Vec<egui::Pos2> = Vec::new();
    let flush = |run: &mut Vec<egui::Pos2>| {
        if run.len() > 1 {
            let mut m = Mesh::default();
            for q in run.iter() {
                let i = m.vertices.len() as u32;
                let color = at(q.y).gamma_multiply(0.30);
                m.colored_vertex(*q, color);
                m.colored_vertex(pos2(q.x, rect.bottom()), color);
                if i > 0 {
                    m.add_triangle(i - 2, i - 1, i);
                    m.add_triangle(i - 1, i, i + 1);
                }
            }
            ui.painter().add(Shape::mesh(m));
            let stroke = PathStroke::new_uv(1.5, move |_, q| at(q.y));
            ui.painter().add(PathShape { points: std::mem::take(run), closed: false, fill: Color32::TRANSPARENT, stroke });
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
        // The lowest line stays inside the area.
        let y = rect.bottom() - 1.0 - (rect.height() - 2.0) * (v / max).clamp(0.0, 1.0);
        run.push(pos2(x.min(rect.right()), y));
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
