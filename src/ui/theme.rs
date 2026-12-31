//! Colours, fonts and egui style.
//!
//! The window is grey, and there is one other colour: the accent, which is the one the user chose
//! for the whole desktop. More of it stands for more load. Red text is the only exception, for errors.

use crate::config::{Config, Theme};
use crate::platform::{self, Wishes};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Distances and corners. Things stand on a grid of 4 points: boxes keep [`INSET`] from the edge
/// of the page and text keeps [`EDGE`], so titles, rows and buttons all line up.
pub const INSET: f32 = 8.0;
pub const PAD: f32 = 12.0;
pub const EDGE: f32 = 16.0;
/// Corner of a button or field. What lies inside of one is rounder by its margin less.
pub const ROUND: f32 = 5.0;
/// Corner of a card.
pub const CARD: f32 = 8.0;
/// Text of controls.
pub const BODY: f32 = 13.5;
/// Text of tables.
pub const CELL: f32 = 12.5;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// The frame of the window: the title bar and the pages on the left. It fades to `foot`.
    pub bg: Color32,
    pub foot: Color32,
    /// The page.
    pub panel: Color32,
    /// What belongs together lies on a card, which is a little closer to the eye than the page.
    pub card: Color32,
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
    /// Switches, focus, the main button and the lines of graphs, with the text on them.
    pub accent: Color32,
    pub on_accent: Color32,
    pub bad: Color32,
    /// Strength and hue of the accent.
    tint: (f32, f32),
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// White or black that covers `a` of 255.
const fn veil(white: bool, a: u8) -> Color32 {
    if white { Color32::from_rgba_premultiplied(a, a, a, a) } else { Color32::from_black_alpha(a) }
}

/// Strength and hue of a colour as the eye sees them (Oklch).
fn tint(c: Color32) -> (f32, f32) {
    let [r, g, b, _] = egui::Rgba::from(c).to_array();
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let x = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let y = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    (x.hypot(y), y.atan2(x))
}

/// The colour with this lightness, strength and hue. The same lightness looks equally light in
/// every hue, so text stays readable whatever accent the user has.
fn tone(light: f32, strength: f32, hue: f32) -> Color32 {
    let rgb = |c: f32| {
        let (x, y) = (c * hue.cos(), c * hue.sin());
        let l = (light + 0.396_337_78 * x + 0.215_803_76 * y).powi(3);
        let m = (light - 0.105_561_346 * x - 0.063_854_17 * y).powi(3);
        let s = (light - 0.089_484_18 * x - 1.291_485_5 * y).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    };
    // A screen cannot show every strong colour, so it gets paler until it can.
    let fits = |c: &f32| rgb(*c).iter().all(|v| (-0.001..=1.001).contains(v));
    let c = (0..=20).map(|i| strength * (1.0 - i as f32 / 20.0)).find(fits).unwrap_or(0.0);
    let [r, g, b] = rgb(c).map(|v| v.clamp(0.0, 1.0));
    egui::Rgba::from_rgb(r, g, b).into()
}

/// What the user can choose. The first one follows the desktop.
pub const ACCENTS: [(&str, Color32); 6] = [
    ("Like the system", hex(0x4C7FE0)),
    ("Blue", hex(0x2F74D0)),
    ("Green", hex(0x2B8055)),
    ("Rose", hex(0xC2416F)),
    ("Violet", hex(0x7A5CC8)),
    ("Graphite", hex(0x808080)),
];

const DARK: Palette = Palette {
    dark: true,
    bg: hex(0x202020),
    foot: hex(0x1D1D1D),
    panel: hex(0x191919),
    card: hex(0x222222),
    float: hex(0x2B2B2B),
    raised: veil(true, 14),
    hover: veil(true, 24),
    border: veil(true, 22),
    thumb: hex(0x4A4A4A),
    text: hex(0xFFFFFF),
    muted: hex(0xB2B2B2),
    accent: hex(0xFFFFFF),
    on_accent: hex(0x111111),
    bad: hex(0xFF99A4),
    tint: (0.0, 0.0),
};

