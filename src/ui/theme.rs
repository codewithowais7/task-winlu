//! Colours, fonts and egui style.
//!
//! The window is grey. Colour stands for load: pale when a part of the computer is a little
//! busy, amber when it works, red when it is full. Red text is the only exception, for errors.

use crate::config::{Config, Theme};
use crate::platform::{self, Wishes};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Distances and corners. Things stand on a grid of 4 points: boxes keep [`INSET`] from the edge
/// of the window and text keeps [`EDGE`], so highlights, tabs and buttons all line up.
pub const INSET: f32 = 8.0;
pub const PAD: f32 = 12.0;
pub const EDGE: f32 = INSET + PAD;
/// Corner of a button or field. What lies inside of one is rounder by its margin less.
pub const ROUND: f32 = 7.0;
/// Text of controls and tables.
pub const BODY: f32 = 13.5;

type Ramp = [Color32; 4];

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// The frame of the window: tabs and status bar.
    pub bg: Color32,
    /// The page.
    pub panel: Color32,
    /// Menus, dialogs and notices, which float above the page.
    pub float: Color32,
    /// Fill of controls. Transparent, like the next two, so it suits every surface.
    pub raised: Color32,
    pub hover: Color32,
    pub border: Color32,
    /// The moving part of a control.
    pub thumb: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Switches, focus and the main button, with the text on them.
    pub accent: Color32,
    pub on_accent: Color32,
    pub bad: Color32,
    cell: Ramp,
    burn: Ramp,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// White or black that covers `a` of 255.
const fn veil(white: bool, a: u8) -> Color32 {
    if white { Color32::from_rgba_premultiplied(a, a, a, a) } else { Color32::from_black_alpha(a) }
}

/// `(name, dark step, light step)`
pub const ACCENTS: [(&str, Color32, Color32); 5] = [
    ("Graphite", DARK.text, LIGHT.text),
    ("Blue", hex(0x2F74D0), hex(0x1F62BA)),
    ("Green", hex(0x2B8055), hex(0x1F7048)),
    ("Rose", hex(0xC2416F), hex(0xB03060)),
    ("Violet", hex(0x7A5CC8), hex(0x6446B4)),
];

const DARK: Palette = Palette {
    dark: true,
    bg: hex(0x262626),
    panel: hex(0x1C1C1C),
    float: hex(0x2C2C2C),
    raised: veil(true, 18),
    hover: veil(true, 32),
    border: veil(true, 20),
    thumb: hex(0x5C5C5C),
    text: hex(0xEDEDEB),
    muted: hex(0xB0B0AC),
    accent: hex(0xEDEDEB),
    on_accent: hex(0x1B1B1B),
    bad: hex(0xFF7A66),
    cell: [hex(0x322D23), hex(0x65491A), hex(0x9C5413), hex(0xC03A16)],
    burn: [hex(0xCDBB88), hex(0xF0BC4C), hex(0xF0852A), hex(0xE84E22)],
};

const LIGHT: Palette = Palette {
    dark: false,
    bg: hex(0xF3F3F2),
    panel: hex(0xFFFFFF),
    float: hex(0xFFFFFF),
    raised: veil(false, 13),
    hover: veil(false, 24),
    border: veil(false, 24),
    thumb: hex(0xFFFFFF),
    text: hex(0x1C1C1B),
    muted: hex(0x5F5F5B),
    accent: hex(0x1C1C1B),
    on_accent: hex(0xFFFFFF),
    bad: hex(0xB3261E),
    cell: [hex(0xFFF8E1), hex(0xFFE294), hex(0xFFBE5C), hex(0xFF8A52)],
    burn: [hex(0xAE964E), hex(0xCB8E0C), hex(0xD9660E), hex(0xC6330F)],
};

fn ramp(stops: &Ramp, t: f32) -> Color32 {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) } * (stops.len() - 1) as f32;
    let i = (t as usize).min(stops.len() - 2);
    stops[i].lerp_to_gamma(stops[i + 1], t - i as f32)
}

impl Palette {
    pub fn pick(cfg: &Config, system_dark: bool) -> Self {
        let dark = match cfg.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => system_dark,
        };
        let base = if dark { DARK } else { LIGHT };
        match cfg.accent % ACCENTS.len() {
            0 => base,
            i => Self { accent: if dark { ACCENTS[i].1 } else { ACCENTS[i].2 }, on_accent: Color32::WHITE, ..base },
        }
    }

    /// Background of a table cell, for a load from 0 to 1. Text stays readable on all of it.
    pub fn cell(&self, load: f32) -> Color32 {
        ramp(&self.cell, load)
    }

    /// Lines and areas of a graph, for a load from 0 to 1.
    pub fn burn(&self, load: f32) -> Color32 {
        ramp(&self.burn, load)
    }

    pub fn selected(&self) -> Color32 {
        self.accent.gamma_multiply(if self.dark { 0.12 } else { 0.10 })
    }

    /// A soft shadow under something that floats `height` points above the page.
    pub fn shadow(&self, height: u8) -> Shadow {
        let color = Color32::from_black_alpha(if self.dark { 120 } else { 46 });
        Shadow { offset: [0, height as i8], blur: height.saturating_mul(3), spread: 0, color }
    }

    /// The fine line around what floats.
    pub fn rim(&self) -> Stroke {
        Stroke::new(1.0, veil(self.dark, if self.dark { 30 } else { 28 }))
    }
}

