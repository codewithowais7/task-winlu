//! Small building blocks shared by the pages.

use super::icons::{self, Icon};
use super::motion;
use super::theme::{BODY, EDGE, PAD, Palette, ROUND, strong};
use crate::telemetry::history::Point;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Mesh, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

/// A ring around what the keyboard is on.
pub fn focus_ring(ui: &Ui, p: &Palette, r: &Response, rect: Rect, round: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect, round, Stroke::new(2.0, p.accent.gamma_multiply(0.8)), StrokeKind::Outside);
    }
}

/// How far a control is hovered and how far it is pressed, both from 0 to 1.
pub fn touch(ui: &Ui, r: &Response) -> (f32, f32) {
    let on = ui.is_enabled();
    let hot = motion::blend(ui.ctx(), r.id.with("hot"), on && r.hovered());
    (hot, motion::blend(ui.ctx(), r.id.with("down"), on && r.is_pointer_button_down_on()))
}

pub fn icon_button(ui: &mut Ui, p: &Palette, icon: Icon, tip: &str) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
    icon_at(ui, p, rect, icon, tip)
}

/// A button that is only an icon, in a place that is known already.
pub fn icon_at(ui: &mut Ui, p: &Palette, rect: Rect, icon: Icon, tip: &str) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(("icon", tip)), Sense::click());
    let (hot, down) = touch(ui, &r);
    ui.painter().rect_filled(rect, ROUND, p.raised.gamma_multiply(hot));
    focus_ring(ui, p, &r, rect, ROUND);
    let size = (rect.height() * 0.5).clamp(12.0, 17.0);
    let color = p.text.gamma_multiply((0.82 + 0.18 * hot) * (1.0 - 0.3 * down));
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(size, size)), icon, color);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_text(tip)
}

/// Something that can be done, above a page: an icon and its name, without a box of its own.
pub fn action(ui: &mut Ui, p: &Palette, icon: Icon, label: &str) -> Response {
    let on = ui.is_enabled();
    let font = FontId::proportional(13.0);
    let (rect, r) = ui.allocate_exact_size(vec2(text_width(ui, label, font.clone()) + 46.0, 32.0), Sense::click());
    let (hot, down) = touch(ui, &r);
    ui.painter().rect_filled(rect, ROUND, p.raised.gamma_multiply(hot));
    let color = if on { p.text.gamma_multiply(1.0 - 0.3 * down) } else { p.muted.gamma_multiply(0.6) };
    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(16.0, 16.0)), icon, color);
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, label, font, color);
    focus_ring(ui, p, &r, rect, ROUND);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    r
}

pub fn button(ui: &mut Ui, p: &Palette, label: &str) -> Response {
    press(ui, p, label, false)
}

/// The one button that does what the page is for.
pub fn main_button(ui: &mut Ui, p: &Palette, label: &str) -> Response {
    press(ui, p, label, true)
}

