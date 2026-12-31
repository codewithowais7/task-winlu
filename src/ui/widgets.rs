//! Small building blocks shared by the pages.

use super::icons::{self, Icon};
use super::motion;
use super::theme::{BODY, EDGE, INSET, PAD, Palette, ROUND, strong};
use crate::telemetry::history::Point;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Mesh, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use eframe::epaint::{PathShape, PathStroke};

/// A ring around what the keyboard is on.
fn focus_ring(ui: &Ui, p: &Palette, r: &Response, rect: Rect, round: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect, round, Stroke::new(2.5, p.accent.gamma_multiply(0.55)), StrokeKind::Outside);
    }
}

/// How far a control is hovered and how far it is pressed, both from 0 to 1.
fn touch(ui: &Ui, r: &Response) -> (f32, f32) {
    let on = ui.is_enabled();
    let hot = motion::blend(ui.ctx(), r.id.with("hot"), on && r.hovered());
    (hot, motion::blend(ui.ctx(), r.id.with("down"), on && r.is_pointer_button_down_on()))
}

pub fn icon_button(ui: &mut Ui, p: &Palette, icon: Icon, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let (hot, down) = touch(ui, &r);
    ui.painter().rect_filled(rect.shrink(down), ROUND, p.hover.gamma_multiply(hot));
    focus_ring(ui, p, &r, rect, ROUND);
    icons::paint(ui.painter(), rect.shrink(6.0 + down * 0.5), icon, p.muted.lerp_to_gamma(p.text, hot));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_text(tip)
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
    let font = if main { strong(BODY) } else { FontId::proportional(BODY) };
    let size = vec2(text_width(ui, label, font.clone()) + 2.0 * PAD, 28.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let (hot, down) = touch(ui, &r);
    let (fill, text) = if main && on {
        (p.accent.lerp_to_gamma(p.bg, 0.10 * hot + 0.12 * down), p.on_accent)
    } else {
        (p.raised.lerp_to_gamma(p.hover, hot), if on { p.text } else { p.muted.gamma_multiply(0.75) })
    };
    // It gives way a little under the finger.
    let face = rect.shrink2(vec2(down * 1.5, down));
    ui.painter().rect_filled(face, ROUND, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, text);
    focus_ring(ui, p, &r, rect, ROUND);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    r
}

/// The pages of the app. A highlight slides to the one that is open. Returns the one clicked.
pub fn tabs(ui: &mut Ui, p: &Palette, names: &[&str], open: usize, pad: f32) -> Option<usize> {
    const HEIGHT: f32 = 30.0;
    let font = strong(BODY);
    let at: Vec<(Rect, Response)> = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let width = text_width(ui, name, font.clone()) + 2.0 * pad;
            let (rect, r) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, i == open, *name));
            (rect, r.on_hover_text(format!("{name} ({})", i + 1)))
        })
        .collect();
    let goal = at.get(open)?.0;
    let [left, right] = motion::glide(ui.ctx(), ui.scope_id().with("open tab"), open, [goal.left(), goal.right()]);
    let mark = Rect::from_min_max(pos2(left, goal.top()), pos2(right, goal.bottom()));
    ui.painter().rect_filled(mark, ROUND + 1.0, p.hover);
    let mut clicked = None;
    for (i, (rect, r)) in at.iter().enumerate() {
        let (hot, _) = touch(ui, r);
        let lit = motion::blend(ui.ctx(), r.id.with("lit"), i == open).max(hot);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, names[i], font.clone(), p.muted.lerp_to_gamma(p.text, lit));
        focus_ring(ui, p, r, *rect, ROUND + 1.0);
        if r.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

/// A few words of which one is chosen, with a thumb that slides to it. Returns true when the
/// choice changed.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, p: &Palette, value: &mut T, options: &[(T, &str)]) -> bool {
    const HEIGHT: f32 = 26.0;
    const MARGIN: f32 = 2.0;
    let font = FontId::proportional(13.0);
    let widths: Vec<f32> = options.iter().map(|o| text_width(ui, o.1, font.clone()) + 20.0).collect();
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
    let (rect, r) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, label));
    let t = motion::blend(ui.ctx(), r.id, on);
    let (_, down) = touch(ui, &r);
    let on = ui.is_enabled();
    let track = if on { p.hover.lerp_to_gamma(p.accent, t) } else { p.raised };
    ui.painter().rect_filled(rect, 11.0, track);
    // The knob stretches towards where it will go while it is held.
    let size = vec2(18.0 + 4.0 * down, 18.0);
    let x = egui::lerp(rect.left() + 2.0..=rect.right() - 2.0 - size.x, t);
    let knob = Rect::from_min_size(pos2(x, rect.top() + 2.0), size);
    if on {
        let shadow = egui::Shadow { offset: [0, 1], blur: 3, spread: 0, color: Color32::from_black_alpha(60) };
        ui.painter().add(shadow.as_shape(knob, 9.0));
    }
    let off = if p.dark { p.muted } else { Color32::WHITE };
    let color = if on { off.lerp_to_gamma(p.on_accent, t) } else { p.panel.lerp_to_gamma(p.muted, 0.35) };
    // Not moved to whole pixels, or it would not be quite round at some sizes of the display.
    ui.painter().add(egui::epaint::RectShape::filled(knob, 9.0, color).with_round_to_pixels(false));
    focus_ring(ui, p, &r, rect, 11.0);
    r
}

/// The highlight behind a row of a table, drawn from its first cell. It spans `page`, the table
/// as far as it is on screen, so that both of its ends are always seen.
pub fn row_back(ui: &Ui, p: &Palette, page: Rect, selected: bool, hovered: bool) {
    let fill = match (selected, hovered) {
        (true, _) => p.selected(),
        (_, true) => p.raised.gamma_multiply(0.75),
        _ => return,
    };
    let row = Rect::from_x_y_ranges(page.x_range(), ui.max_rect().y_range()).shrink2(vec2(INSET, 0.0));
    // It reaches over the other cells, so the bounds of the first one do not hold.
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(Rect::from_x_y_ranges(page.x_range(), ui.clip_rect().y_range()));
    painter.rect_filled(row, ROUND, fill);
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
                    ui.allocate_ui(vec2(width, 28.0), |ui| fact(ui, p, k, v, width));
                }
            });
        }
    });
}

fn fact(ui: &mut Ui, p: &Palette, k: &str, v: &str, width: f32) {
    ui.set_min_size(vec2(width, 28.0));
    let rect = ui.max_rect();
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border));
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(k).color(p.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(v).color(p.text)).truncate().selectable(true)).on_hover_text(v);
        });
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
                // The area fades out towards its foot.
                m.colored_vertex(*q, at(q.y).gamma_multiply(0.38));
                m.colored_vertex(pos2(q.x, rect.bottom()), at(q.y).gamma_multiply(0.06));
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