/// `calm` leaves out all movement.
pub fn apply(ctx: &egui::Context, p: &Palette, calm: bool) {
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        let font = |size: f32| FontId::new(size, FontFamily::Proportional);
        s.text_styles = [
            (TextStyle::Small, font(12.0)),
            (TextStyle::Body, font(BODY)),
            (TextStyle::Button, font(BODY)),
            (TextStyle::Heading, strong(22.0)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.menu_margin = Margin::same(5);
        // Over the page, there only while someone scrolls or points at the list.
        s.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 8.0,
            floating_width: 6.0,
            bar_outer_margin: 3.0,
            handle_min_length: 36.0,
            active_handle_opacity: 0.28,
            interact_handle_opacity: 0.5,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            ..egui::style::ScrollStyle::floating()
        };
        s.spacing.scroll.kinetic.rubber_band = !calm;
        s.interaction.selectable_labels = false;
        s.animation_time = if calm { 0.0 } else { 0.14 };
        s.scroll_animation = if calm { egui::style::ScrollAnimation::none() } else { egui::style::ScrollAnimation::default() };

        let v = &mut s.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = None;
        v.panel_fill = p.panel;
        v.window_fill = p.float;
        v.extreme_bg_color = p.panel;
        v.faint_bg_color = p.raised;
        v.window_stroke = p.rim();
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(ROUND as u8 + 4);
        v.window_shadow = p.shadow(16);
        v.popup_shadow = p.shadow(8);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = p.muted.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.warn_fg_color = p.text;
        v.error_fg_color = p.bad;
        for (w, fill) in [
            (&mut v.widgets.noninteractive, p.panel),
            (&mut v.widgets.inactive, p.raised),
            (&mut v.widgets.hovered, p.hover),
            (&mut v.widgets.active, p.hover),
            (&mut v.widgets.open, p.hover),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.fg_stroke = Stroke::new(1.0, p.text);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(ROUND as u8 - 1);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        v.table.striped = false;
        // The rows have rounded highlights of their own.
        v.indent_has_left_vline = false;
        v.table.hovered_row_fill = Some(Color32::TRANSPARENT);
        v.table.selected_row_fill = Some(Color32::TRANSPARENT);
        v.table.header_stroke = Stroke::new(1.0, p.border);
        v.table.resize_stroke = Some(Stroke::new(1.0, Color32::TRANSPARENT));
    });
}

/// Semibold, for the few things that should be read first.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

/// Inter for what the app says, on every system. The desktop's own typeface follows it, for
/// program names in other scripts. The digits of these files all have the same width.
pub fn fonts(system: impl FnOnce() -> Vec<PathBuf>) -> FontDefinitions {
    const TEXT: &[u8] = include_bytes!("../../packaging/fonts/Inter-Text.ttf");
    const STRONG: &[u8] = include_bytes!("../../packaging/fonts/Inter-SemiBold.ttf");
    // Read once and kept, because every reopened window needs them again.
    static OTHER: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    let other = *OTHER.get_or_init(|| system().iter().find_map(|f| Some(&*std::fs::read(f).ok()?.leak())));
    let mut defs = FontDefinitions::default();
    let mut add = |name: &str, bytes: Option<&'static [u8]>| {
        bytes.map(|b| {
            defs.font_data.insert(name.into(), Arc::new(FontData::from_static(b)));
            name.to_owned()
        })
    };
    let (text, bold) = (add("text", Some(TEXT)), add("strong", Some(STRONG)));
    let other = add("system", other);
    let last = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: Option<String>| first.into_iter().chain(other.clone()).chain(last.clone()).collect::<Vec<_>>();
    defs.families.insert(FontFamily::Proportional, family(text));
    defs.families.insert(FontFamily::Name("strong".into()), family(bold));
    defs
}

/// Follows what the user wishes for all programs. The window library knows little of it.
pub struct Desktop {
    tell: Sender<Wishes>,
    answer: Receiver<Wishes>,
    wishes: Wishes,
}

