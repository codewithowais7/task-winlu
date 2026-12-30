//! Colours, fonts and egui style.

use crate::config::{Config, Theme};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub cpu: Color32,
    pub mem: Color32,
    pub disk: Color32,
    pub net: Color32,
    pub gpu: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub bad: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// `(name, dark step, light step)`
pub const ACCENTS: [(&str, Color32, Color32); 5] = [
    ("Blue", hex(0x3987E5), hex(0x2A78D6)),
    ("Teal", hex(0x00A888), hex(0x008A70)),
    ("Violet", hex(0x9085E9), hex(0x6A4CE2)),
    ("Rose", hex(0xE24D8B), hex(0xC93A76)),
    ("Amber", hex(0xC98500), hex(0xA66A00)),
];

// The five metric hues were checked for colour-blind separation on both surfaces.
const DARK: Palette = Palette {
    dark: true,
    bg: hex(0x0F1115),
    panel: hex(0x161A22),
    raised: hex(0x1D222C),
    hover: hex(0x232936),
    border: hex(0x272D39),
    text: hex(0xE7EAF0),
    muted: hex(0x939BAA),
    accent: ACCENTS[0].1,
    cpu: hex(0x3987E5),
    mem: hex(0x199E70),
    disk: hex(0xC98500),
    net: hex(0x9085E9),
    gpu: hex(0xE66767),
    good: hex(0x3FB950),
    warn: hex(0xFBB315),
    bad: hex(0xF0605D),
};

const LIGHT: Palette = Palette {
    dark: false,
    bg: hex(0xF5F6F8),
    panel: hex(0xFFFFFF),
    raised: hex(0xEFF1F4),
    hover: hex(0xE6E9EE),
    border: hex(0xDADEE5),
    text: hex(0x181B21),
    muted: hex(0x5C6472),
    accent: ACCENTS[0].2,
    cpu: hex(0x2A78D6),
    mem: hex(0x1BAF7A),
    disk: hex(0xEDA100),
    net: hex(0x4A3AA7),
    gpu: hex(0xE34948),
    good: hex(0x1A7F37),
    warn: hex(0x9A6700),
    bad: hex(0xCF222E),
};

impl Palette {
    pub fn pick(cfg: &Config, system_dark: bool) -> Self {
        let dark = match cfg.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => system_dark,
        };
        let a = ACCENTS[cfg.accent % ACCENTS.len()];
        if dark { Self { accent: a.1, ..DARK } } else { Self { accent: a.2, ..LIGHT } }
    }
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        let font = |size: f32| FontId::new(size, FontFamily::Proportional);
        s.text_styles = [
            (TextStyle::Small, font(11.5)),
            (TextStyle::Body, font(13.5)),
            (TextStyle::Button, font(13.5)),
            (TextStyle::Heading, font(20.0)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.interaction.selectable_labels = false;
        s.animation_time = 0.1;

        let v = &mut s.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = None;
        v.panel_fill = p.bg;
        v.window_fill = p.panel;
        v.extreme_bg_color = if p.dark { p.bg } else { p.panel };
        v.faint_bg_color = p.raised;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.35 } else { 0.22 });
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.warn_fg_color = p.warn;
        v.error_fg_color = p.bad;
        let r = CornerRadius::same(6);
        for (w, fill, fg) in [
            (&mut v.widgets.noninteractive, p.panel, p.text),
            (&mut v.widgets.inactive, p.raised, p.text),
            (&mut v.widgets.hovered, p.hover, p.text),
            (&mut v.widgets.active, p.hover, p.text),
            (&mut v.widgets.open, p.hover, p.text),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.fg_stroke = Stroke::new(1.0, fg);
            w.bg_stroke = Stroke::new(1.0, p.border);
            w.corner_radius = r;
            w.expansion = 0.0;
        }
    });
}

/// Uses the desktop's own typeface, so the app looks native and ships no font files.
pub fn fonts((ui, mono): (Vec<PathBuf>, Vec<PathBuf>)) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    for (files, family) in [(ui, FontFamily::Proportional), (mono, FontFamily::Monospace)] {
        if let Some(bytes) = files.iter().find_map(|f| std::fs::read(f).ok()) {
            let name = format!("system {family:?}");
            defs.font_data.insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
            defs.families.entry(family).or_default().insert(0, name);
        }
    }
    defs
}
