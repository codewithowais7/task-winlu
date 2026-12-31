//! Colours, fonts and egui style.

use crate::config::{Config, Theme};
use crate::platform::Fonts;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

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
    /// Background of the main button, dark enough for white text.
    pub fill: Color32,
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
    ("Violet", hex(0x8F80FF), hex(0x5B47E0)),
    ("Teal", hex(0x00A888), hex(0x008A70)),
    ("Blue", hex(0x3987E5), hex(0x2A78D6)),
    ("Rose", hex(0xE24D8B), hex(0xC93A76)),
    ("Amber", hex(0xC98500), hex(0xA66A00)),
];

// The five metric hues were checked for colour-blind separation on both surfaces.
const DARK: Palette = Palette {
    dark: true,
    bg: hex(0x12131C),
    panel: hex(0x1A1C28),
    raised: hex(0x252838),
    hover: hex(0x2C3043),
    border: hex(0x2B2E40),
    text: hex(0xEEF0F8),
    muted: hex(0x9BA1B8),
    accent: ACCENTS[0].1,
    fill: ACCENTS[0].2,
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
    bg: hex(0xF0F1F8),
    panel: hex(0xFFFFFF),
    raised: hex(0xE9EBF4),
    hover: hex(0xE1E4F0),
    border: hex(0xDCDFEB),
    text: hex(0x171926),
    muted: hex(0x596078),
    accent: ACCENTS[0].2,
    fill: ACCENTS[0].2,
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
        if dark { Self { accent: a.1, fill: a.2, ..DARK } } else { Self { accent: a.2, fill: a.2, ..LIGHT } }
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
            (TextStyle::Heading, strong(21.0)),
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
        v.window_corner_radius = CornerRadius::same(12);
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
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = r;
            w.expansion = 0.0;
        }
        // Surfaces are told apart by their tone. Lines are left for separators.
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        v.table.striped = false;
        v.table.hovered_row_fill = Some(p.raised);
        v.table.selected_row_fill = Some(p.panel.lerp_to_gamma(p.accent, if p.dark { 0.26 } else { 0.18 }));
        v.table.header_stroke = Stroke::new(1.0, p.border);
        v.table.resize_stroke = Some(Stroke::new(1.0, Color32::TRANSPARENT));
    });
}

/// Semibold, for the few things that should be read first.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

/// Uses the desktop's own typeface, so the app looks native and ships no font files.
pub fn fonts(system: impl FnOnce() -> Fonts) -> FontDefinitions {
    // Read once and kept, because every reopened window needs them again.
    static FILES: OnceLock<[Option<&'static [u8]>; 3]> = OnceLock::new();
    let [text, bold, mono] = *FILES.get_or_init(|| {
        let first = |files: &[PathBuf]| files.iter().find_map(|f| Some((f.clone(), &*std::fs::read(f).ok()?.leak())));
        let f = system();
        let text = first(&f.text);
        // A variable font holds every weight in one file.
        let same = text.clone().filter(|t| f.strong.contains(&t.0));
        let bold = same.or_else(|| first(&f.strong));
        [text, bold, first(&f.mono)].map(|x| x.map(|x| x.1))
    });
    let mut defs = FontDefinitions::default();
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let name = FontFamily::Name("strong".into());
    defs.families.insert(name.clone(), fallback);
    for (bytes, family) in [(text, FontFamily::Proportional), (bold.or(text), name.clone()), (mono, FontFamily::Monospace)] {
        let Some(bytes) = bytes else { continue };
        let mut data = FontData::from_static(bytes);
        if family == name {
            data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
        }
        let key = format!("system {family:?}");
        defs.font_data.insert(key.clone(), Arc::new(data));
        defs.families.entry(family).or_default().insert(0, key);
    }
    defs
}
