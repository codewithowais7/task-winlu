//! Small building blocks shared by the pages.

use super::icons::{self, Icon};
use super::motion;
use super::theme::{BODY, CARD, EDGE, INSET, PAD, Palette, ROUND, strong};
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

/// The surface of a card: a narrow shadow where it meets the page and a wide, faint one around it,
/// a fine rim, and in the dark some light on its upper edge.
fn surface(p: &Palette, rect: Rect) -> Shape {
    let rim = Stroke::new(1.0, p.border.gamma_multiply(0.75));
    let shade = |down, blur, dark, light| egui::Shadow {
        offset: [0, down],
        blur,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { dark } else { light }),
    };
    let mut shapes = vec![
        shade(3, 12, 90, 18).as_shape(rect, CARD).into(),
        shade(1, 3, 90, 26).as_shape(rect, CARD).into(),
        egui::epaint::RectShape::new(rect, CARD, p.card, rim, StrokeKind::Inside).into(),
    ];
    if p.dark {
        shapes.push(Shape::hline(rect.x_range().shrink(CARD), rect.top() + 0.5, Stroke::new(1.0, p.border.gamma_multiply(0.6))));
    }
    Shape::Vec(shapes)
}

/// Draws a card where one is needed.
pub fn card_at(ui: &Ui, p: &Palette, rect: Rect) {
    ui.painter().add(surface(p, rect));
}

/// Puts what belongs together on a card that is as wide as the page.
pub fn card<R>(ui: &mut Ui, margin: egui::Margin, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    let below = ui.painter().add(Shape::Noop);
    let r = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        add(ui)
    });
    ui.painter().set(below, surface(p, r.response.rect));
    r.inner
}

/// How many columns `n` equal things get when at most `most` fit: as many as possible without a
/// hole in the last row, or else with the smallest one.
pub fn even_cols(n: usize, most: usize) -> usize {
    let most = most.clamp(1, n.max(1));
    (most.div_ceil(2)..=most).rev().min_by_key(|c| n.next_multiple_of(*c) - n).unwrap_or(most)
}

/// Height of a card with one figure.
const TILE: f32 = 58.0;

/// A name, the number that matters and what is behind it in small type, such as "of how much".
pub type Figure = (&'static str, String, String);

/// The width does not follow the values, or the page would jump when one of them grows.
fn figure_cols(ui: &Ui, items: &[Figure]) -> usize {
    let least = if items.iter().any(|i| !i.2.is_empty()) { 150.0 } else { 116.0 };
    even_cols(items.len(), ((ui.available_width() + INSET) / (least + INSET)) as usize)
}

pub fn figures_height(ui: &Ui, items: &[Figure]) -> f32 {
    items.len().div_ceil(figure_cols(ui, items)) as f32 * (TILE + INSET) - INSET
}

/// The most important numbers of a page, large, each under its name and on a card of its own.
pub fn figures(ui: &mut Ui, p: &Palette, items: &[Figure]) {
    let cols = figure_cols(ui, items);
    let width = (ui.available_width() - INSET * (cols - 1) as f32) / cols as f32;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(INSET, INSET);
        for line in items.chunks(cols) {
            ui.horizontal(|ui| {
                for (name, value, rest) in line {
                    let (rect, r) = ui.allocate_exact_size(vec2(width, TILE), Sense::hover());
                    card_at(ui, p, rect);
                    let text = rect.shrink2(vec2(PAD, 8.0));
                    text_in(ui, text, Align2::LEFT_TOP, name, 12.0, p.muted);
                    let big = font_in(ui, text, Align2::LEFT_BOTTOM, value, FontId::proportional(19.0), p.text);
                    // On the same line as the large number, not at the same bottom.
                    let small = text.with_min_x(big.right()).with_max_y(text.bottom() - 2.0);
                    text_in(ui, small, Align2::LEFT_BOTTOM, rest, 12.5, p.muted);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name} {value}{rest}")));
                }
            });
        }
    });
}

/// Height of a line in a table of facts.
const LINE: f32 = 28.0;

/// Columns and their width in a table of facts. What it says decides how many there are.
fn table_cols(ui: &Ui, inner: f32, items: &[(&str, String)]) -> (usize, f32) {
    let wide = |s: &str| text_width(ui, s, FontId::proportional(12.5));
    let need = items.iter().map(|(k, v)| wide(k) + wide(v) + 20.0).fold(180.0, f32::max).min(330.0);
    let cols = used_cols(items.len(), (((inner + GAP) / (need + GAP)) as usize).clamp(1, 4));
    (cols, (inner - GAP * (cols - 1) as f32) / cols as f32)
}

/// How many of at most `most` columns get something when `n` things fill them one after the other.
fn used_cols(n: usize, most: usize) -> usize {
    let n = n.max(1);
    n.div_ceil(n.div_ceil(most))
}