const LIGHT: Palette = Palette {
    dark: false,
    bg: hex(0xF1F1F1),
    foot: hex(0xF3F3F3),
    panel: hex(0xFAFAFA),
    card: hex(0xFFFFFF),
    float: hex(0xFFFFFF),
    raised: veil(false, 11),
    hover: veil(false, 20),
    border: veil(false, 22),
    thumb: hex(0xFFFFFF),
    text: hex(0x1A1A1A),
    muted: hex(0x5C5C5C),
    accent: hex(0x1A1A1A),
    on_accent: hex(0xFFFFFF),
    bad: hex(0xB3261E),
    tint: (0.0, 0.0),
};

impl Palette {
    /// `system` is the accent of the desktop, where it has one.
    pub fn pick(cfg: &Config, system_dark: bool, system: Option<Color32>) -> Self {
        let dark = match cfg.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => system_dark,
        };
        let i = cfg.accent % ACCENTS.len();
        let (strength, hue) = tint(system.filter(|_| i == 0).unwrap_or(ACCENTS[i].1));
        // Neither shrill nor, for anything that is not plainly grey, dull.
        let strength = if strength < 0.02 { 0.0 } else { strength.clamp(0.09, 0.17) };
        let base = if dark { DARK } else { LIGHT };
        let of = |light, part| tone(light, strength * part, hue);
        Self {
            bg: if dark { of(0.245, 0.11) } else { of(0.955, 0.05) },
            accent: if dark { of(0.78, 0.85) } else { of(0.50, 1.0) },
            tint: (strength, hue),
            ..base
        }
    }

    /// The colour a choice would give, to show it in the settings.
    pub fn sample(&self, i: usize, system: Option<Color32>) -> Color32 {
        let theme = if self.dark { Theme::Dark } else { Theme::Light };
        Self::pick(&Config { accent: i, theme, ..Config::default() }, self.dark, system).accent
    }

    /// Background of a table cell, for a load from 0 to 1. Text stays readable on all of it.
    pub fn cell(&self, load: f32) -> Color32 {
        let t = if load.is_nan() { 0.0 } else { load.clamp(0.0, 1.0) };
        let (light, part) = if self.dark { ((0.262, 0.505), (0.36, 1.0)) } else { ((0.965, 0.775), (0.10, 0.85)) };
        let mix = |(a, b): (f32, f32)| a + (b - a) * t;
        // Orange and red look like a warning long before blue does, so the quiet end of them is paler.
        let warm = 0.45 * (self.tint.1 - 0.8).cos().max(0.0) * (1.0 - t);
        tone(mix(light), self.tint.0 * mix(part) * (1.0 - warm), self.tint.1)
    }

    pub fn selected(&self) -> Color32 {
        veil(self.dark, if self.dark { 30 } else { 22 })
    }

    /// A soft shadow under something that floats `height` points above the page.
    pub fn shadow(&self, height: u8) -> Shadow {
        let color = Color32::from_black_alpha(if self.dark { 110 } else { 40 });
        Shadow { offset: [0, height as i8], blur: height.saturating_mul(3), spread: 0, color }
    }

    /// The fine line around what floats.
    pub fn rim(&self) -> Stroke {
        Stroke::new(1.0, veil(self.dark, if self.dark { 26 } else { 24 }))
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
            (TextStyle::Heading, font(24.0)),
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
        s.animation_time = if calm { 0.0 } else { 0.12 };
        s.scroll_animation = if calm { egui::style::ScrollAnimation::none() } else { egui::style::ScrollAnimation::default() };

        let v = &mut s.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = None;
        v.panel_fill = p.panel;
        v.window_fill = p.float;
        v.extreme_bg_color = p.panel;
        v.faint_bg_color = p.raised;
        v.window_stroke = p.rim();
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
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
        v.table.row_stroke = Stroke::NONE;
        // The rows have highlights of their own.
        v.indent_has_left_vline = false;
        v.table.hovered_row_fill = Some(Color32::TRANSPARENT);
        v.table.selected_row_fill = Some(Color32::TRANSPARENT);
        v.table.header_stroke = Stroke::new(1.0, p.border);
        v.table.resize_stroke = Some(Stroke::new(1.0, Color32::TRANSPARENT));
    });
}