impl Desktop {
    /// Waits for the first answer when it is `needed`, so that no window flashes in the wrong
    /// theme. That takes a few milliseconds.
    pub fn new(ctx: &egui::Context, needed: bool) -> Self {
        let (tell, answer) = channel();
        let mut d = Self { tell, answer, wishes: Wishes::default() };
        d.ask(ctx);
        if needed {
            d.wishes = d.answer.recv_timeout(Duration::from_millis(150)).unwrap_or_default();
        }
        d
    }

    fn ask(&self, ctx: &egui::Context) {
        let (tell, ctx) = (self.tell.clone(), ctx.clone());
        let ask = move || {
            _ = tell.send(platform::wishes());
            ctx.request_repaint();
        };
        // On Linux another program has to answer.
        if cfg!(target_os = "linux") { _ = std::thread::spawn(ask) } else { ask() }
    }

    /// The user wishes for less motion.
    pub fn calm(&self) -> bool {
        self.wishes.calm == Some(true)
    }

    /// Passes the theme on to egui. Asks again when the user comes back to the window, perhaps
    /// from the settings of the system.
    pub fn follow(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if input.events.contains(&egui::Event::WindowFocused(true)) {
            self.ask(ctx);
        }
        for new in self.answer.try_iter() {
            self.wishes = Wishes { dark: new.dark.or(self.wishes.dark), calm: new.calm.or(self.wishes.calm) };
        }
        if let Some(dark) = self.wishes.dark {
            input.system_theme = Some(if dark { egui::Theme::Dark } else { egui::Theme::Light });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wish_of_the_desktop_reaches_egui() {
        let (tell, answer) = channel();
        let mut d = Desktop { tell: tell.clone(), answer, wishes: Wishes::default() };
        let mut follow = |dark, calm| {
            tell.send(Wishes { dark, calm }).unwrap();
            let mut input = egui::RawInput::default();
            d.follow(&egui::Context::default(), &mut input);
            (input.system_theme, d.calm())
        };
        let (light, dark) = (Some(egui::Theme::Light), Some(egui::Theme::Dark));
        assert_eq!(follow(None, None), (None, false));
        assert_eq!(follow(Some(false), Some(true)), (light, true));
        // It did not answer this time. That is no new wish.
        assert_eq!(follow(None, None), (light, true));
        assert_eq!(follow(Some(true), Some(false)), (dark, false));
    }

    #[test]
    fn a_list_jumps_to_a_row_when_less_motion_is_wished() {
        let p = Palette::pick(&Config::default(), true);
        // How far a list is right after a key sent it to its end, which is at 1700.
        let list = |calm: bool| {
            let ctx = egui::Context::default();
            // The wish may change while the window is open.
            for calm in [!calm, calm] {
                apply(&ctx, &p, calm);
            }
            let mut at = 0.0;
            for i in 0..3 {
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
                let input = egui::RawInput { time: Some(f64::from(i) / 60.0), screen_rect, ..Default::default() };
                let out = ctx.run_ui(input, |ui| {
                    let list = egui::ScrollArea::vertical().show(ui, |ui| {
                        let (_, all) = ui.allocate_space(egui::vec2(100.0, 2000.0));
                        if i == 1 {
                            ui.scroll_to_rect(all.with_min_y(all.bottom() - 1.0), None);
                        }
                    });
                    at = list.state.clamped_offset().y;
                });
                out.drop_without_applying_deltas();
            }
            at
        };
        assert!((0.0..500.0).contains(&list(false)), "glides, now at {}", list(false));
        assert!(list(true) > 1600.0, "is there at once, not at {}", list(true));
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        light(a).max(light(b)) / light(a).min(light(b))
    }

    #[test]
    fn text_is_readable_on_every_load_and_surface() {
        for p in [DARK, LIGHT] {
            for i in 0..=20 {
                let c = contrast(p.text, p.cell(i as f32 / 20.0));
                assert!(c >= 4.5, "load {i}: {c}");
            }
            for back in [p.bg, p.panel, p.float] {
                for fill in [Color32::TRANSPARENT, p.raised, p.selected()] {
                    let back = back.blend(fill);
                    assert!(contrast(p.muted, back) >= 4.5 && contrast(p.text, back) >= 7.0, "{back:?}");
                }
                assert!(contrast(p.bad, back) >= 4.5);
            }
        }
        for (i, (name, ..)) in ACCENTS.iter().enumerate() {
            for theme in [Theme::Dark, Theme::Light] {
                let p = Palette::pick(&Config { accent: i, theme, ..Config::default() }, true);
                assert!(contrast(p.accent, p.on_accent) >= 4.5, "{name}");
            }
        }
    }

    #[test]
    fn a_load_beyond_the_scale_keeps_the_last_colour() {
        assert_eq!((DARK.burn(7.0), DARK.burn(f32::NAN)), (DARK.burn[3], DARK.burn[0]));
    }
}