fn press(ui: &mut Ui, p: &Palette, label: &str, main: bool) -> Response {
    let on = ui.is_enabled();
    let font = FontId::proportional(BODY);
    let size = vec2(text_width(ui, label, font.clone()) + 2.0 * PAD, 30.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let (hot, down) = touch(ui, &r);
    let (fill, text) = if main && on {
        (p.accent.lerp_to_gamma(p.bg, 0.10 * hot + 0.12 * down), p.on_accent)
    } else {
        (p.raised.lerp_to_gamma(p.hover, hot), if on { p.text } else { p.muted.gamma_multiply(0.75) })
    };
    ui.painter().rect_filled(rect, ROUND, fill);
    if !main {
        ui.painter().rect_stroke(rect, ROUND, Stroke::new(1.0, p.border.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, text.gamma_multiply(1.0 - 0.25 * down));
    focus_ring(ui, p, &r, rect, ROUND);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    r
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

/// A few words of which one is chosen, with a thumb that slides to it. Returns true when the
/// choice changed.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, p: &Palette, value: &mut T, options: &[(T, &str)]) -> bool {
    const HEIGHT: f32 = 28.0;
    const MARGIN: f32 = 2.0;
    let font = FontId::proportional(12.5);
    let widths: Vec<f32> = options.iter().map(|o| text_width(ui, o.1, font.clone()) + 22.0).collect();
    let (rect, all) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 2.0 * MARGIN, HEIGHT), Sense::hover());
    let mut x = rect.left() + MARGIN;
    let cells: Vec<(Rect, Response)> = widths
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(*w, HEIGHT)).shrink2(vec2(0.0, MARGIN));
            x += w;
            (cell, ui.interact(cell, all.id.with(i), Sense::click()))
        })
        .collect();
    let mut changed = false;
    for ((v, _), (_, r)) in options.iter().zip(&cells) {
        if r.clicked() && value != v {
            *value = *v;
            changed = true;
        }
    }
    ui.painter().rect_filled(rect, ROUND, p.raised);
    if let Some(on) = options.iter().position(|o| o.0 == *value) {
        let goal = cells[on].0;
        let [left, right] = motion::glide(ui.ctx(), all.id.with("thumb"), on, [goal.left(), goal.right()]);
        let thumb = Rect::from_min_max(pos2(left, goal.top()), pos2(right, goal.bottom()));
        let shadow = egui::Shadow { offset: [0, 1], blur: 3, spread: 0, color: Color32::from_black_alpha(50) };
        ui.painter().add(shadow.as_shape(thumb, ROUND - MARGIN));
        ui.painter().rect_filled(thumb, ROUND - MARGIN, p.thumb);
    }
    for ((v, label), (cell, r)) in options.iter().zip(&cells) {
        let on = v == value;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
        let lit = motion::blend(ui.ctx(), r.id.with("lit"), on || r.hovered());
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, font.clone(), p.muted.lerp_to_gamma(p.text, lit));
        focus_ring(ui, p, r, *cell, ROUND - MARGIN);
    }
    changed
}

pub fn toggle(ui: &mut Ui, p: &Palette, on: bool, label: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(36.0, 18.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, label));
    let t = motion::blend(ui.ctx(), r.id, on);
    let (hot, down) = touch(ui, &r);
    let on = ui.is_enabled();
    let track = if on { p.raised.lerp_to_gamma(p.accent, t) } else { p.raised.lerp_to_gamma(p.hover, t) };
    ui.painter().rect_filled(rect, 9.0, track);
    // Off, it is only an outline.
    ui.painter().rect_stroke(rect, 9.0, Stroke::new(1.0, p.muted.gamma_multiply(if on { 0.8 * (1.0 - t) } else { 0.3 })), StrokeKind::Inside);
    // The knob grows under the pointer and stretches towards where it will go while it is held.
    let height = 11.0 + 1.5 * hot;
    let size = vec2(height + 3.0 * down, height);
    let x = egui::lerp(rect.left() + 3.5..=rect.right() - 3.5 - size.x, t);
    let knob = Rect::from_min_size(pos2(x, rect.center().y - height / 2.0), size);
    let color = if on { p.muted.lerp_to_gamma(p.on_accent, t) } else { p.muted.gamma_multiply(0.5) };
    // Not moved to whole pixels, or it would not be quite round at some sizes of the display.
    ui.painter().add(egui::epaint::RectShape::filled(knob, height / 2.0, color).with_round_to_pixels(false));
    focus_ring(ui, p, &r, rect, 9.0);
    r
}

/// The veil over a row of a table that is chosen or under the pointer.
pub fn row_veil(p: &Palette, selected: bool, hovered: bool) -> Color32 {
    match (selected, hovered) {
        (true, _) => p.selected(),
        (_, true) => p.raised.gamma_multiply(0.8),
        _ => Color32::TRANSPARENT,
    }
}

/// Draws that veil from the first cell of the row. It spans `page`, the table as far as it is on
/// screen.
pub fn row_back(ui: &Ui, page: Rect, veil: Color32) {
    if veil == Color32::TRANSPARENT {
        return;
    }
    // It reaches over the other cells, so the bounds of the first one do not hold.
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(Rect::from_x_y_ranges(page.x_range(), ui.clip_rect().y_range()));
    painter.rect_filled(Rect::from_x_y_ranges(page.x_range(), ui.max_rect().y_range()), 0.0, veil);
}

/// The small arrow at the top of the column that the rows are sorted by.
pub fn sort_mark(ui: &Ui, p: &Palette, all: Rect, down: bool) {
    let at = Rect::from_center_size(pos2(all.center().x, all.top() + 7.0), vec2(9.0, 9.0));
    icons::paint(ui.painter(), at, Icon::Fold(if down { 1.0 } else { -1.0 }), p.muted);
}

