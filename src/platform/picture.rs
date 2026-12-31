//! Small pictures of programs, and scaling them without a graphics library.

use std::path::Path;

/// Rows of straight-alpha RGBA pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Larger sources are reduced to this before they are kept.
const KEEP: usize = 64;

impl Picture {
    pub fn png(path: &Path) -> Option<Self> {
        Self::decode(&std::fs::read(path).ok()?)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let i = eframe::icon_data::from_png_bytes(bytes).ok()?;
        let p = Self { width: i.width as usize, height: i.height as usize, rgba: i.rgba };
        Some(if p.width.max(p.height) > KEEP { p.fit(KEEP) } else { p })
    }

    /// Whether this is a plain white symbol, which would vanish on a white background.
    pub fn is_white(&self) -> bool {
        let mut seen = self.rgba.chunks(4).filter(|p| p[3] > 100).peekable();
        seen.peek().is_some() && seen.all(|p| p[..3].iter().all(|c| *c > 215))
    }

    /// A square of `n` pixels with the whole picture centred in it. Every new pixel is the
    /// average of the area it covers, which keeps small icons clean.
    pub fn fit(&self, n: usize) -> Self {
        let scale = self.width.max(self.height) as f32 / n.max(1) as f32;
        // For each new pixel along one axis: which old pixels it covers, and how much of each.
        let axis = |len: usize| -> Vec<Vec<(usize, f32)>> {
            let shift = (n as f32 * scale - len as f32) / 2.0;
            let cover = |i: usize| {
                let (from, to) = ((i as f32 * scale - shift).max(0.0), ((i + 1) as f32 * scale - shift).min(len as f32));
                let part = move |k: usize| (k, ((k + 1) as f32).min(to) - (k as f32).max(from));
                (from as usize..(to.max(0.0).ceil() as usize).min(len)).map(part).filter(|c| c.1 > 0.0).collect()
            };
            (0..n).map(cover).collect()
        };
        let (xs, ys) = (axis(self.width), axis(self.height));
        let mut rgba = Vec::with_capacity(n * n * 4);
        for y in &ys {
            for x in &xs {
                let mut sum = [0.0f32; 4];
                for (row, a) in y {
                    for (col, b) in x {
                        let at = (row * self.width + col) * 4;
                        let q = &self.rgba[at..at + 4];
                        let alpha = f32::from(q[3]) * a * b;
                        // Colours count by their opacity, or transparent edges would turn dark.
                        (0..3).for_each(|c| sum[c] += f32::from(q[c]) * alpha);
                        sum[3] += alpha;
                    }
                }
                let color = |c: usize| if sum[3] > 0.0 { (sum[c] / sum[3]).round() as u8 } else { 0 };
                rgba.extend([color(0), color(1), color(2), (sum[3] / (scale * scale)).round().min(255.0) as u8]);
            }
        }
        Self { width: n, height: n, rgba }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_keeps_colour_and_ignores_transparent_pixels() {
        let red = [255, 0, 0, 255];
        let solid = Picture { width: 6, height: 6, rgba: red.repeat(36) };
        assert_eq!(solid.fit(4).rgba, red.repeat(16));
        // Half red, half transparent black: still red, half as opaque.
        let half = Picture { width: 2, height: 2, rgba: [red, [0; 4], red, [0; 4]].concat() };
        assert_eq!(half.fit(1).rgba, [255, 0, 0, 128]);
        assert_eq!(half.fit(2), half);
    }

    #[test]
    fn white_symbols_are_recognised() {
        let two = |a: [u8; 4], b: [u8; 4]| Picture { width: 2, height: 1, rgba: [a, b].concat() }.is_white();
        assert!(two([255; 4], [0; 4]));
        assert!(!two([255; 4], [20, 90, 250, 255]));
        assert!(!two([0; 4], [0; 4]), "an empty picture is not white");
    }

    #[test]
    fn a_wide_picture_is_centred() {
        let wide = Picture { width: 4, height: 2, rgba: [9, 9, 9, 255].repeat(8) };
        let alpha: Vec<u8> = wide.fit(4).rgba.chunks(4).map(|p| p[3]).collect();
        assert_eq!(alpha, [[0; 4], [255; 4], [255; 4], [0; 4]].concat());
    }

    #[test]
    fn the_app_icon_is_a_valid_picture() {
        let p = Picture::decode(include_bytes!("../../packaging/taskwinlu.png")).unwrap();
        assert_eq!((p.width, p.height), (KEEP, KEEP));
        assert!(p.rgba.chunks(4).any(|p| p[3] == 255));
    }
}
