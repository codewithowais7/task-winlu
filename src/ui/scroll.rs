//! Lists that stretch at their end and spring back.
//!
//! egui knows how to do this, but only when it is told that fingers are on a touchpad. Windows
//! and Linux never say so: every wheel event arrives as "unknown", which stops hard at the edge.
//! Here each event gets the kind it most likely has.
//!
//! Wayland says at least when fingers start and stop to scroll. On the other hand it leaves it to
//! the programs to let a list run out after a flick, which Windows and macOS do by themselves.

use eframe::egui::containers::scroll_area::ScrollAreaOutput;
use eframe::egui::{Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, TouchPhase, Ui, Vec2};
use std::collections::VecDeque;
use std::time::Duration;

/// Without a new event for this long, a scroll movement is over. egui uses the same time.
const PAUSE: f64 = 0.15;
/// The same for fingers that rest on the touchpad where the system says when they leave.
const RESTING: f64 = 1.0;
/// The speed is compared over three slices of time, each as long as this.
const SLICE: f64 = 0.05;
/// When the speed fell to this part of what it was two slices earlier, the fingers are gone and
/// the system lets the movement run out.
const FADED: f32 = 0.65;
/// How closely a list follows when it is pulled from its very end.
const PULL: f32 = 0.3;
/// Fingers that leave faster than this, in points per second, let the list run on.
const FLICK: f32 = 120.0;
/// Time constant of the speed of a list that runs on, in seconds.
const RUN_OUT: f32 = 0.325;
/// Below this speed it stands still.
const STILL: f32 = 8.0;

#[derive(Default)]
pub struct Wheel {
    /// When something scrolled and how far, for the last three slices.
    steps: VecDeque<(f64, Vec2)>,
    fading: bool,
    /// Between the first and the last event of fingers. Only Wayland tells.
    touch: bool,
    run: Option<Run>,
}

/// A list that runs on after a flick.
struct Run {
    speed: Vec2,
    time: f64,
    pointer: Option<Pos2>,
}

