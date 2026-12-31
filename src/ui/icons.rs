//! Line icons drawn on a 24-unit grid. Vector shapes stay crisp at any scale.

use eframe::egui::epaint::RectShape;
use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Processes,
    Performance,
    Startup,
    Services,
    Users,
    Details,
    Settings,
    Menu,
    More,
    Search,
    Pause,
    Play,
    Close,
    /// Ends a program.
    End,
    /// Puts a program to sleep.
    Sleep,
    Restart,
    /// Tells more about something.
    Info,
    /// A chevron that points right, or down after a quarter turn.
    Fold(f32),
    /// Stands in for a program that has no icon of its own.
    Program,
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let k = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - vec2(12.0, 12.0) * k;
    let at = |x: f32, y: f32| -> Pos2 { pos2(o.x + x * k, o.y + y * k) };
    let s = Stroke::new((1.6 * k).max(1.1), color);
    let points = |pts: &[(f32, f32)]| pts.iter().map(|(x, y)| at(*x, *y)).collect::<Vec<_>>();
    let line = |pts: &[(f32, f32)]| _ = p.add(Shape::line(points(pts), s));
    let closed = |pts: &[(f32, f32)]| _ = p.add(Shape::closed_line(points(pts), s));
    let ring = |x: f32, y: f32, r: f32| _ = p.circle_stroke(at(x, y), r * k, s);
    let dot = |x: f32, y: f32, r: f32| _ = p.circle_filled(at(x, y), r * k, color);
    // Not moved to whole pixels, or the sides of small icons would differ.
    let boxed = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let shape = RectShape::stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), r * k, s, StrokeKind::Middle);
        p.add(shape.with_round_to_pixels(false));
    };
    // Part of a circle, clockwise, in degrees from the right.
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| -> Vec<(f32, f32)> {
        (0..=16).map(|i| (from + (to - from) * i as f32 / 16.0).to_radians().sin_cos()).map(|(sin, cos)| (x + r * cos, y + r * sin)).collect()
    };
    match icon {
        Icon::Processes => {
            boxed(3.5, 3.5, 20.5, 20.5, 3.0);
            line(&[(10.5, 3.5), (10.5, 20.5)]);
            line(&[(10.5, 12.0), (20.5, 12.0)]);
        }
        Icon::Performance => {
            boxed(3.5, 3.5, 20.5, 20.5, 4.0);
            line(&[(6.5, 12.5), (9.0, 12.5), (11.0, 8.0), (13.5, 16.0), (15.2, 12.5), (17.5, 12.5)]);
        }
        Icon::Startup => {
            line(&arc(12.0, 14.5, 9.0, 160.0, 380.0));
            line(&[(12.0, 14.5), (15.8, 9.2)]);
            dot(12.0, 14.5, 1.9);
        }
        Icon::Services => {
            let mut piece = vec![(16.5, 20.0), (4.0, 20.0), (4.0, 8.0), (7.9, 8.0)];
            piece.extend(arc(10.2, 6.4, 2.8, 145.0, 395.0));
            piece.extend([(12.5, 8.0), (16.5, 8.0), (16.5, 11.6)]);
            piece.extend(arc(18.0, 13.9, 2.8, 235.0, 485.0));
            piece.push((16.5, 16.2));
            closed(&piece);
        }
        Icon::Users => {
            ring(9.0, 8.0, 3.6);
            line(&[&[(2.8, 19.5)][..], &arc(9.0, 19.0, 6.2, 190.0, 350.0), &[(15.2, 19.5)]].concat());
            line(&arc(16.4, 8.6, 2.9, 220.0, 460.0));
            line(&arc(16.6, 18.6, 4.8, 278.0, 372.0));
        }
        Icon::Details => {
            for y in [6.0, 12.0, 18.0] {
                dot(4.6, y, 1.3);
                line(&[(8.6, y), (20.5, y)]);
            }
        }
        Icon::Settings => {
            // Eight soft teeth.
            let tooth = |i: i32| {
                let a = i as f32 / 96.0 * std::f32::consts::TAU;
                let r = 8.3 + 1.15 * ((8.0 * a).cos() * 2.2).tanh();
                (12.0 + r * a.cos(), 12.0 + r * a.sin())
            };
            closed(&(0..96).map(tooth).collect::<Vec<_>>());
            ring(12.0, 12.0, 3.1);
        }
        Icon::Menu => [6.5, 12.0, 17.5].into_iter().for_each(|y| line(&[(3.5, y), (20.5, y)])),
        Icon::More => [5.5, 12.0, 18.5].into_iter().for_each(|x| dot(x, 12.0, 1.7)),
        Icon::Search => {
            ring(10.5, 10.5, 6.3);
            line(&[(15.1, 15.1), (20.3, 20.3)]);
        }
        Icon::Pause => [8.0, 16.0].into_iter().for_each(|x| line(&[(x, 5.5), (x, 18.5)])),
        Icon::Play => closed(&[(7.5, 4.8), (18.8, 12.0), (7.5, 19.2)]),
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::End => {
            ring(12.0, 12.0, 8.4);
            line(&[(6.1, 17.9), (17.9, 6.1)]);
        }
        Icon::Sleep => {
            let mut moon = arc(12.0, 12.0, 8.4, 10.0, 260.0);
            moon.extend(arc(16.6, 7.4, 6.6, 212.0, 78.0));
            closed(&moon);
        }
        Icon::Restart => {
            line(&arc(12.0, 12.0, 7.8, -50.0, 250.0));
            line(&[(17.4, 2.6), (17.4, 6.6), (13.2, 6.6)]);
        }
        Icon::Info => {
            ring(12.0, 12.0, 8.4);
            dot(12.0, 8.2, 1.2);
            line(&[(12.0, 11.2), (12.0, 16.4)]);
        }
        Icon::Fold(turn) => {
            let (sin, cos) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
            line(&[(-3.0, -6.0), (3.0, 0.0), (-3.0, 6.0)].map(|(x, y)| (12.0 + x * cos - y * sin, 12.0 + x * sin + y * cos)));
        }
        Icon::Program => {
            let window = Rect::from_min_max(at(2.5, 3.5), at(21.5, 20.5));
            p.rect_filled(window, 3.0 * k, color.gamma_multiply(0.30));
            let round = CornerRadius { nw: (3.0 * k).round() as u8, ne: (3.0 * k).round() as u8, sw: 0, se: 0 };
            p.rect_filled(window.with_max_y(at(0.0, 8.5).y), round, color.gamma_multiply(0.75));
        }
    }
}
