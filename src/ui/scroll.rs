//! Lists that stretch at their end and spring back.
//!
//! egui knows how to do this, but only when it is told that fingers are on a touchpad. Windows
//! and Linux never say so: every wheel event arrives as "unknown", which stops hard at the edge.
//! Here each event gets the kind it most likely has.
//!
//! Wayland says at least when fingers start and stop to scroll. On the other hand it leaves it to
//! the programs to let a list run out after a flick, which Windows and macOS do by themselves, and
//! to fit the events of the touchpad to the frames of the screen.

use eframe::egui::containers::scroll_area::ScrollAreaOutput;
use eframe::egui::{Context, Event, Id, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, TouchPhase, Ui, Vec2};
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
/// Time constant of the speed of a list that runs on, in seconds. Lists on iOS have the same.
const RUN_OUT: f32 = 0.5;
/// Below this speed it stands still. Slower, single pixels would tick.
const STILL: f32 = 20.0;
/// Time between two events of a touchpad in seconds, until the real one is known.
const BEAT: f64 = 0.008;
/// Fingers that are silent for this long are resting. Before that they may have left: some
/// touchpads need 41 ms to notice.
const SILENT: f64 = 0.05;
/// Time constant, in seconds, in which a list gets to where the fingers are.
const CATCH_UP: f32 = 0.012;
/// How far the pointer may shake while fingers rest and when they leave.
const SHAKE: f32 = 12.0;
/// Where a list notes that it is stretched.
const STRETCHED: &str = "stretched";

pub struct Wheel {
    /// When something scrolled and how far, for the last three slices.
    steps: VecDeque<(f64, Vec2)>,
    fading: bool,
    /// When the last event came, and how much time usually lies between two of them.
    last: f64,
    beat: f64,
    /// Between the first and the last event of fingers. Only Wayland tells.
    touch: bool,
    /// The system has said before when fingers leave. For a wheel with fine steps, which moves by
    /// points like fingers, it never does.
    told: bool,
    /// Where the pointer was when the fingers moved last.
    at: Option<Pos2>,
    /// The fingers hold a stretched list.
    holds: bool,
    /// How far the list is ahead of the events of these fingers.
    ahead: Vec2,
    run: Option<Run>,
}

/// A list that runs on after a flick.
struct Run {
    speed: Vec2,
    time: f64,
    pointer: Option<Pos2>,
}

impl Default for Wheel {
    fn default() -> Self {
        let (touch, told, holds) = (false, false, false);
        Self { steps: VecDeque::new(), fading: false, last: 0.0, beat: BEAT, touch, told, at: None, holds, ahead: Vec2::ZERO, run: None }
    }
}

impl Wheel {
    /// Says for every wheel event whether something still pulls or the movement only runs out.
    pub fn name(&mut self, ctx: &Context, input: &mut RawInput) {
        let before = ctx.input(|i| i.time);
        let now = input.time.unwrap_or(before);
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let stretched = ctx.data_mut(|d| d.remove_temp::<()>(Id::unique(STRETCHED))).is_some();
        self.run_on(now, &mut input.events);
        let ends = |phase: &TouchPhase| matches!(phase, TouchPhase::End | TouchPhase::Cancel);
        let mut left = input.events.iter().filter(|e| matches!(e, Event::MouseWheel { phase, .. } if !ends(phase))).count();
        let gap = (now - self.last) / left as f64;
        if self.touch && (0.003..0.02).contains(&gap) {
            self.beat += (gap - self.beat) * (0.05 * left as f64).min(1.0);
        }
        let mut way = Vec2::ZERO;
        for e in &mut input.events {
            let Event::MouseWheel { unit, delta, phase, source, modifiers } = e else { continue };
            if *source != MouseWheelSource::Unknown {
                continue;
            }
            if ends(phase) {
                let (step, speed) = self.follow(now, before, std::mem::take(&mut way));
                if speed != Vec2::ZERO && *phase == TouchPhase::End && modifiers.is_none() {
                    // For egui the movement goes on.
                    (*delta, *phase, *source) = (step, TouchPhase::Move, MouseWheelSource::Momentum);
                    self.run = Some(Run { speed, time: now, pointer });
                }
                self.told |= self.touch;
                self.touch = false;
                self.steps.clear();
                continue;
            }
            // Only fingers on Wayland move by points. After a mouse wheel nobody says that they start.
            let fingers = *unit == MouseWheelUnit::Point;
            // Fingers would have left before. This is a wheel that has reached its next notch.
            self.told &= fingers || !self.touch;
            if fingers && (!self.touch || now - self.last >= RESTING) {
                *phase = TouchPhase::Start;
            }
            if *phase == TouchPhase::Start || fingers != self.touch {
                self.steps.clear();
                (self.fading, self.ahead, self.run) = (false, Vec2::ZERO, None);
            }
            (self.touch, self.last, self.at) = (fingers, now, pointer);
            if !fingers {
                *source = self.kind(now, *delta);
            } else {
                *source = MouseWheelSource::Trackpad;
                if modifiers.is_none() {
                    self.track(now, before, left, *delta);
                    way += std::mem::take(delta);
                } else {
                    // They zoom, for example. That stops with them.
                    self.steps.clear();
                    self.ahead = Vec2::ZERO;
                }
            }
            left -= 1;
        }
        // Fingers that rest cannot move the pointer.
        let still = self.at.zip(pointer).is_some_and(|(at, now)| at.distance(now) < SHAKE);
        self.holds = self.touch && self.told && stretched && still;
        if self.touch {
            let (delta, _) = self.follow(now, before, way);
            // egui takes fingers that rest for a second for gone, and lets the list go. Here the
            // system will tell, so they start again before that.
            let quiet = now - before + f64::from(ctx.input(|i| i.time_since_last_scroll()));
            let again = self.holds && quiet > RESTING / 2.0;
            let mut tell = |phase, delta| {
                let (unit, source, modifiers) = (MouseWheelUnit::Point, MouseWheelSource::Trackpad, Modifiers::NONE);
                input.events.push(Event::MouseWheel { unit, delta, phase, source, modifiers });
            };
            if again {
                tell(TouchPhase::Start, Vec2::ZERO);
            }
            if delta != Vec2::ZERO {
                tell(TouchPhase::Move, delta);
            }
        }
    }