fn figure_cols(ui: &Ui) -> usize {
    ((ui.available_width() / 132.0) as usize).clamp(2, 8)
}

pub fn figures_height(ui: &Ui, n: usize) -> f32 {
    n.div_ceil(figure_cols(ui)) as f32 * 52.0
}

/// The most important numbers of a page, large and each under its name.
pub fn figures(ui: &mut Ui, p: &Palette, items: &[(&str, String)]) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
        let cols = figure_cols(ui);
        let width = ui.available_width() / cols as f32;
        for line in items.chunks(cols) {
            ui.horizontal(|ui| {
                for (name, value) in line {
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 42.0), Sense::hover());
                    let text = rect.with_max_x(rect.right() - 8.0);
                    text_in(ui, text, Align2::LEFT_TOP, name, 12.0, p.muted);
                    // Two values on one line need smaller type.
                    let size = if value.chars().count() > 12 { 14.0 } else { 19.0 };
                    text_in(ui, text, Align2::LEFT_BOTTOM, value, size, p.text);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name} {value}")));
                }
            });
        }
    });
}

/// Space between two columns of facts.
const GAP: f32 = 32.0;

fn fact_cols(ui: &Ui) -> usize {
    (((ui.available_width() + GAP) / (208.0 + GAP)) as usize).clamp(1, 4)
}

pub fn facts_height(ui: &Ui, n: usize) -> f32 {
    n.div_ceil(fact_cols(ui)) as f32 * 24.0
}

/// Name and value on one line, in as many columns as fit. Reads downwards.
pub fn facts(ui: &mut Ui, p: &Palette, items: &[(&str, String)]) {
    let cols = fact_cols(ui);
    let width = (ui.available_width() - GAP * (cols - 1) as f32) / cols as f32;
    let rows = items.len().div_ceil(cols);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
        for y in 0..rows {
            ui.horizontal(|ui| {
                for (k, v) in items.iter().skip(y).step_by(rows) {
                    ui.allocate_ui(vec2(width, 24.0), |ui| fact(ui, p, k, v, width));
                }
            });
        }
    });
}

fn fact(ui: &mut Ui, p: &Palette, k: &str, v: &str, width: f32) {
    ui.set_min_size(vec2(width, 24.0));
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        // Every value starts at the same place, right after the names.
        let (name, _) = ui.allocate_exact_size(vec2(132.0_f32.min(width * 0.56), 24.0), Sense::hover());
        text_in(ui, name, Align2::LEFT_CENTER, k, 12.5, p.muted);
        ui.add(egui::Label::new(RichText::new(v).size(12.5).color(p.text)).truncate().selectable(true)).on_hover_text(v);
    });
}

/// Content that ends before the right edge, so that a scroll bar at the edge does not cover it.
pub fn beside_bar<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().inner_margin(egui::Margin { right: EDGE as i8, ..egui::Margin::ZERO }).show(ui, add).inner
}

pub fn empty(ui: &mut Ui, p: &Palette, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.35).min(200.0));
        ui.label(RichText::new(title).font(strong(16.0)).color(p.text));
        ui.label(RichText::new(hint).color(p.muted));
    });
}

/// A small graph in a thin frame, without axes. Missing data stays blank. `max` is at its top.
pub fn sparkline(ui: &Ui, p: &Palette, rect: Rect, points: &[Point], max: f32) {
    ui.painter().rect(rect, 2.0, p.accent.gamma_multiply(0.05), Stroke::new(1.0, p.accent.gamma_multiply(0.35)), StrokeKind::Inside);
    let rect = rect.shrink(1.0);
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
                m.colored_vertex(*q, p.accent.gamma_multiply(0.20));
                m.colored_vertex(pos2(q.x, rect.bottom()), p.accent.gamma_multiply(0.08));
                if i > 0 {
                    m.add_triangle(i - 2, i - 1, i);
                    m.add_triangle(i - 1, i, i + 1);
                }
            }
            ui.painter().add(Shape::mesh(m));
            ui.painter().add(Shape::line(std::mem::take(run), Stroke::new(1.2, p.accent)));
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
    // Large type needs less air between its letters.
    let tight = if font.size >= 20.0 { -0.3 } else { 0.0 };
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.sections.iter_mut().for_each(|s| s.format.extra_letter_spacing = tight);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let at = align.anchor_size(align.pos_in_rect(&rect), galley.size());
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(at.min, galley, color);
    at
}