/// Style of the menus: each line is a roomy target, with little between two of them.
pub fn menu(s: &mut egui::Style) {
    egui::containers::menu::menu_style(s);
    s.spacing.button_padding = egui::vec2(10.0, 2.0);
    s.spacing.item_spacing.y = 2.0;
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

    /// The colour the user chose for all programs.
    pub fn accent(&self) -> Option<Color32> {
        self.wishes.accent.map(|[r, g, b]| Color32::from_rgb(r, g, b))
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
            let old = self.wishes;
            self.wishes = Wishes { dark: new.dark.or(old.dark), calm: new.calm.or(old.calm), accent: new.accent.or(old.accent) };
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
            tell.send(Wishes { dark, calm, accent: None }).unwrap();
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
        let p = Palette::pick(&Config::default(), true, None);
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
        // Every accent of the app, and all kinds that a desktop may have.
        let desktops = (0..24).map(|i| (0, Some(tone(0.6, 0.2, i as f32 * 0.262))));
        let extremes = [0x000000, 0xFFFFFF, 0xFFFF00, 0x0000FF, 0x00FF00].map(|v| (0, Some(hex(v))));
        for (i, system) in (0..ACCENTS.len()).map(|i| (i, None)).chain(desktops).chain(extremes) {
            for theme in [Theme::Dark, Theme::Light] {
                let p = Palette::pick(&Config { accent: i, theme, ..Config::default() }, true, system);
                for load in 0..=20 {
                    let c = contrast(p.text, p.cell(load as f32 / 20.0));
                    assert!(c >= 4.5, "accent {i} {system:?}, load {load}: {c}");
                }
                assert!(contrast(p.muted, p.cell(0.0)) >= 4.5, "a quiet number, accent {i} {system:?}");
                assert!(contrast(p.accent, p.on_accent) >= 4.5, "accent {i} {system:?}");
                assert!(contrast(p.accent, p.card) >= 3.0, "a line in a graph, accent {i} {system:?}");
                for back in [p.bg, p.foot, p.panel, p.card, p.float] {
                    for fill in [Color32::TRANSPARENT, p.raised, p.selected()] {
                        let back = back.blend(fill);
                        assert!(contrast(p.muted, back) >= 4.5 && contrast(p.text, back) >= 7.0, "{back:?}");
                    }
                    assert!(contrast(p.bad, back) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn more_load_is_more_colour_and_the_scale_has_an_end() {
        for theme in [Theme::Dark, Theme::Light] {
            let p = Palette::pick(&Config { theme, ..Config::default() }, true, None);
            let away: Vec<f32> = (0..=10).map(|i| contrast(p.panel, p.cell(i as f32 / 10.0))).collect();
            assert!(away.is_sorted() && away[0] < 1.25 && away[10] > 1.6, "{away:?}");
            assert_eq!((p.cell(7.0), p.cell(f32::NAN)), (p.cell(1.0), p.cell(0.0)));
        }
    }

    #[test]
    fn the_accent_of_the_desktop_counts_only_until_the_user_chooses_another() {
        let purple = Some(hex(0x9A4FB0));
        let accent = |i, system| Palette::pick(&Config { accent: i, ..Config::default() }, true, system).accent;
        assert_ne!(accent(0, purple), accent(0, None));
        assert_eq!(accent(2, purple), accent(2, None));
        let (before, after) = (tint(hex(0x9A4FB0)).1, tint(accent(0, purple)).1);
        assert!((before - after).abs() < 0.1, "the hue stays: {before} and {after}");
    }
}
