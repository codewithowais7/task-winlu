//! Colours, fonts and egui style.
//!
//! The window is grey. Colour stands for load: pale when a part of the computer is a little
//! busy, amber when it works, red when it is full. Red text is the only exception, for errors.

use crate::config::{Config, Theme};
use crate::platform::Fonts;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

type Ramp = [Color32; 4];

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// The frame of the window: tabs and status bar.
    pub bg: Color32,
    /// The page.
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub border: Color32,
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
    bg: hex(0x1B1B1B),
    panel: hex(0x262626),
    raised: hex(0x323232),
    hover: hex(0x3E3E3E),
    border: hex(0x393939),
    text: hex(0xEDEDEB),
    muted: hex(0xA6A6A2),
    accent: hex(0xEDEDEB),
    on_accent: hex(0x1B1B1B),
    bad: hex(0xFF7A66),
    cell: [hex(0x37322A), hex(0x65491A), hex(0x9C5413), hex(0xC03A16)],
    burn: [hex(0xCDBB88), hex(0xF0BC4C), hex(0xF0852A), hex(0xE84E22)],
};

const LIGHT: Palette = Palette {
    dark: false,
    bg: hex(0xDCDCD9),
    panel: hex(0xFFFFFF),
    raised: hex(0xEEEEEC),
    hover: hex(0xE2E2DF),
    border: hex(0xDADAD6),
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
        self.hover.lerp_to_gamma(self.accent, if self.dark { 0.10 } else { 0.08 })
    }
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        let font = |size: f32| FontId::new(size, FontFamily::Proportional);
        s.text_styles = [
            (TextStyle::Small, font(13.0)),
            (TextStyle::Body, font(14.5)),
            (TextStyle::Button, font(14.5)),
            (TextStyle::Heading, strong(24.0)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 3.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.menu_margin = Margin::same(4);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.interaction.selectable_labels = false;
        s.animation_time = 0.08;

        let v = &mut s.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = None;
        v.panel_fill = p.panel;
        v.window_fill = p.panel;
        v.extreme_bg_color = p.panel;
        v.faint_bg_color = p.raised;
        v.window_stroke = Stroke::new(1.0, p.hover);
        v.window_corner_radius = CornerRadius::same(4);
        v.menu_corner_radius = CornerRadius::same(4);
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
            w.corner_radius = CornerRadius::same(3);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        v.table.striped = false;
        v.table.hovered_row_fill = Some(p.raised);
        v.table.selected_row_fill = Some(p.selected());
        v.table.header_stroke = Stroke::new(1.0, p.border);
        v.table.resize_stroke = Some(Stroke::new(1.0, Color32::TRANSPARENT));
    });
}

/// Semibold, for the few things that should be read first.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

/// Barlow for what the app says, on every system. The desktop's own typeface follows it, for
/// program names in other scripts. The digits of these files all have the same width.
pub fn fonts(system: impl FnOnce() -> Fonts) -> FontDefinitions {
    const TEXT: &[u8] = include_bytes!("../../packaging/fonts/Barlow-Medium.ttf");
    const STRONG: &[u8] = include_bytes!("../../packaging/fonts/Barlow-SemiBold.ttf");
    // Read once and kept, because every reopened window needs them again.
    static FILES: OnceLock<[Option<&'static [u8]>; 2]> = OnceLock::new();
    let [other, mono] = *FILES.get_or_init(|| {
        let first = |files: &[PathBuf]| files.iter().find_map(|f| Some(&*std::fs::read(f).ok()?.leak()));
        let f = system();
        [first(&f.text), first(&f.mono)]
    });
    let mut defs = FontDefinitions::default();
    let mut add = |name: &str, bytes: Option<&'static [u8]>| {
        bytes.map(|b| {
            defs.font_data.insert(name.into(), Arc::new(FontData::from_static(b)));
            name.to_owned()
        })
    };
    let (text, bold) = (add("text", Some(TEXT)), add("strong", Some(STRONG)));
    let (other, mono) = (add("system", other), add("mono", mono));
    let last = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: Option<String>| first.into_iter().chain(other.clone()).chain(last.clone()).collect::<Vec<_>>();
    defs.families.insert(FontFamily::Proportional, family(text));
    defs.families.insert(FontFamily::Name("strong".into()), family(bold));
    defs.families.entry(FontFamily::Monospace).or_default().splice(0..0, mono);
    defs
}

#[cfg(test)]
mod tests {
    use super::*;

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
            for back in [p.bg, p.panel, p.raised] {
                assert!(contrast(p.muted, back) >= 4.5 && contrast(p.bad, back) >= 4.5);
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
