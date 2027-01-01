//! Settings page.

use super::theme::{ACCENTS, BODY, EDGE, PAD, Palette, strong};
use super::{Dialog, State, format as f, native_wayland, scroll, widgets};
use crate::config::Theme;
use crate::platform::{self, SHORTCUT, SHORTCUT_NOTE, Shortcut};
use crate::telemetry::model::Action;
use eframe::egui::{self, Align, RichText, Sense, Stroke, Ui, vec2};

fn row(ui: &mut Ui, p: &Palette, title: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    // A fine line between two rows, but not above the first.
    if ui.min_rect().height() > 1.0 {
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, p.border));
    }
    let height = if note.is_empty() { 44.0 } else { 56.0 };
    ui.horizontal(|ui| {
        ui.set_min_height(height);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            control(ui);
            ui.add_space(PAD);
            ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(if note.is_empty() { 13.0 } else { 10.0 });
                ui.label(RichText::new(title).color(p.text));
                if !note.is_empty() {
                    ui.add(egui::Label::new(RichText::new(note).small().color(p.muted)).wrap());
                    ui.add_space(8.0);
                }
            });
        });
    });
}

/// A titled part of the page: related rows on one surface.
fn group(ui: &mut Ui, p: &Palette, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(EDGE);
    ui.label(RichText::new(title).font(strong(BODY)).color(p.text));
    ui.add_space(2.0);
    widgets::card(ui, egui::Margin::symmetric(16, 0), p, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        body(ui);
    });
}

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State) {
    let out = egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        // One column in the middle, no wider than is easy to read across.
        let width = (ui.available_width() - 2.0 * EDGE).min(640.0);
        let side = (ui.available_width() - width) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.set_width(width);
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
                    row(ui, p, "Accent colour", "The first one follows the colour of your desktop", |ui| {
                        for (i, (name, _)) in ACCENTS.iter().enumerate().rev() {
                            let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                            ui.painter().circle_filled(rect.center(), 7.0, p.sample(i, st.accent));
                            if st.cfg.accent == i {
                                ui.painter().circle_stroke(rect.center(), 10.0, Stroke::new(1.5, p.text));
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
                    let (note, can) = match &st.shortcut {
                        None => (SHORTCUT_NOTE.to_owned(), false),
                        Some(Shortcut::On | Shortcut::Off) => (SHORTCUT_NOTE.to_owned(), true),
                        Some(Shortcut::Taken(who)) => (format!("{who} already has these keys. Free them there first."), false),
                        Some(Shortcut::Unavailable(why)) => (why.clone(), false),
                    };
                    row(ui, p, &format!("Open with {SHORTCUT}"), &note, |ui| {
                        ui.add_enabled_ui(can, |ui| {
                            let mut on = st.shortcut == Some(Shortcut::On);
                            if switch(ui, &mut on, "Open with a shortcut") {
                                st.shortcut = Some(if on { Shortcut::On } else { Shortcut::Off });
                                st.act([Action::SetShortcut(on)]);
                            }
                        });
                    });
                    #[cfg(target_os = "windows")]
                    if st.snap.cpu.temp_locked || st.snap.cpu.temp.is_some() && !crate::platform::is_admin() {
                        let note = "For everybody who uses this computer. Windows asks for an administrator when you change it";
                        row(ui, p, "Show the CPU temperature", note, |ui| {
                            let mut on = !st.snap.cpu.temp_locked;
                            if switch(ui, &mut on, "Show the CPU temperature") {
                                st.engine.act(Action::ShareTemperature(on), true);
                            }
                        });
                    }
                    let blocked = native_wayland();
                    let note = if blocked {
                        "Wayland does not let programs do this. Use the title bar menu, or start Task Winlu with WAYLAND_DISPLAY= to use X11."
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
                    if let Some(newest) = st.updates.newest.clone() {
                        row(ui, p, &format!("Task Winlu {newest} is available"), "", |ui| {
                            if let Some(file) = &st.updates.ready {
                                if widgets::main_button(ui, p, "Install and restart").clicked() {
                                    st.act([Action::InstallUpdate(file.clone())]);
                                }
                            } else if st.updates.loading {
                                ui.spinner();
                            } else if widgets::main_button(ui, p, "Download").clicked() {
                                st.get_update();
                            }
                        });
                    }
                    row(ui, p, concat!("Task Winlu ", env!("CARGO_PKG_VERSION")), &st.snap.os, |ui| {
                        ui.label(RichText::new(if platform::is_admin() { "Administrator" } else { "Standard rights" }).color(p.muted));
                    });
                    let note = if st.cfg.updates && st.updates.failed {
                        "GitHub could not be asked. The next try is in an hour."
                    } else {
                        "Asks GitHub at the start and then once a day. It downloads and installs nothing until you say so."
                    };
                    row(ui, p, "Tell me about new versions", note, |ui| {
                        switch(ui, &mut st.cfg.updates, "Tell me about new versions");
                    });
                    let keys = "Ctrl+F search, Del end task, Space pause, 1\u{2013}7 pages, arrows move, Enter properties, Esc back";
                    row(ui, p, "Shortcuts", keys, |_| {});
                    let note = "MIT licence, \u{a9} 2026 Mohammad Owais. Built from the work of many others.";
                    row(ui, p, "Free and open source", note, |ui| {
                        if widgets::button(ui, p, "Licences").clicked() {
                            st.dialog = Some(Dialog::Licences);
                        }
                    });
                });
                ui.add_space(EDGE);
            });
        });
    });
    scroll::hold(ui, &out);
}