    /// Remembers a step of the fingers and when it most likely happened: the system only tells
    /// that it was after the frame before. It is one of the `left` last events of this frame.
    fn track(&mut self, now: f64, before: f64, left: usize, step: Vec2) {
        let mut at = before.max(now - left as f64 * self.beat);
        if let Some((t, s)) = self.steps.back() {
            if s.dot(step) < 0.0 {
                self.steps.clear();
            } else {
                at = at.max(t + self.beat);
            }
        }
        self.steps.push_back((at.min(now), step));
        self.steps.retain(|(t, _)| now - t < 3.0 * SLICE);
    }

    /// How far the list moves in this frame after the fingers moved by `way`, and how fast it is.
    ///
    /// Fingers and screen have their own beat: some frames get two events and some get none, and
    /// the last event comes a while before the one that says that the fingers left. In between,
    /// the list goes on at the speed of the fingers. Fingers that are slow or rest have no speed.
    fn follow(&mut self, now: f64, before: f64, way: Vec2) -> (Vec2, Vec2) {
        let speed = self.speed();
        // A slow computer needs longer for a single frame. That is no rest.
        let rest = now - self.last >= SILENT && self.last < before;
        let (Some((first, _)), Some((last, _))) = (self.steps.front(), self.steps.back()) else { return (way, Vec2::ZERO) };
        if rest || speed.length() < FLICK {
            self.ahead = Vec2::ZERO;
            return (way, Vec2::ZERO);
        }
        let (dt, silent) = ((now - before.max(*first)) as f32, now - last);
        let slower = speed * (-silent.min(SILENT) as f32 / RUN_OUT).exp();
        let usual = if silent < SILENT { slower * dt } else { Vec2::ZERO };
        let exact = way + (speed - slower) * RUN_OUT - self.ahead;
        let mut step = usual + (exact - usual) * (1.0 - (-dt / CATCH_UP).exp());
        // A list that is too far ahead only gets slower. It never stops or turns round for that.
        if step.dot(speed) < 0.5 * usual.dot(speed) {
            step = usual * 0.5;
        }
        self.ahead += step - way;
        (step, slower)
    }

