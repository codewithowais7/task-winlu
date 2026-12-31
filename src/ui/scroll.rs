//! Lists that stretch at their end and spring back.
//!
//! egui knows how to do this, but only when it is told that fingers are on a touchpad. Windows
//! and Linux never say so: every wheel event arrives as "unknown", which stops hard at the edge.
//! Here each event gets the kind it most likely has.

use eframe::egui::containers::scroll_area::ScrollAreaOutput;
use eframe::egui::{Context, Event, MouseWheelSource, RawInput, Ui};
use std::collections::VecDeque;
use std::time::Duration;

/// Without a new event for this long, a scroll movement is over. egui uses the same time.
const PAUSE: f64 = 0.15;
/// The speed is compared over three slices of time, each as long as this.
const SLICE: f64 = 0.05;
/// When the speed fell to this part of what it was two slices earlier, the fingers are gone and
/// the system lets the movement run out.
const FADED: f32 = 0.65;
/// How closely a list follows when it is pulled from its very end.
const PULL: f32 = 0.3;

#[derive(Default)]
pub struct Wheel {
    /// When something scrolled and how far, for the last three slices.
    steps: VecDeque<(f64, f32)>,
    fading: bool,
}

impl Wheel {
    /// Says for every wheel event whether something still pulls or the movement only runs out.
    pub fn name(&mut self, ctx: &Context, input: &mut RawInput) {
        let now = input.time.unwrap_or_else(|| ctx.input(|i| i.time));
        for e in &mut input.events {
            if let Event::MouseWheel { delta, source, .. } = e
                && *source == MouseWheelSource::Unknown
            {
                *source = self.kind(now, delta.x + delta.y);
            }
        }
    }

    /// Single steps say little, because Windows joins some of them and not others. The speed over
    /// a short time is steady while fingers pull, and only falls once they are gone.
    fn kind(&mut self, now: f64, step: f32) -> MouseWheelSource {
        if self.steps.back().is_some_and(|(t, s)| now - t > PAUSE || s * step < 0.0) {
            self.steps.clear();
            self.fading = false;
        }
        self.steps.push_back((now, step));
        self.steps.retain(|(t, _)| now - t < 3.0 * SLICE);
        let mut way = [0.0; 3];
        for (t, s) in &self.steps {
            way[(((now - t) / SLICE) as usize).min(2)] += s.abs();
        }
        let [new, mid, old] = way;
        self.fading = if self.fading { new <= mid * 1.15 || new <= old * 0.9 } else { new <= mid && mid <= old && new < old * FADED };
        if self.fading { MouseWheelSource::Momentum } else { MouseWheelSource::Trackpad }
    }
}

/// Draws once more when a scroll movement is over. Without it a stretched list would stay as it
/// is until something else happens.
pub fn wake(ctx: &Context) {
    if ctx.input(|i| i.is_scrolling()) {
        let rest = PAUSE + 0.005 - f64::from(ctx.input(|i| i.time_since_last_scroll()));
        ctx.request_repaint_after(Duration::from_secs_f64(rest.max(0.0)));
    }
}