impl Wheel {
    /// Says for every wheel event whether something still pulls or the movement only runs out.
    pub fn name(&mut self, ctx: &Context, input: &mut RawInput) {
        let now = input.time.unwrap_or_else(|| ctx.input(|i| i.time));
        self.run_on(now, &mut input.events);
        for e in &mut input.events {
            let Event::MouseWheel { delta, phase, source, modifiers, .. } = e else { continue };
            if *source != MouseWheelSource::Unknown {
                continue;
            }
            if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                self.touch = false;
                let speed = self.speed(now, ctx.input(|i| i.time)).filter(|_| *phase == TouchPhase::End && modifiers.is_none());
                self.steps.clear();
                if let Some(speed) = speed {
                    // For egui the movement goes on.
                    (*phase, *source) = (TouchPhase::Move, MouseWheelSource::Momentum);
                    self.run = Some(Run { speed, time: now, pointer: ctx.input(|i| i.pointer.latest_pos()) });
                }
                continue;
            }
            let kind = self.kind(now, *delta);
            self.touch |= *phase == TouchPhase::Start;
            *source = if self.touch { MouseWheelSource::Trackpad } else { kind };
        }
    }

    /// Single steps say little, because Windows joins some of them and not others. The speed over
    /// a short time is steady while fingers pull, and only falls once they are gone.
    fn kind(&mut self, now: f64, step: Vec2) -> MouseWheelSource {
        let along = |v: Vec2| v.x + v.y;
        if let Some((t, s)) = self.steps.back() {
            self.touch &= now - t < RESTING;
            if now - t > PAUSE || along(*s) * along(step) < 0.0 {
                self.steps.clear();
                self.fading = false;
            }
        }
        self.steps.push_back((now, step));
        self.steps.retain(|(t, _)| now - t < 3.0 * SLICE);
        let mut way = [0.0; 3];
        for (t, s) in &self.steps {
            way[(((now - t) / SLICE) as usize).min(2)] += along(*s).abs();
        }
        let [new, mid, old] = way;
        self.fading = if self.fading { new <= mid * 1.15 || new <= old * 0.9 } else { new <= mid && mid <= old && new < old * FADED };
        if self.fading { MouseWheelSource::Momentum } else { MouseWheelSource::Trackpad }
    }

    /// How fast the fingers were when they left. Nothing if they rested before, or were slow.
    /// `before` is the time of the frame before this one.
    fn speed(&self, now: f64, before: f64) -> Option<Vec2> {
        let last = self.steps.back()?.0;
        // A slow computer needs longer than a slice for a single frame. That is no rest.
        let rested = now - last >= SLICE && last < before;
        let recent = || self.steps.iter().filter(|(t, _)| last - t < 2.0 * SLICE);
        // The way of the first step was covered before its time.
        let first = recent().next()?.0;
        let way = recent().filter(|(t, _)| *t > first).fold(Vec2::ZERO, |sum, (_, s)| sum + *s);
        let speed = way / (last - first).max(0.001) as f32;
        (!rested && speed.length() > FLICK).then_some(speed)
    }

    /// Adds the next step of a list that runs on. Anything else that the user does ends it.
    fn run_on(&mut self, now: f64, events: &mut Vec<Event>) {
        let Some(run) = &mut self.run else { return };
        // The pointer may shake a little when the fingers leave.
        let other = |e: &Event| match e {
            Event::PointerMoved(at) => run.pointer.is_none_or(|p| p.distance(*at) > 12.0),
            Event::MouseMoved(_) => false,
            _ => true,
        };
        let slower = run.speed * (-(now - run.time) as f32 / RUN_OUT).exp();
        let over = slower.length() < STILL || events.iter().any(other);
        let (phase, delta) = if over { (TouchPhase::End, Vec2::ZERO) } else { (TouchPhase::Move, (run.speed - slower) * RUN_OUT) };
        (run.speed, run.time) = (slower, now);
        if over {
            self.run = None;
        }
        let (unit, source, modifiers) = (MouseWheelUnit::Point, MouseWheelSource::Momentum, Modifiers::NONE);
        events.insert(0, Event::MouseWheel { unit, delta, phase, source, modifiers });
    }

    /// Draws once more when a scroll movement is over. Without it a stretched list would stay as it
    /// is until something else happens.
    pub fn wake(&self, ctx: &Context) {
        if ctx.input(|i| i.is_scrolling()) {
            let over = if self.touch { RESTING } else { PAUSE };
            let rest = over + 0.005 - f64::from(ctx.input(|i| i.time_since_last_scroll()));
            ctx.request_repaint_after(Duration::from_secs_f64(rest.max(0.0)));
        }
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
    use eframe::egui::{PointerButton, Rect, ScrollArea, pos2, vec2};

    const ROOM: f32 = 1700.0;

    fn event(unit: MouseWheelUnit, y: f32, phase: TouchPhase) -> Event {
        Event::MouseWheel { unit, delta: vec2(0.0, y), phase, source: MouseWheelSource::Unknown, modifiers: Modifiers::NONE }
    }

    /// Runs one frame of a 300 point high list with 2000 points of content. Returns its offset.
    fn frame(ctx: &Context, wheel: &mut Wheel, pulled: &mut Option<f32>, time: f64, events: Vec<Event>, nested: bool) -> f32 {
        let mut input = RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            events: vec![Event::PointerMoved(pos2(100.0, 100.0))],
            ..Default::default()
        };
        input.events.extend(events);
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
                let events = if i % 4 == 0 && lines != 0.0 { vec![event(MouseWheelUnit::Line, lines, TouchPhase::Move)] } else { vec![] };
                let offset = frame(&ctx, &mut wheel, &mut pulled, time, events, nested);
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
        steps.map(|(t, s)| w.kind(1.0 + t, vec2(0.0, s))).last().unwrap()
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
                input.events.push(event(MouseWheelUnit::Line, lines, TouchPhase::Move));
            }
            wheel.name(&ctx, &mut input);
            let out = ctx.run_ui(input, |ui| wheel.wake(ui.ctx()));
            let delay = out.viewport_output.values().map(|v| v.repaint_delay).min();
            out.drop_without_applying_deltas();
            delay.unwrap()
        };
        delay(0.0, 0.01);
        assert!(delay(0.05, 0.0) <= Duration::from_millis(110), "wakes up in time");
        delay(0.30, 0.0);
        assert!(delay(0.35, 0.0) > Duration::from_secs(1), "and then rests");
    }

    /// A touchpad on Wayland, which says when fingers start and stop. Every step is one frame.
    #[derive(Default)]
    struct Pad {
        ctx: Context,
        wheel: Wheel,
        pulled: Option<f32>,
        time: f64,
    }

    impl Pad {
        fn step(&mut self, events: Vec<Event>) -> f32 {
            self.time += 1.0 / 60.0;
            frame(&self.ctx, &mut self.wheel, &mut self.pulled, self.time, events, true)
        }
        fn fingers(&mut self, phase: TouchPhase, points: f32) -> f32 {
            self.step(vec![event(MouseWheelUnit::Point, points, phase)])
        }
        /// Two fingers pull for `frames`, without leaving.
        fn pull(&mut self, points: f32, frames: usize) -> f32 {
            self.fingers(TouchPhase::Start, points);
            (0..frames).map(|_| self.fingers(TouchPhase::Move, points)).last().unwrap()
        }
        fn leave(&mut self) -> f32 {
            self.fingers(TouchPhase::End, 0.0)
        }
        fn wait(&mut self, frames: usize) -> Vec<f32> {
            (0..frames).map(|_| self.step(vec![])).collect()
        }
        /// When the window wants to be drawn again if nothing happens.
        fn next_draw(&mut self) -> Duration {
            self.time += 0.01;
            let input = RawInput { time: Some(self.time), ..Default::default() };
            let out = self.ctx.run_ui(input, |ui| self.wheel.wake(ui.ctx()));
            let delay = out.viewport_output.values().map(|v| v.repaint_delay).min();
            out.drop_without_applying_deltas();
            delay.unwrap()
        }
        /// A list that was scrolled down by `y`, at rest.
        fn at(y: f32) -> Self {
            let mut pad = Self::default();
            pad.wait(4);
            pad.pull(-20.0, (y / 20.0) as usize);
            pad.wait(5);
            assert_eq!(pad.leave(), y);
            pad
        }
    }

    #[test]
    fn a_stretched_list_waits_for_fingers_that_rest() {
        let mut pad = Pad::at(20.0);
        pad.pull(20.0, 14);
        // They slow down before they rest, just like a movement that runs out by itself.
        let held = (1..10).rev().map(|y| pad.fingers(TouchPhase::Move, y as f32)).last().unwrap();
        assert!(held < -10.0, "stretched {held}");
        assert!(pad.wait(40).iter().all(|y| *y == held), "stays while the fingers rest");
        // Nothing moves, so nothing has to be drawn.
        let quiet = (0..4).map(|_| pad.next_draw()).last();
        assert!(quiet > Some(Duration::from_millis(150)), "draws again after {quiet:?}");
        pad.leave();
        assert_eq!(pad.wait(90).last(), Some(&0.0), "springs back once they leave");
    }

    #[test]
    fn a_flick_runs_out_and_slows_down_evenly() {
        let mut pad = Pad::at(100.0);
        let from = pad.pull(-20.0, 8);
        let mut way = vec![from, pad.leave()];
        way.extend(pad.wait(200));
        let steps: Vec<f32> = way.windows(2).skip(1).map(|w| w[1] - w[0]).collect();
        assert!(steps[0] > 17.0 && steps[0] <= 20.0, "goes on at the speed of the fingers: {}", steps[0]);
        assert!(steps.windows(2).all(|w| w[1] <= w[0] + 0.01), "and only gets slower: {steps:?}");
        let far = way.last().unwrap() - from;
        assert!((far - 1200.0 * RUN_OUT).abs() < 20.0, "went {far}");
        assert_eq!(pad.wait(1), pad.wait(1), "then rests");
        assert!(pad.wheel.run.is_none());
    }

    #[test]
    fn a_flick_runs_on_although_the_computer_draws_slowly() {
        let mut pad = Pad::at(100.0);
        let slow = |pad: &mut Pad, phase, points| {
            pad.time += 0.05;
            pad.fingers(phase, points)
        };
        slow(&mut pad, TouchPhase::Start, -40.0);
        let from = (0..4).map(|_| slow(&mut pad, TouchPhase::Move, -40.0)).last().unwrap();
        // The fingers left while the last step was being drawn.
        slow(&mut pad, TouchPhase::End, 0.0);
        let far = pad.wait(200).last().unwrap() - from;
        assert!((far - 600.0 * RUN_OUT).abs() < 20.0, "went {far}");
    }

    #[test]
    fn a_flick_into_the_end_bounces_back_from_it() {
        let mut pad = Pad::at(1500.0);
        pad.pull(-20.0, 6);
        pad.leave();
        let way = pad.wait(240);
        let far = way.iter().fold(0.0, |far: f32, y| far.max(y - ROOM));
        assert!((5.0..100.0).contains(&far), "stretched {far}");
        assert_eq!(way.last(), Some(&ROOM));
    }

    #[test]
    fn a_list_does_not_run_on_after_a_slow_or_a_stopped_pull() {
        let mut pad = Pad::at(100.0);
        pad.pull(-1.0, 20);
        let slow = pad.leave();
        assert_eq!(pad.wait(30).last(), Some(&slow));
        pad.pull(-20.0, 8);
        pad.wait(4);
        let stopped = pad.leave();
        assert_eq!(pad.wait(30).last(), Some(&stopped));
    }

    #[test]
    fn a_click_a_key_or_new_fingers_stop_a_list_that_runs_on() {
        let at = pos2(100.0, 100.0);
        let click = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        let away = Event::PointerMoved(at + vec2(30.0, 0.0));
        for stop in [click, away, event(MouseWheelUnit::Point, 0.0, TouchPhase::Start)] {
            let mut pad = Pad::at(100.0);
            pad.pull(-20.0, 8);
            pad.leave();
            assert_eq!(pad.wait(5).len(), 5);
            assert!(pad.wheel.run.is_some());
            let there = pad.step(vec![stop.clone()]);
            assert_eq!(pad.wait(20).last(), Some(&there), "{stop:?}");
        }
    }
}
