//! Program icons. They are read on their own thread, so a slow disk never delays the window,
//! and each one is scaled once to the exact pixels it covers.

use crate::platform::{self, Picture};
use crate::telemetry::engine::Shared;
use crate::telemetry::model::Str;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::emath::GuiRounding;
use eframe::egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2};
use std::collections::HashMap;
use std::sync::Arc;

/// Programs come and go all day. Past this many, start over instead of growing forever.
const LIMIT: usize = 600;

#[derive(Default)]
struct Thumb {
    source: Option<Picture>,
    /// Drawn in the text colour, so it shows on every background.
    symbol: bool,
    /// One texture per size in pixels.
    textures: Vec<(usize, TextureHandle)>,
}

impl Thumb {
    fn paint(&mut self, ui: &Ui, rect: Rect, tint: Color32) -> bool {
        let Some(source) = &self.source else { return false };
        let ppp = ui.ctx().pixels_per_point();
        let n = (rect.width() * ppp).round().max(1.0) as usize;
        if !self.textures.iter().any(|t| t.0 == n) {
            let p = source.fit(n);
            let image = ColorImage::from_rgba_unmultiplied([n, n], &p.rgba);
            self.textures.push((n, ui.ctx().load_texture("icon", image, TextureOptions::NEAREST)));
        }
        let Some((_, texture)) = self.textures.iter().find(|t| t.0 == n) else { return false };
        // On whole pixels, so nothing is blurred by a second scaling.
        let at = Rect::from_min_size(rect.min.round_to_pixels(ppp), Vec2::splat(n as f32 / ppp));
        ui.painter().image(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
        true
    }
}

pub struct Thumbs {
    ask: Sender<Str>,
    found: Receiver<(Str, Option<Picture>)>,
    known: HashMap<Str, Thumb>,
    app: Thumb,
}

impl Thumbs {
    pub fn start(shared: Arc<Shared>) -> Self {
        let (ask, asked) = unbounded::<Str>();
        let (tell, found) = unbounded();
        let work = move || {
            for key in asked {
                let picture = platform::icon(&key);
                let some = picture.is_some();
                if tell.send((key, picture)).is_err() {
                    return;
                }
                if some {
                    shared.repaint();
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("icons".into()).stack_size(1024 * 1024).spawn(work) {
            eprintln!("taskdeck: cannot start icons thread: {e}");
        }
        let app = Thumb { source: Picture::decode(include_bytes!("../../packaging/taskdeck.png")), ..Thumb::default() };
        Self { ask, found, known: HashMap::new(), app }
    }

    /// Textures belong to one window and end with it.
    pub fn new_window(&mut self) {
        self.known.values_mut().for_each(|t| t.textures.clear());
        self.app.textures.clear();
    }

    /// Takes in what the thread has found since the last frame.
    pub fn receive(&mut self) {
        while let Ok((key, source)) = self.found.try_recv() {
            let symbol = source.as_ref().is_some_and(Picture::is_white);
            self.known.insert(key, Thumb { source, symbol, ..Thumb::default() });
        }
    }

    /// Paints the icon called `key`. Returns false while there is none to show.
    pub fn paint(&mut self, ui: &Ui, rect: Rect, key: &Str, opacity: f32) -> bool {
        if key.is_empty() {
            return false;
        }
        if let Some(t) = self.known.get_mut(key) {
            let tint = if t.symbol { ui.visuals().text_color() } else { Color32::WHITE };
            return t.paint(ui, rect, tint.gamma_multiply(opacity));
        }
        if self.known.len() >= LIMIT {
            self.known.clear();
        }
        self.known.insert(key.clone(), Thumb::default());
        self.ask.send(key.clone()).ok();
        false
    }

    pub fn paint_app(&mut self, ui: &Ui, rect: Rect) {
        self.app.paint(ui, rect, Color32::WHITE);
    }
}