/// Lets a list inside another scroll area stretch when it already rests at its end. egui offers
/// such a movement to the outer area, which cannot use it. Returns the offset that the list
/// needs in the next frame. From there on egui stretches it by itself.
pub fn pull<R>(ui: &Ui, out: &ScrollAreaOutput<R>) -> Option<f32> {
    let room = out.content_size.y - out.inner_rect.height();
    let (delta, source) = ui.input(|i| (-i.smooth_scroll_delta().y, i.scroll_source()));
    let wanted = delta != 0.0 && source == Some(MouseWheelSource::Trackpad);
    if room <= 0.0 || !wanted || !ui.spacing().scroll.kinetic.rubber_band || !ui.rect_contains_pointer(out.inner_rect) {
        return None;
    }
    let end = if delta < 0.0 { 0.0 } else { room };
    if (out.state.unclamped_offset().y - end).abs() >= 0.5 {
        return None;
    }
    ui.ctx().request_repaint();
    Some(end + delta * PULL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, MouseWheelUnit, Pos2, Rect, ScrollArea, TouchPhase, pos2, vec2};

    const ROOM: f32 = 1700.0;

    /// Runs one frame of a 300 point high list with 2000 points of content. Returns its offset.
    fn frame(ctx: &Context, wheel: &mut Wheel, pulled: &mut Option<f32>, time: f64, lines: f32, nested: bool) -> f32 {
        let mut input = RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            events: vec![Event::PointerMoved(pos2(100.0, 100.0))],
            ..Default::default()
        };
        if lines != 0.0 {
            input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, lines),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
        }
        wheel.name(ctx, &mut input);
        let mut offset = 0.0;
        let out = ctx.run_ui(input, |ui| {
            ui.set_clip_rect(ui.ctx().content_rect());
            let mut list = |ui: &mut Ui| {
                let mut area = ScrollArea::vertical().auto_shrink(false).max_height(300.0);
                if let Some(y) = pulled.take() {
                    area = area.vertical_scroll_offset(y);
                }
                let out = area.show(ui, |ui| ui.allocate_space(vec2(100.0, 2000.0)));
                *pulled = pull(ui, &out);
                offset = out.state.unclamped_offset().y;
            };
            let area = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
            ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(area), |ui| {
                if nested { ScrollArea::horizontal().show(ui, list).inner } else { list(ui) }
            });
        });
        out.drop_without_applying_deltas();
        offset
    }

    /// Scrolls with `lines` per step. Returns the furthest offset and the one long after.
    fn scroll(lines: f32, steps: usize, nested: bool, start_at_end: bool) -> (f32, f32) {
        let (ctx, mut wheel, mut pulled, mut time) = (Context::default(), Wheel::default(), None, 0.0);
        let mut run = |lines: f32, frames: usize| {
            let mut far = 0.0_f32;
            for i in 0..frames {
                time += 1.0 / 60.0;
                let offset = frame(&ctx, &mut wheel, &mut pulled, time, if i % 4 == 0 { lines } else { 0.0 }, nested);
                let beyond = if lines > 0.0 { -offset } else { offset - ROOM };
                far = far.max(beyond);
                if i + 1 == frames {
                    return (far, offset);
                }
            }
            (far, 0.0)
        };
        run(0.0, 4);
        if start_at_end {
            run(-8.0, 60);
            run(0.0, 120);
        }
        let far = run(lines, steps * 4).0;
        (far, run(0.0, 120).1)
    }

    #[test]
    fn a_list_stretches_at_both_ends_and_springs_back() {
        for nested in [false, true] {
            let (top, rest) = scroll(1.0, 4, nested, false);
            assert!((5.0..100.0).contains(&top), "nested {nested}: stretched {top} at the top");
            assert_eq!(rest, 0.0, "nested {nested}: back at the top");
            let (bottom, rest) = scroll(-1.0, 4, nested, true);
            assert!((5.0..100.0).contains(&bottom), "nested {nested}: stretched {bottom} at the bottom");
            assert_eq!(rest, ROOM, "nested {nested}: back at the bottom");
        }
    }

    #[test]
    fn stretching_gets_harder_the_further_it_goes() {
        let (few, _) = scroll(1.0, 4, false, false);
        let (many, _) = scroll(1.0, 40, false, false);
        assert!(many > few && many < 100.0, "{few} then {many}");
    }

    /// A flick on a real touchpad, as Windows 11 reported it: milliseconds and lines.
    const FLICK: &[(u32, f32)] = &[(0, 4.04), (6, 1.94), (12, 2.39), (18, 2.61), (54, 3.71), (73, 3.72), (97, 4.30), (115, 3.34), (139, 4.01), (157, 2.79), (176, 2.64), (200, 3.17), (218, 1.98), (236, 1.80), (260, 1.94), (279, 1.25), (303, 1.37), (321, 0.84), (339, 0.70), (363, 0.66), (382, 0.37), (400, 0.26), (424, 0.23), (442, 0.11)];

    fn last_kind(steps: impl Iterator<Item = (f64, f32)>) -> MouseWheelSource {
        let mut w = Wheel::default();
        steps.map(|(t, s)| w.kind(1.0 + t, s)).last().unwrap()
    }

    #[test]
    fn a_movement_that_runs_out_is_told_from_one_that_pulls() {
        let flick = || FLICK.iter().map(|(ms, s)| (f64::from(*ms) / 1000.0, *s));
        assert_eq!(last_kind(flick()), MouseWheelSource::Momentum);
        assert_eq!(last_kind(flick().take(4)), MouseWheelSource::Trackpad, "the fingers are still there");
        // Fingers that pull steadily, with some steps joined into one.
        let steady = (0..90).filter(|i| i % 3 != 1).map(|i| (f64::from(i) * 0.008, if i % 3 == 0 { 0.3 } else { 0.62 }));
        assert_eq!(last_kind(steady), MouseWheelSource::Trackpad);
        // A mouse wheel that is turned slowly.
        assert_eq!(last_kind((0..9).map(|i| (f64::from(i) * 0.1, 1.0))), MouseWheelSource::Trackpad);
        // After a flick, fingers that push again or the other way.
        let again = flick().chain((1..12).map(|i| (0.45 + f64::from(i) * 0.01, 1.5)));
        assert_eq!(last_kind(again), MouseWheelSource::Trackpad);
        assert_eq!(last_kind(flick().chain([(0.46, -0.1)])), MouseWheelSource::Trackpad);
    }

    #[test]
    fn a_stretched_list_is_drawn_again_when_the_movement_is_over() {
        let ctx = Context::default();
        let mut wheel = Wheel::default();
        let mut delay = |time: f64, lines: f32| {
            let mut input = RawInput { time: Some(time), ..Default::default() };
            if lines != 0.0 {
                let (unit, phase) = (MouseWheelUnit::Line, TouchPhase::Move);
                input.events.push(Event::MouseWheel { unit, delta: vec2(0.0, lines), phase, source: MouseWheelSource::Unknown, modifiers: Modifiers::NONE });
            }
            wheel.name(&ctx, &mut input);
            let out = ctx.run_ui(input, |ui| wake(ui.ctx()));
            let delay = out.viewport_output.values().map(|v| v.repaint_delay).min();
            out.drop_without_applying_deltas();
            delay.unwrap()
        };
        delay(0.0, 0.01);
        assert!(delay(0.05, 0.0) <= Duration::from_millis(110), "wakes up in time");
        delay(0.30, 0.0);
        assert!(delay(0.35, 0.0) > Duration::from_secs(1), "and then rests");
    }
}
