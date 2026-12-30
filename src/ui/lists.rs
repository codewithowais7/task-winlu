//! Startup apps and services.

use super::theme::Palette;
use super::{State, format as f, icons, widgets};
use crate::platform;
use crate::telemetry::engine::Job;
use crate::telemetry::model::*;
use eframe::egui::{self, Align, RichText, Sense, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Lists {
    asked: [Option<Instant>; 2],
    running_only: bool,
    selected: Option<(String, bool)>,
}

const REFRESH: Duration = Duration::from_secs(5);

/// Refreshes a list while its page is visible.
fn poll(st: &mut State, i: usize, job: Job) {
    if !st.paused && st.lists.asked[i].is_none_or(|t| t.elapsed() > REFRESH) {
        st.lists.asked[i] = Some(Instant::now());
        st.engine.request(job);
    }
}

fn hit(query: &str, fields: &[&str]) -> bool {
    let hay = fields.join(" ").to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

fn ready<T>(ui: &mut Ui, p: &Palette, list: Option<Result<Arc<Vec<T>>, String>>) -> Option<Arc<Vec<T>>> {
    match list {
        None => {
            ui.centered_and_justified(egui::Ui::spinner);
            None
        }
        Some(Err(e)) => {
            widgets::empty(ui, p, "This list is not available", &e);
            None
        }
        Some(Ok(l)) => Some(l),
    }
}

fn table<'a>(ui: &'a mut Ui, id: &str, titles: &[&str], cols: Vec<Column>, p: &Palette) -> egui_extras::Table<'a> {
    let mut b = TableBuilder::new(ui)
        .id_salt(id)
        .sense(Sense::click())
        .resizable(true)
        .auto_shrink(false)
        .cell_layout(egui::Layout::left_to_right(Align::Center));
    for c in cols {
        b = b.column(c.clip(true));
    }
    b.header(32.0, |mut h| {
        for t in titles {
            h.col(|ui| _ = ui.label(RichText::new(*t).size(12.5).color(p.muted)));
        }
    })
}

/// A column that follows the width of the window.
fn rest() -> Column {
    Column::remainder().at_least(120.0).resizable(false)
}

fn text(ui: &mut Ui, s: &str, color: egui::Color32) {
    let r = ui.add(egui::Label::new(RichText::new(s).color(color)).truncate());
    if s.len() > 24 {
        r.on_hover_text(s);
    }
}