pub fn table_height(ui: &Ui, items: &[(&str, String)]) -> f32 {
    let (cols, _) = table_cols(ui, ui.available_width() - 2.0 * EDGE, items);
    items.len().div_ceil(cols) as f32 * LINE + 2.0 * 6.0
}

/// What rarely changes, on one card: names on the left and values on the right of each column.
/// Reads downwards.
pub fn table(ui: &mut Ui, p: &Palette, items: &[(&str, String)]) {
    card(ui, egui::Margin::symmetric(EDGE as i8, 6), p, |ui| {
        let (cols, width) = table_cols(ui, ui.available_width(), items);
        let rows = items.len().div_ceil(cols);
        ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
        ui.spacing_mut().interact_size.y = LINE;
        for y in 0..rows {
            ui.horizontal(|ui| {
                for (k, v) in items.iter().skip(y).step_by(rows) {
                    let (rect, _) = ui.allocate_exact_size(vec2(width, LINE), Sense::hover());
                    if y > 0 {
                        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
                    }
                    let name = text_width(ui, k, FontId::proportional(12.5));
                    text_in(ui, rect, Align2::LEFT_CENTER, k, 12.5, p.muted);
                    let at = rect.with_min_x(rect.left() + name + 12.0);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(Layout::right_to_left(Align::Center)), |ui| {
                        ui.add(egui::Label::new(RichText::new(v).size(12.5).color(p.text)).truncate().selectable(true));
                    });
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
        ui.add(egui::Label::new(RichText::new(v).size(12.5).color(p.text)).truncate().selectable(true));
    });
}

/// Lets what goes on to the right of `rect` fade into the background there.
pub fn fade_right(ui: &Ui, rect: Rect, back: Color32) {
    let from = rect.right() - 20.0;
    let mut m = Mesh::default();
    for (x, color) in [(from, back.gamma_multiply(0.0)), (rect.right(), back)] {
        m.colored_vertex(pos2(x, rect.top()), color);
        m.colored_vertex(pos2(x, rect.bottom()), color);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    ui.painter().add(Shape::mesh(m));
}

/// Content with room on both sides: for the shadows of its cards, and so that a scroll bar at the
/// right edge does not cover it.
pub fn between<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(EDGE as i8, 0)).show(ui, add).inner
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
    ui.painter().rect(rect, 4.0, p.accent.gamma_multiply(0.06), Stroke::new(1.0, p.accent.gamma_multiply(0.28)), StrokeKind::Inside);
    trace(ui, p, rect.shrink(1.0), points, max);
}

/// The area below a line in a graph from `y.min` to `y.max`. It fades downwards: the higher the
/// line, the stronger the colour next to it.
pub fn below(line: &[egui::Pos2], y: egui::Rangef, color: Color32) -> Shape {
    let mut m = Mesh::default();
    for q in line {
        let i = m.vertices.len() as u32;
        let part = ((y.max - q.y) / y.span().max(1.0)).clamp(0.0, 1.0);
        m.colored_vertex(*q, color.gamma_multiply(0.12 + 0.26 * part));
        m.colored_vertex(pos2(q.x, y.max), color.gamma_multiply(0.04));
        if i > 0 {
            m.add_triangle(i - 2, i - 1, i);
            m.add_triangle(i - 1, i, i + 1);
        }
    }
    Shape::mesh(m)
}

/// The line of a small graph, and the area below it.
pub fn trace(ui: &Ui, p: &Palette, rect: Rect, points: &[Point], max: f32) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let max = max.max(1e-6);
    // Never draw more points than the area can show; keep the peak of each step.
    let step = (n as f32 / (rect.width() / 1.5).max(2.0)).ceil() as usize;
    let mut run: Vec<[egui::Pos2; 2]> = Vec::new();
    let flush = |run: &mut Vec<[egui::Pos2; 2]>| {
        if run.len() > 1 {
            let [line, peaks] = [0, 1].map(|i| run.iter().map(|q| q[i]).collect::<Vec<_>>());
            // Over a long time each point stands for minutes, and what was busy only for a moment
            // is gone from their averages. The highest values stay as a pale area behind them.
            if peaks != line {
                ui.painter().add(below(&peaks, rect.y_range(), p.accent.gamma_multiply(0.7)));
            }
            ui.painter().add(below(&line, rect.y_range(), p.accent));
            ui.painter().add(Shape::line(line, Stroke::new(1.2, p.accent)));
        }
        run.clear();
    };
    for (i, group) in points.chunks(step.max(1)).enumerate() {
        let top = |v: fn(&Point) -> f32| group.iter().map(v).filter(|v| !v.is_nan()).fold(f32::NAN, f32::max);
        let (v, peak) = (top(|q| q.avg), top(|q| q.max));
        if v.is_nan() {
            flush(&mut run);
            continue;
        }
        let x = rect.left() + rect.width() * (i * step) as f32 / (n - 1) as f32;
        // The lowest line stays inside the area.
        let y = |v: f32| rect.bottom() - 1.0 - (rect.height() - 2.0) * (v / max).clamp(0.0, 1.0);
        run.push([v, peak].map(|v| pos2(x.min(rect.right()), y(v))));
    }
    flush(&mut run);
}

/// One line of text. What does not fit in `rect` ends in "…". Returns whether all of it can be read.
pub fn text_in(ui: &Ui, rect: Rect, align: Align2, text: &str, size: f32, color: Color32) -> bool {
    let (at, whole) = line_in(ui, rect, align, text, FontId::proportional(size), color);
    whole && ui.clip_rect().x_range().contains(at.left()) && ui.clip_rect().x_range().contains(at.right())
}

/// Like [`text_in`], in any font. Returns where the text is.
pub fn font_in(ui: &Ui, rect: Rect, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    line_in(ui, rect, align, text, font, color).0
}

fn line_in(ui: &Ui, rect: Rect, align: Align2, text: &str, font: FontId, color: Color32) -> (Rect, bool) {
    // Large type needs less air between its letters.
    let tight = if font.size >= 20.0 { -0.3 } else { 0.0 };
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.sections.iter_mut().for_each(|s| s.format.extra_letter_spacing = tight);
    job.wrap = TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let at = align.anchor_size(align.pos_in_rect(&rect), galley.size());
    let whole = !galley.elided;
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(at.min, galley, color);
    (at, whole)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::config::Config;

    /// What is written on the screen, frame by frame, while the pointer rests on the text `on`.
    pub fn resting(on: &str, mut add: impl FnMut(usize, &mut Ui)) -> Vec<Vec<String>> {
        let ctx = egui::Context::default();
        let (mut goes_to, mut rests) = (None, false);
        let mut frame = |i: usize| {
            let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0));
            let mut input = egui::RawInput { time: Some(i as f64 / 30.0), screen_rect: Some(area), ..Default::default() };
            input.events.extend(goes_to.take().map(egui::Event::PointerMoved));
            let out = ctx.run_ui(input, |ui| add(i, ui));
            let text = |s: &egui::epaint::ClippedShape| match &s.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => None,
            };
            let texts: Vec<_> = out.shapes.iter().filter_map(text).collect();
            out.drop_without_applying_deltas();
            if !rests {
                goes_to = texts.iter().find(|t| t.0 == on).map(|t| t.1);
                rests = goes_to.is_some();
            }
            texts.into_iter().map(|t| t.0).collect()
        };
        (0..60).map(&mut frame).collect()
    }

    #[test]
    fn a_value_is_repeated_at_the_pointer_only_when_it_is_cut() {
        let p = Palette::pick(&Config::default(), true, None);
        let times = |v: &str, show: fn(&mut Ui, &Palette, &[(&str, String)])| {
            let items = [("Name", v.to_owned())];
            let seen = resting(v, |_, ui| {
                ui.set_max_width(240.0);
                show(ui, &p, &items);
            });
            seen[59].iter().filter(|t| *t == v).count()
        };
        let long = "a value that is much too long for the little room that it has in a table of facts";
        assert_eq!([long, "30.0 MB"].map(|v| times(v, table)), [2, 1], "in its place, and once more if that is not enough");
        assert_eq!([long, "30.0 MB"].map(|v| times(v, facts)), [2, 1]);
    }

    #[test]
    fn a_page_knows_how_tall_its_cards_get_before_it_draws_them() {
        let p = Palette::pick(&Config::default(), true, None);
        let facts: Vec<_> = (0..12).map(|i| ("A name", format!("{i} of something"))).collect();
        let tiles: Vec<Figure> = (0..9).map(|i| ("A name", i.to_string(), String::new())).collect();
        resting("A name", |_, ui| {
            crate::ui::theme::apply(ui.ctx(), &p, true);
            for n in 1..=12 {
                let r = ui.scope(|ui| table(ui, &p, &facts[..n])).response.rect;
                assert_eq!(r.height(), table_height(ui, &facts[..n]), "{n} facts");
            }
            for n in 1..=9 {
                let r = ui.scope(|ui| figures(ui, &p, &tiles[..n])).response.rect;
                assert_eq!(r.height(), figures_height(ui, &tiles[..n]), "{n} figures");
            }
        });
    }

    #[test]
    fn a_grid_has_no_hole_when_a_few_columns_less_avoid_it() {
        assert_eq!([(24, 7), (24, 9), (24, 6), (16, 7), (5, 5), (4, 9)].map(|(n, most)| even_cols(n, most)), [6, 8, 6, 4, 5, 4]);
        // Four in three columns take two rows, and with those only two columns.
        assert_eq!([(4, 3), (8, 3), (3, 4), (7, 3), (5, 4), (0, 3)].map(|(n, most)| used_cols(n, most)), [2, 3, 3, 3, 3, 1]);
        // Seven in rows of six would leave the last one alone.
        assert_eq!([(7, 6), (5, 4), (7, 7), (0, 3), (3, 0)].map(|(n, most)| even_cols(n, most)), [4, 3, 7, 1, 1]);
    }
}