    /// Single steps say little, because Windows joins some of them and not others. The speed over
    /// a short time is steady while fingers pull, and only falls once they are gone.
    fn kind(&mut self, now: f64, step: Vec2) -> MouseWheelSource {
        let along = |v: Vec2| v.x + v.y;
        if self.steps.back().is_some_and(|(t, s)| now - t > PAUSE || along(*s) * along(step) < 0.0) {
            self.steps.clear();
            self.fading = false;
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

    /// How fast the fingers are.
    fn speed(&self) -> Vec2 {
        let Some((last, _)) = self.steps.back() else { return Vec2::ZERO };
        let recent = self.steps.iter().rev().take_while(|(t, _)| last - t <= SLICE).count().max(2);
        let mut steps = self.steps.iter().rev().take(recent).rev();
        // The way of the first step was covered before its time.
        let Some((first, _)) = steps.next() else { return Vec2::ZERO };
        let shortest = steps.len() as f64 * self.beat / 2.0;
        let way = steps.fold(Vec2::ZERO, |sum, (_, s)| sum + *s);
        if way == Vec2::ZERO { way } else { way / (last - first).max(shortest) as f32 }
    }

    /// Adds the next step of a list that runs on. Anything else that the user does ends it.
    fn run_on(&mut self, now: f64, events: &mut Vec<Event>) {
        let Some(run) = &mut self.run else { return };
        let other = |e: &Event| match e {
            Event::PointerMoved(at) => run.pointer.is_none_or(|p| p.distance(*at) > SHAKE),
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
    /// is until something else happens. That is right only while fingers hold it.
    pub fn wake(&self, ctx: &Context) {
        if ctx.input(|i| i.is_scrolling()) && !self.holds {
            let over = if self.touch { RESTING } else { PAUSE };
            let rest = over + 0.005 - f64::from(ctx.input(|i| i.time_since_last_scroll()));
            ctx.request_repaint_after(Duration::from_secs_f64(rest.max(0.0)));
        }
    }
}

/// Lets fingers that rest on the touchpad hold a list that is stretched. Every scroll area needs
/// this after it was shown.
pub fn hold<R>(ui: &Ui, out: &ScrollAreaOutput<R>) {
    if out.state.overscroll() != Vec2::ZERO {
        ui.data_mut(|d| d.insert_temp(Id::unique(STRETCHED), ()));
    }
}

/// Lets a list inside another scroll area stretch when it already rests at its end. egui offers
/// such a movement to the outer area, which cannot use it. Returns the offset that the list
/// needs in the next frame. From there on egui stretches it by itself.
pub fn pull<R>(ui: &Ui, out: &ScrollAreaOutput<R>) -> Option<f32> {
    hold(ui, out);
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

    /// Runs one frame of a 300 point high list with 2000 points of content. Returns its offset and
    /// when the window wants to be drawn again if nothing happens.
    fn frame(ctx: &Context, wheel: &mut Wheel, pulled: &mut Option<f32>, time: f64, events: Vec<Event>, nested: bool) -> (f32, Duration) {
        let mut input = RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        if ctx.input(|i| i.pointer.latest_pos().is_none()) {
            input.events.insert(0, Event::PointerMoved(pos2(100.0, 100.0)));
        }
        wheel.name(ctx, &mut input);
        let mut offset = 0.0;
        let out = ctx.run_ui(input, |ui| {
            wheel.wake(ui.ctx());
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
        let delay = out.viewport_output.values().map(|v| v.repaint_delay).min();
        out.drop_without_applying_deltas();
        (offset, delay.unwrap())
    }

    /// Scrolls with `lines` per step. Returns the furthest offset and the one long after.
    fn scroll(lines: f32, steps: usize, nested: bool, start_at_end: bool) -> (f32, f32) {
        let (ctx, mut wheel, mut pulled, mut time) = (Context::default(), Wheel::default(), None, 0.0);
        let mut run = |lines: f32, frames: usize| {
            let mut far = 0.0_f32;
            for i in 0..frames {
                time += 1.0 / 60.0;
                let events = if i % 4 == 0 && lines != 0.0 { vec![event(MouseWheelUnit::Line, lines, TouchPhase::Move)] } else { vec![] };
                let (offset, _) = frame(&ctx, &mut wheel, &mut pulled, time, events, nested);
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
            frame(&self.ctx, &mut self.wheel, &mut self.pulled, self.time, events, true).0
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
        /// Nothing happens for `secs`, and the window is drawn only when it asks for it, as in the
        /// program. Returns the offset in every frame.
        fn rest(&mut self, secs: f64) -> Vec<f32> {
            let (end, mut way) = (self.time + secs, vec![]);
            while self.time < end {
                let (y, delay) = frame(&self.ctx, &mut self.wheel, &mut self.pulled, self.time, vec![], true);
                way.push(y);
                self.time = end.min(self.time + delay.as_secs_f64().max(1.0 / 60.0));
            }
            way
        }
        /// A touchpad that has told at least once that fingers left.
        fn known(y: f32) -> Self {
            let mut pad = Self::at(y);
            pad.pull(-1.0, 3);
            pad.leave();
            pad.pulled = Some(y);
            pad.wait(2);
            pad
        }
        /// A list that was scrolled down by `y`, at rest.
        fn at(y: f32) -> Self {
            let mut pad = Self::default();
            pad.wait(4);
            pad.pulled = Some(y);
            assert_eq!(pad.wait(2), [y, y]);
            pad
        }
        /// Fingers with their own beat on a screen that draws `hz` times per second. `steps` have
        /// a time in ms, and with the last one the fingers leave. Returns the time of every frame
        /// and how far the list moved in it, until 100 ms after that.
        fn play(&mut self, hz: f64, steps: &[(f64, f32)]) -> Vec<(f64, f32)> {
            let (mut next, mut y, mut way) = (0, self.wait(1)[0], vec![]);
            let from = self.time + 0.003;
            loop {
                self.time += 1.0 / hz;
                let ms = (self.time - from) * 1000.0;
                let mut events = vec![];
                while next < steps.len() && steps[next].0 <= ms {
                    let phase = if next == 0 { TouchPhase::Start } else if next + 1 == steps.len() { TouchPhase::End } else { TouchPhase::Move };
                    events.push(event(MouseWheelUnit::Point, steps[next].1, phase));
                    next += 1;
                }
                let (to, _) = frame(&self.ctx, &mut self.wheel, &mut self.pulled, self.time, events, true);
                way.push((ms, to - y));
                y = to;
                if ms > steps[steps.len() - 1].0 + 100.0 {
                    return way;
                }
            }
        }
    }

    #[test]
    fn a_stretched_list_waits_for_fingers_that_rest() {
        let mut pad = Pad::at(20.0);
        pad.pull(20.0, 14);
        // They slow down before they rest, just like a movement that runs out by itself.
        (1..10).rev().for_each(|y| _ = pad.fingers(TouchPhase::Move, y as f32));
        let held = pad.wait(4)[3];
        assert!(held < -10.0, "stretched {held}");
        assert!(pad.wait(40).iter().all(|y| *y == held), "stays while the fingers rest");
        // Nothing moves, so nothing has to be drawn.
        let quiet = (0..4).map(|_| pad.next_draw()).last();
        assert!(quiet > Some(Duration::from_millis(150)), "draws again after {quiet:?}");
        pad.leave();
        assert_eq!(pad.wait(90).last(), Some(&0.0), "springs back once they leave");
    }

    #[test]
    fn a_stretched_list_waits_as_long_as_the_fingers_rest() {
        let mut pad = Pad::known(20.0);
        pad.pull(20.0, 14);
        let held = pad.wait(10)[9];
        assert!(held < -10.0, "stretched {held}");
        let way = pad.rest(30.0);
        assert!(way.iter().all(|y| *y == held), "stays at {held} for half a minute, not {way:?}");
        assert!(way.len() < 5, "and nothing has to be drawn, not {} times", way.len());
        // Something else on the page changes every second.
        assert!((0..5).flat_map(|_| { pad.time += 1.0; pad.wait(2) }).all(|y| y == held), "stays when the page is drawn");
        pad.pull(20.0, 2);
        let further = pad.wait(10)[9];
        assert!(further < held, "goes on from there, to {further}");
        pad.leave();
        assert_eq!(pad.rest(2.0).last(), Some(&0.0), "springs back once they leave");
    }

    #[test]
    fn the_first_step_after_a_long_rest_counts_as_well() {
        let further = |rest: f64| {
            let mut pad = Pad::known(20.0);
            pad.pull(20.0, 14);
            let held = pad.wait(10)[9];
            pad.rest(rest);
            pad.fingers(TouchPhase::Move, 20.0);
            held - pad.wait(10)[9]
        };
        assert!(further(0.2) > 1.0, "goes {} further", further(0.2));
        assert_eq!(further(5.0), further(0.2));
    }

    #[test]
    fn a_wheel_that_looks_like_fingers_cannot_hold_a_list() {
        // One with fine steps moves by points between two notches, and nobody says when it stops.
        let mut pad = Pad::known(5.0);
        for _ in 0..3 {
            (0..7).for_each(|_| _ = pad.fingers(TouchPhase::Move, 5.0));
            pad.step(vec![event(MouseWheelUnit::Line, 1.0, TouchPhase::Move)]);
        }
        let far = (0..3).map(|_| pad.fingers(TouchPhase::Move, 5.0)).last().unwrap();
        assert!(far < -5.0, "stretched {far}");
        assert_eq!(pad.rest(3.0).last(), Some(&0.0), "springs back");
    }

    #[test]
    fn a_pointer_that_moves_away_lets_a_stretched_list_go() {
        // Fingers that rest cannot move it, so these are gone or were a wheel.
        let mut pad = Pad::known(20.0);
        pad.pull(20.0, 14);
        assert!(pad.wait(100)[99] < -10.0, "stretched");
        pad.step(vec![Event::PointerMoved(pos2(130.0, 100.0))]);
        assert_eq!(pad.rest(3.0).last(), Some(&0.0), "springs back");
    }

    #[test]
    fn fingers_that_rest_on_a_list_without_holding_it_count_as_gone() {
        // egui shows no hints while something scrolls.
        let mut pad = Pad::known(500.0);
        pad.pull(-5.0, 5);
        pad.rest(2.0);
        assert!(!pad.ctx.input(|i| i.is_scrolling()));
    }

    #[test]
    fn a_list_moves_evenly_although_fingers_and_screen_have_their_own_beat() {
        for beat in [7.0, 8.0, 11.0] {
            for hz in [60.0, 120.0, 165.0] {
                let last = 30.0 * beat;
                let mut steps: Vec<(f64, f32)> = (0..=30).map(|i| (f64::from(i) * beat, -2.0 * beat as f32)).collect();
                steps.push((last + beat, 0.0));
                let mut pad = Pad::at(100.0);
                pad.play(hz, &steps);
                // By now it knows the touchpad.
                pad.pulled = Some(100.0);
                let way = pad.play(hz, &steps);
                let even = 2000.0 / hz as f32;
                // At first it has to find out where between two frames the events are.
                let odd = way.iter().find(|(ms, y)| (30.0..last).contains(ms) && (y - even).abs() > even * if *ms < 120.0 { 0.5 } else { 0.2 });
                assert_eq!(odd, None, "every frame moves by {even} with {beat} ms at {hz} Hz");
            }
        }
    }

    #[test]
    fn a_list_does_not_stop_when_the_fingers_leave() {
        // A real flick on a laptop with Ubuntu. The touchpad noticed only after 34 ms that the fingers were gone.
        let flick = [
            (0.0, -13.7), (6.8, -14.9), (13.8, -13.7), (20.6, -17.3), (27.3, -18.3), (34.4, -19.3), (41.0, -23.2), (48.1, -23.2),
            (54.8, -23.1), (61.6, -22.1), (95.8, 0.0),
        ];
        for hz in [60.0, 165.0] {
            let way = Pad::at(100.0).play(hz, &flick);
            let end = way.last().unwrap().1;
            assert!(end * hz as f32 > 2000.0, "runs on at {hz} Hz: {way:?}");
            let slow = way.iter().find(|(ms, y)| *ms > 50.0 && *y < end * 0.8);
            assert_eq!(slow, None, "never slower than afterwards at {hz} Hz: {way:?}");
        }
    }

    #[test]
    fn fingers_that_zoom_are_followed_exactly() {
        let (ctx, mut wheel) = (Context::default(), Wheel::default());
        for i in 0..20 {
            let (unit, delta, modifiers) = (MouseWheelUnit::Point, vec2(0.0, 20.0), Modifiers::CTRL);
            let phase = if i == 0 { TouchPhase::Start } else { TouchPhase::Move };
            let events = vec![Event::MouseWheel { unit, delta, phase, source: MouseWheelSource::Unknown, modifiers }];
            let mut input = RawInput { time: Some(1.0 + f64::from(i) / 60.0), events, ..Default::default() };
            wheel.name(&ctx, &mut input);
            let way = |e: &Event| if let Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 };
            assert_eq!(input.events.iter().map(way).sum::<f32>(), 20.0, "in frame {i}");
            ctx.run_ui(input, |_| {}).drop_without_applying_deltas();
        }
    }

    #[test]
    fn fingers_are_known_after_a_mouse_wheel_as_well() {
        let mut pad = Pad::at(100.0);
        pad.step(vec![event(MouseWheelUnit::Line, 1.0, TouchPhase::Move)]);
        assert!(pad.wait(60)[59] < 100.0, "the wheel works");
        pad.pulled = Some(100.0);
        // winit now leaves out that the fingers start.
        (0..14).for_each(|_| _ = pad.fingers(TouchPhase::Move, 20.0));
        let held = pad.wait(4)[3];
        assert!(held < -10.0, "stretched {held}");
        assert!(pad.wait(30).iter().all(|y| *y == held), "stays while the fingers rest");
        pad.leave();
        assert_eq!(pad.wait(90).last(), Some(&0.0), "springs back once they leave");
    }

    #[test]
    fn the_first_step_of_the_fingers_counts() {
        let mut pad = Pad::at(100.0);
        assert_eq!(pad.fingers(TouchPhase::Start, -5.0), 105.0);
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
