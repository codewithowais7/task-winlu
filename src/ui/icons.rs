//! Line icons drawn on a 24-unit grid. Vector shapes stay crisp at any scale.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Processes,
    Performance,
    Startup,
    Services,
    Users,
    Details,
    Settings,
    Menu,
    Search,
    Pause,
    Play,
    Close,
    Right,
    Down,
    /// Stands in for a program that has no icon of its own.
    Program,
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let k = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - vec2(12.0, 12.0) * k;
    let at = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * k, o.y + y * k) };
    let s = Stroke::new((1.7 * k).max(1.2), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), s));
    };
    let ring = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * k, s);
    };
    let boxed = |x0: f32, y0: f32, x1: f32, y1: f32| {
        line(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]);
    };
    match icon {
        Icon::Processes => {
            for y in [5.0, 10.5, 16.0] {
                boxed(4.0, y, 7.0, y + 3.0);
                line(&[(10.5, y + 1.5), (20.0, y + 1.5)]);
            }
        }
        Icon::Performance => line(&[(3.0, 13.0), (7.0, 13.0), (10.0, 5.0), (14.0, 19.0), (17.0, 11.0), (21.0, 11.0)]),
        Icon::Startup => {
            let arc = |i: i32| {
                let a = (-55.0 + i as f32 * 29.0).to_radians();
                (12.0 + 8.0 * a.cos(), 13.0 + 8.0 * a.sin())
            };
            line(&(0..=10).map(arc).collect::<Vec<_>>());
            line(&[(12.0, 3.0), (12.0, 12.0)]);
        }
        Icon::Services => {
            boxed(4.0, 4.0, 20.0, 10.5);
            boxed(4.0, 13.5, 20.0, 20.0);
            line(&[(7.0, 7.2), (9.0, 7.2)]);
            line(&[(7.0, 16.8), (9.0, 16.8)]);
        }
        Icon::Users => {
            ring(12.0, 8.0, 3.8);
            let arc = |i: i32| {
                let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                (12.0 + 7.5 * a.cos(), 20.0 + 6.0 * a.sin())
            };
            line(&(0..=10).map(arc).collect::<Vec<_>>());
        }
        Icon::Details => {
            boxed(4.0, 4.5, 20.0, 19.5);
            line(&[(4.0, 9.5), (20.0, 9.5)]);
            line(&[(4.0, 14.5), (20.0, 14.5)]);
            line(&[(10.0, 4.5), (10.0, 19.5)]);
        }
        Icon::Settings => {
            for (y, x) in [(6.0, 15.0), (12.0, 8.0), (18.0, 13.0)] {
                line(&[(4.0, y), (x - 2.2, y)]);
                line(&[(x + 2.2, y), (20.0, y)]);
                ring(x, y, 2.2);
            }
        }
        Icon::Menu => [6.5, 12.0, 17.5].iter().for_each(|y| line(&[(4.0, *y), (20.0, *y)])),
        Icon::Search => {
            ring(10.5, 10.5, 6.0);
            line(&[(15.0, 15.0), (20.0, 20.0)]);
        }
        Icon::Pause => {
            line(&[(8.5, 6.0), (8.5, 18.0)]);
            line(&[(15.5, 6.0), (15.5, 18.0)]);
        }
        Icon::Play => line(&[(8.0, 5.5), (18.0, 12.0), (8.0, 18.5), (8.0, 5.5)]),
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Right => line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        Icon::Program => {
            boxed(4.0, 5.0, 20.0, 19.0);
            line(&[(4.0, 9.5), (20.0, 9.5)]);
        }
        Icon::Down => line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
    }
}
