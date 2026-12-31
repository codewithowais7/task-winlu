//! Movement. It only answers what the user does, so a window that nobody touches draws nothing extra.
//!
//! All of it stops when the system asks for less motion: `animation_time` is then zero.

use eframe::egui::{Context, Id, emath};

/// Time constant of the springs, in seconds. They arrive after about five of them.
const SPRING: f32 = 0.048;

#[derive(Clone, Copy)]
struct Spring {
    key: usize,
    at: [f32; 2],
    speed: [f32; 2],
    moving: bool,
    pass: u64,
}

/// One step of a spring that never swings past its goal. Exact, so the frame rate does not matter.
fn step(away: f32, speed: f32, dt: f32) -> (f32, f32) {
    let c = speed + away / SPRING;
    let decay = (-dt / SPRING).exp();
    let next = (away + c * dt) * decay;
    (next, c * decay - next / SPRING)
}

/// Where a highlight is on its way to `goal`. It travels when `key`, the chosen item, changes.
/// When only the layout changes, or it was not on screen, it is there at once.
pub fn glide(ctx: &Context, id: Id, key: usize, goal: [f32; 2]) -> [f32; 2] {
    let pass = ctx.cumulative_pass_nr();
    let still = ctx.global_style().animation_time <= 0.0;
    let old = ctx.data(|d| d.get_temp::<Spring>(id)).filter(|s| !still && s.pass + 1 >= pass);
    let mut s = old.unwrap_or(Spring { key, at: goal, speed: [0.0; 2], moving: false, pass });
    s.moving |= s.key != key;
    (s.key, s.pass) = (key, pass);
    if s.moving {
        let dt = ctx.input(|i| i.stable_dt).min(0.034);
        s.moving = false;
        for d in 0..2 {
            let (away, speed) = step(s.at[d] - goal[d], s.speed[d], dt);
            s.moving |= away.abs() > 0.2 || (speed * SPRING).abs() > 0.2;
            (s.at[d], s.speed[d]) = (goal[d] + away, speed);
        }
    }
    if s.moving {
        ctx.request_repaint();
    } else {
        (s.at, s.speed) = (goal, [0.0; 2]);
    }
    ctx.data_mut(|d| d.insert_temp(id, s));
    s.at
}

/// Rises from 0 to 1 within `secs` after something appeared. Starts again when it was gone.
pub fn appear(ctx: &Context, id: Id, secs: f32) -> f32 {
    let (now, dt) = ctx.input(|i| (i.time, i.predicted_dt));
    let pass = ctx.cumulative_pass_nr();
    let (start, _) = ctx.data(|d| d.get_temp::<(f64, u64)>(id)).filter(|(_, p)| p + 1 >= pass).unwrap_or((now, pass));
    ctx.data_mut(|d| d.insert_temp(id, (start, pass)));
    if ctx.global_style().animation_time <= 0.0 {
        return 1.0;
    }
    let t = (((now - start) as f32 + dt * 0.5) / secs).min(1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    emath::easing::cubic_out(t)
}

/// 0 or 1 with a quick change between them, for hovering, pressing and switching.
pub fn blend(ctx: &Context, id: Id, on: bool) -> f32 {
    ctx.animate_bool_responsive(id, on)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_arrives_quickly_without_swinging_past() {
        for rate in [30.0_f32, 60.0, 144.0] {
            let (mut away, mut speed, mut time) = (200.0, 0.0, 0.0);
            while time < 0.4 {
                (away, speed) = step(away, speed, 1.0 / rate);
                assert!(away >= 0.0, "{rate} fps: past the goal by {away}");
                time += 1.0 / rate;
            }
            assert!(away < 1.0, "{rate} fps: still {away} away");
        }
    }

    #[test]
    fn a_highlight_travels_only_when_another_item_is_chosen() {
        let ctx = Context::default();
        let id = Id::unique("test");
        let at = |key, goal| {
            let mut x = 0.0;
            ctx.run_ui(Default::default(), |ui| x = glide(ui.ctx(), id, key, [goal, goal + 10.0])[0]).drop_without_applying_deltas();
            x
        };
        assert_eq!((at(0, 50.0), at(0, 80.0)), (50.0, 80.0), "follows the layout");
        let first = at(1, 180.0);
        assert!(first > 80.0 && first < 180.0, "on its way: {first}");
        for _ in 0..60 {
            at(1, 180.0);
        }
        assert_eq!(at(1, 180.0), 180.0);
    }

    #[test]
    fn nothing_moves_when_the_system_asks_for_less_motion() {
        let ctx = Context::default();
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        for (key, goal) in [(0, 50.0), (1, 180.0), (2, 20.0)] {
            let mut seen = (0.0, 0.0);
            let draw = |ui: &mut eframe::egui::Ui| {
                seen = (glide(ui.ctx(), Id::unique("a"), key, [goal, goal])[0], appear(ui.ctx(), Id::unique(("b", key)), 0.2));
            };
            ctx.run_ui(Default::default(), draw).drop_without_applying_deltas();
            assert_eq!(seen, (goal, 1.0));
        }
    }
}
