//! Settings page.

use super::theme::{ACCENTS, Palette, strong};
use super::{State, format as f, widgets};
use crate::config::Theme;
use crate::platform;
use eframe::egui::{self, Align, RichText, Sense, Stroke, Ui, vec2};

fn row(ui: &mut Ui, p: &Palette, title: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(42.0);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            control(ui);
            ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add_space(if note.is_empty() { 11.0 } else { 4.0 });
                ui.label(RichText::new(title).color(p.text));
                if !note.is_empty() {
                    ui.add(egui::Label::new(RichText::new(note).small().color(p.muted)).wrap());
                }
            });
        });
    });
}

/// A titled part of the page. The title stands beside its rows when there is room.
fn group(ui: &mut Ui, p: &Palette, title: &str, body: impl FnOnce(&mut Ui)) {
    let heading = RichText::new(title).font(strong(17.0)).color(p.text);
    ui.add_space(18.0);
    if ui.available_width() < 640.0 {
        ui.label(heading);
        body(ui);
        return;
    }
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(170.0, 42.0), egui::Layout::top_down(Align::Min), |ui| {
            ui.set_width(170.0);
            ui.add_space(10.0);
            ui.label(heading);
        });
        ui.vertical(|ui| body(ui));
    });
}

/// The Wayland protocol has no way for a program to keep itself on top.
fn native_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(780.0));
        let switch = |ui: &mut Ui, on: &mut bool, label: &str| {
            let r = widgets::toggle(ui, p, *on, label);
            if r.clicked() {
                *on = !*on;
            }
            r.clicked()
        };

        group(ui, p, "Appearance", |ui| {
            row(ui, p, "Theme", "", |ui| {
                let themes = [(Theme::Dark, "Dark"), (Theme::Light, "Light"), (Theme::System, "System")];
                widgets::choice(ui, p, &mut st.cfg.theme, &themes);
            });
            row(ui, p, "Accent colour", "", |ui| {
                for (i, (name, dark, light)) in ACCENTS.iter().enumerate().rev() {
                    let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    let color = if p.dark { *dark } else { *light };
                    ui.painter().rect_filled(rect.shrink(5.0), 2.0, color);
                    if st.cfg.accent == i {
                        ui.painter().rect_stroke(rect.shrink(1.5), 4.0, Stroke::new(1.5, p.text), egui::StrokeKind::Inside);
                    }
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, st.cfg.accent == i, *name));
                    if r.on_hover_text(*name).clicked() {
                        st.cfg.accent = i;
                    }
                }
            });
            row(ui, p, "Size", "Added to the display's own scaling", |ui| {
                let sizes = [(0.85, "85%"), (1.0, "100%"), (1.15, "115%"), (1.3, "130%"), (1.5, "150%")];
                widgets::choice(ui, p, &mut st.cfg.zoom, &sizes);
            });
        });

        group(ui, p, "Behaviour", |ui| {
            let blocked = native_wayland();
            let note = if blocked {
                "Wayland does not let programs do this. Use the title bar menu, or start Taskdeck with WAYLAND_DISPLAY= to use X11."
            } else {
                ""
            };
            row(ui, p, "Always on top", note, |ui| {
                ui.add_enabled_ui(!blocked, |ui| switch(ui, &mut st.cfg.always_on_top, "Always on top"));
            });
            let note = match &st.tray_error {
                Some(e) => format!("No tray is available here: {e}"),
                None => "Closing or minimizing hides the window, and history keeps recording".into(),
            };
            row(ui, p, "Keep running in the tray", &note, |ui| {
                if switch(ui, &mut st.cfg.keep_in_tray, "Keep running in the tray") {
                    st.sync_tray();
                }
            });
            row(ui, p, "Start minimized", "Needs the tray", |ui| {
                ui.add_enabled_ui(st.cfg.keep_in_tray, |ui| switch(ui, &mut st.cfg.start_minimized, "Start minimized"));
            });
            row(ui, p, "Confirm before force kill", "System processes always ask", |ui| {
                switch(ui, &mut st.cfg.confirm, "Confirm before force kill");
            });
        });

        group(ui, p, "History", |ui| {
            row(ui, p, "Keep history between sessions", "Saved every 10 minutes and on exit", |ui| {
                if switch(ui, &mut st.cfg.persist_history, "Keep history between sessions") {
                    st.engine.set_persist(st.cfg.persist_history);
                }
            });
            let used = st.engine.shared.history.read().map(|h| h.bytes()).unwrap_or(0);
            row(ui, p, "Memory used by 24 hours of history", "", |ui| {
                ui.label(f::bytes(used as u64));
            });
        });

        group(ui, p, "About", |ui| {
            row(ui, p, concat!("Taskdeck ", env!("CARGO_PKG_VERSION")), &st.snap.os, |ui| {
                ui.label(RichText::new(if platform::is_admin() { "Administrator" } else { "Standard rights" }).color(p.muted));
            });
            let keys = "Ctrl+F search, Del end task, Space pause, 1\u{2013}7 pages, arrows move, Enter properties, Esc back";
            row(ui, p, "Shortcuts", keys, |_| {});
        });
    });
}
