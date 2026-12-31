//! Startup apps and services.

use super::icons::{self, Icon};
use super::theme::{CELL, EDGE, INSET, Palette};
use super::{State, format as f, theme, widgets};
use crate::telemetry::engine::Job;
use crate::telemetry::model::*;
use eframe::egui::{self, Align, Align2, RichText, Sense, Stroke, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Lists {
    asked: [Option<Instant>; 2],
    running_only: bool,
    selected: Option<(String, bool)>,
    /// The row under the pointer in the last frame.
    hover: Option<usize>,
}

const REFRESH: Duration = Duration::from_secs(5);

/// Whether a list should be read again. The first time also while paused, or it would never appear.
fn due(asked: Option<Instant>, now: Instant, paused: bool) -> bool {
    asked.is_none_or(|t| !paused && now - t > REFRESH)
}

/// Refreshes a list while its page is visible.
fn poll(st: &mut State, i: usize, job: Job) {
    if due(st.lists.asked[i], Instant::now(), st.paused) {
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
    ui.visuals_mut().table.cell_margin = egui::Margin::ZERO;
    ui.spacing_mut().item_spacing.x = 0.0;
    let mut b = TableBuilder::new(ui)
        .id_salt(id)
        .sense(Sense::click())
        .resizable(true)
        .auto_shrink(false)
        .cell_layout(egui::Layout::left_to_right(Align::Center));
    for c in cols {
        b = b.column(c.clip(true));
    }
    b.header(34.0, |mut h| {
        for (i, t) in titles.iter().enumerate() {
            h.col(|ui| {
                let all = ui.max_rect();
                if i > 0 {
                    ui.painter().vline(all.left() + 0.5, all.y_range(), Stroke::new(1.0, p.border));
                }
                let line = all.with_min_x(all.left() + pad(i)).with_min_y(all.bottom() - 23.0).with_max_y(all.bottom() - 5.0);
                widgets::text_in(ui, line, Align2::LEFT_CENTER, t, CELL, p.muted);
            });
        }
    })
}

/// Space before the text of a column.
fn pad(column: usize) -> f32 {
    if column == 0 { EDGE } else { INSET }
}

/// A column that follows the width of the window. Several of them share it.
fn rest() -> Column {
    Column::remainder().at_least(150.0).resizable(false)
}

fn text(ui: &mut Ui, s: &str, color: egui::Color32) {
    ui.add_space(pad(1));
    let room = vec2((ui.available_width() - pad(1)).max(0.0), ui.available_height());
    ui.allocate_ui(room, |ui| ui.add(egui::Label::new(RichText::new(s).size(CELL).color(color)).truncate()));
}

pub fn startup(ui: &mut Ui, p: &Palette, st: &mut State) {
    poll(st, 0, Job::Startup);
    let Some(all) = ready(ui, p, st.engine.shared.startup()) else { return };
    let list: Vec<&StartupItem> = all.iter().filter(|i| hit(&st.query, &[&i.name, &i.command, i.source.label()])).collect();
    if list.is_empty() {
        return widgets::empty(ui, p, "No startup apps found", "Programs that start with your session appear here.");
    }
    let mut change = None;
    let page = ui.max_rect();
    let hover = st.lists.hover.take();
    ui.scope(|ui| {
        let cols = vec![
            rest(),
            rest(),
            Column::initial(124.0),
            Column::initial(76.0),
            Column::initial(136.0),
        ];
        table(ui, "startup", &["Name", "Command", "Type", "Scope", "Status"], cols, p).body(|body| {
            body.rows(36.0, list.len(), |mut row| {
                let at = row.index();
                let i = list[at];
                row.col(|ui| {
                    widgets::row_back(ui, page, widgets::row_veil(p, false, hover == Some(at)));
                    ui.add_space(pad(0));
                    let (at, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    if !st.thumbs.paint(ui, at, &i.icon.as_str().into(), 1.0) {
                        // The same signs as in the list of processes.
                        let service = i.source == StartupSource::UserUnit;
                        let (icon, color) = if service { (Icon::Settings, p.muted) } else { (Icon::Program, p.accent) };
                        icons::paint(ui.painter(), at, icon, color);
                    }
                    text(ui, &i.name, p.text);
                });
                row.col(|ui| text(ui, &i.command, p.muted));
                row.col(|ui| text(ui, i.source.label(), p.muted));
                row.col(|ui| text(ui, i.source.scope(), p.muted));
                row.col(|ui| {
                    ui.add_space(pad(1));
                    if widgets::toggle(ui, p, i.enabled, &i.name).clicked() {
                        change = Some(Action::Startup(i.clone(), !i.enabled));
                    }
                    text(ui, if i.enabled { "Enabled" } else { "Disabled" }, if i.enabled { p.text } else { p.muted });
                });
                if row.response().hovered() {
                    st.lists.hover = Some(at);
                }
            });
        });
    });
    if st.lists.hover != hover {
        ui.ctx().request_repaint();
    }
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
    let page = ui.max_rect();
    let hover = st.lists.hover.take();
    if list.is_empty() {
        let at = page.with_min_y(page.top() + 34.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| widgets::empty(ui, p, "Nothing matches", "Press Esc to clear the search."));
    }
    ui.scope(|ui| {
        let cols = vec![
            rest(),
            rest(),
            Column::initial(80.0),
            Column::initial(108.0),
            Column::initial(112.0),
            Column::initial(88.0),
        ];
        table(ui, "services", &["Name", "Description", "PID", "Status", "Startup", "Scope"], cols, p).body(|body| {
            body.rows(28.0, list.len(), |mut row| {
                let at = row.index();
                let s = list[at];
                let key = (s.id.clone(), s.user);
                let selected = st.lists.selected.as_ref() == Some(&key);
                row.set_selected(selected);
                row.col(|ui| {
                    widgets::row_back(ui, page, widgets::row_veil(p, selected, hover == Some(at)));
                    ui.add_space(pad(0) - pad(1));
                    text(ui, s.id.trim_end_matches(".service"), p.text);
                });
                row.col(|ui| text(ui, &s.description, p.muted));
                row.col(|ui| text(ui, &f::opt(s.pid, |p| p.to_string()), p.muted));
                row.col(|ui| {
                    let color = match s.state.as_str() {
                        "Failed" => p.bad,
                        _ if s.running => p.text,
                        _ => p.muted,
                    };
                    text(ui, &s.state, color);
                });
                row.col(|ui| text(ui, &s.startup, p.muted));
                row.col(|ui| text(ui, if s.user { "User" } else { "System" }, p.muted));
                let r = row.response();
                if r.hovered() {
                    st.lists.hover = Some(at);
                }
                if r.clicked() || r.secondary_clicked() {
                    st.lists.selected = Some(key);
                }
                // Rows here keep a fixed order, so a menu bound to the row is safe.
                egui::Popup::context_menu(&r).style(theme::menu).show(|ui| {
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
    if st.lists.hover != hover {
        ui.ctx().request_repaint();
    }
    if let Some((s, op)) = run {
        operate(st, &s, op);
    }
}

/// Whether other programs may miss something afterwards.
fn asks(op: ServiceOp) -> bool {
    matches!(op, ServiceOp::Stop | ServiceOp::Restart | ServiceOp::Disable)
}

fn operate(st: &mut State, s: &Service, op: ServiceOp) {
    let action = Action::Service { id: s.id.clone(), user: s.user, op };
    if asks(op) {
        let title = format!("{} {}?", capital(op.verb()), s.id);
        let body = if s.description.is_empty() { "Programs that rely on it may stop working." } else { &s.description };
        st.act_confirmed(vec![action], title, body, &capital(op.verb()), false);
    } else {
        st.act([action]);
    }
}

/// Which services are listed.
pub fn service_filter(ui: &mut Ui, p: &Palette, st: &mut State) {
    let Some(Ok(all)) = st.engine.shared.services() else { return };
    let words = [format!("All {}", all.len()), format!("Running {}", all.iter().filter(|s| s.running).count())];
    widgets::choice(ui, p, &mut st.lists.running_only, &[(false, &words[0]), (true, &words[1])]);
}

/// What can be done with the selected service, from right to left.
pub fn service_actions(ui: &mut Ui, p: &Palette, st: &mut State) {
    let Some(Ok(all)) = st.engine.shared.services() else { return };
    let selected = st.lists.selected.as_ref().and_then(|k| all.iter().find(|s| s.id == k.0 && s.user == k.1));
    let Some(s) = selected else {
        ui.label(RichText::new("Select a service to control it").size(CELL).color(p.muted));
        return;
    };
    let named = ui.available_width() > 360.0;
    for (op, label) in operations(s).into_iter().rev() {
        let icon = match op {
            ServiceOp::Start | ServiceOp::Enable => Icon::Play,
            ServiceOp::Restart => Icon::Restart,
            ServiceOp::Stop | ServiceOp::Disable => Icon::End,
        };
        let r = if named { widgets::action(ui, p, icon, label) } else { widgets::icon_button(ui, p, icon, label) };
        if r.clicked() {
            operate(st, s, op);
        }
    }
}

/// How many of the programs start by themselves.
pub fn startup_count(st: &State) -> Option<String> {
    let all = st.engine.shared.startup()?.ok()?;
    Some(format!("{} of {} on", all.iter().filter(|i| i.enabled).count(), all.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_loads_once_while_paused_and_refreshes_only_when_running() {
        let start = Instant::now();
        let later = start + REFRESH * 2;
        assert!(due(None, start, true) && due(None, start, false));
        assert!(!due(Some(start), later, true) && due(Some(start), later, false));
        assert!(!due(Some(start), start, false));
    }

    #[test]
    fn a_service_offers_what_fits_it_and_asks_before_it_goes_away() {
        let offers = |running, startup: &str| {
            let (id, description, state) = ("a".into(), String::new(), String::new());
            let s = Service { id, description, running, state, startup: startup.into(), pid: None, user: false };
            operations(&s).into_iter().map(|(op, label)| (label, asks(op))).collect::<Vec<_>>()
        };
        for on in ["Automatic", "Enabled"] {
            assert_eq!(offers(true, on), [("Stop", true), ("Restart", true), ("Disable at startup", true)]);
        }
        for off in ["Manual", "Disabled"] {
            assert_eq!(offers(false, off), [("Start", false), ("Enable at startup", false)]);
        }
        assert_eq!(offers(false, "Static"), [("Start", false)]);
    }
}