pub fn startup(ui: &mut Ui, p: &Palette, st: &mut State) {
    poll(st, 0, Job::Startup);
    let Some(all) = ready(ui, p, st.engine.shared.startup()) else { return };
    let list: Vec<&StartupItem> = all.iter().filter(|i| hit(&st.query, &[&i.name, &i.command, i.source.label()])).collect();
    let on = all.iter().filter(|i| i.enabled).count();
    ui.label(RichText::new(format!("{on} of {} programs start when you sign in", all.len())).color(p.muted));
    ui.add_space(6.0);
    if list.is_empty() {
        return widgets::empty(ui, p, "No startup apps found", "Programs that start with your session appear here.");
    }
    let mut change = None;
    widgets::card(p).inner_margin(8).show(ui, |ui| {
        let cols = vec![
            Column::initial(220.0).at_least(120.0),
            rest(),
            Column::initial(150.0),
            Column::initial(70.0),
            Column::initial(130.0),
        ];
        table(ui, "startup", &["Name", "Command", "Type", "Scope", "Status"], cols, p).body(|body| {
            body.rows(36.0, list.len(), |mut row| {
                let i = list[row.index()];
                row.col(|ui| {
                    let (at, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    if !st.thumbs.paint(ui, at, &platform::icon_key(&i.command).into(), 1.0) {
                        icons::paint(ui.painter(), at.shrink(1.5), icons::Icon::Program, p.muted.gamma_multiply(0.7));
                    }
                    ui.add_space(2.0);
                    text(ui, &i.name, p.text);
                });
                row.col(|ui| text(ui, &i.command, p.muted));
                row.col(|ui| text(ui, i.source.label(), p.muted));
                row.col(|ui| text(ui, i.source.scope(), p.muted));
                row.col(|ui| {
                    if widgets::toggle(ui, p, i.enabled, &i.name).clicked() {
                        change = Some(Action::Startup(i.clone(), !i.enabled));
                    }
                    text(ui, if i.enabled { "Enabled" } else { "Disabled" }, if i.enabled { p.text } else { p.muted });
                });
            });
        });
    });
    st.act(change);
}

fn operations(s: &Service) -> Vec<(ServiceOp, &'static str)> {
    let mut ops = if s.running {
        vec![(ServiceOp::Stop, "Stop"), (ServiceOp::Restart, "Restart")]
    } else {
        vec![(ServiceOp::Start, "Start")]
    };
    match s.startup.as_str() {
        "Enabled" | "Automatic" => ops.push((ServiceOp::Disable, "Disable at startup")),
        "Disabled" | "Manual" => ops.push((ServiceOp::Enable, "Enable at startup")),
        _ => {}
    }
    ops
}

pub fn services(ui: &mut Ui, p: &Palette, st: &mut State) {
    poll(st, 1, Job::Services);
    let Some(all) = ready(ui, p, st.engine.shared.services()) else { return };
    let list: Vec<&Service> = all
        .iter()
        .filter(|s| (!st.lists.running_only || s.running) && hit(&st.query, &[&s.id, &s.description, &s.state, &s.startup]))
        .collect();
    let mut run = None;
    ui.horizontal(|ui| {
        let running = all.iter().filter(|s| s.running).count();
        let choices = [(false, format!("All ({})", all.len())), (true, format!("Active ({running})"))];
        let choices: Vec<(bool, &str)> = choices.iter().map(|(v, l)| (*v, l.as_str())).collect();
        widgets::segmented(ui, p, &mut st.lists.running_only, &choices);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let sel = st.lists.selected.as_ref().and_then(|k| all.iter().find(|s| s.id == k.0 && s.user == k.1));
            match sel {
                None => _ = ui.label(RichText::new("Select a service to control it").color(p.muted)),
                Some(s) => {
                    for (op, label) in operations(s).into_iter().rev() {
                        if ui.button(label).clicked() {
                            run = Some((s.clone(), op));
                        }
                    }
                }
            }
        });
    });
    ui.add_space(6.0);
    if list.is_empty() {
        return widgets::empty(ui, p, "Nothing matches", "Press Esc to clear the search.");
    }
    widgets::card(p).inner_margin(8).show(ui, |ui| {
        let cols = vec![
            Column::initial(250.0).at_least(120.0),
            rest(),
            Column::initial(70.0),
            Column::initial(130.0),
            Column::initial(110.0),
            Column::initial(70.0),
        ];
        table(ui, "services", &["Name", "Description", "PID", "Status", "Startup", "Scope"], cols, p).body(|body| {
            body.rows(30.0, list.len(), |mut row| {
                let s = list[row.index()];
                let key = (s.id.clone(), s.user);
                row.set_selected(st.lists.selected.as_ref() == Some(&key));
                row.col(|ui| text(ui, s.id.trim_end_matches(".service"), p.text));
                row.col(|ui| text(ui, &s.description, p.muted));
                row.col(|ui| text(ui, &f::opt(s.pid, |p| p.to_string()), p.muted));
                row.col(|ui| {
                    let color = match s.state.as_str() {
                        "Failed" => p.bad,
                        _ if s.running => p.good,
                        _ => p.muted,
                    };
                    widgets::status(ui, p, color, &s.state);
                });
                row.col(|ui| text(ui, &s.startup, p.muted));
                row.col(|ui| text(ui, if s.user { "User" } else { "System" }, p.muted));
                let r = row.response();
                if r.clicked() || r.secondary_clicked() {
                    st.lists.selected = Some(key);
                }
                // Rows here keep a fixed order, so a menu bound to the row is safe.
                r.context_menu(|ui| {
                    ui.set_min_width(vec2(170.0, 0.0).x);
                    for (op, label) in operations(s) {
                        if ui.button(label).clicked() {
                            run = Some((s.clone(), op));
                        }
                    }
                    if ui.button("Copy name").clicked() {
                        ui.ctx().copy_text(s.id.clone());
                    }
                });
            });
        });
    });
    if let Some((s, op)) = run {
        let action = Action::Service { id: s.id.clone(), user: s.user, op };
        if matches!(op, ServiceOp::Stop | ServiceOp::Restart | ServiceOp::Disable) {
            let title = format!("{} {}?", capital(op.verb()), s.id);
            let body = if s.description.is_empty() { "Programs that rely on it may stop working." } else { &s.description };
            st.act_confirmed(vec![action], title, body, &capital(op.verb()), false);
        } else {
            st.act([action]);
        }
    }
}
