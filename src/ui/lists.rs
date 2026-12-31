//! Startup apps and services.

use super::theme::{BODY, EDGE, PAD, Palette, strong};
use super::{State, format as f, icons, widgets};
use crate::platform;
use crate::telemetry::engine::Job;
use crate::telemetry::model::*;
use eframe::egui::{self, Align, Align2, RichText, Sense, Ui, vec2};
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

/// `above` is drawn over the first title, as in the process tables.
fn table<'a>(ui: &'a mut Ui, id: &str, titles: &[&str], cols: Vec<Column>, p: &Palette, above: Option<&mut dyn FnMut(&mut Ui)>) -> egui_extras::Table<'a> {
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
    let mut above = above;
    let above_first = above.is_some();
    b.header(if above.is_some() { 72.0 } else { 36.0 }, |mut h| {
        for (i, t) in titles.iter().enumerate() {
            h.col(|ui| {
                let all = ui.max_rect();
                let line = all.with_min_y(all.bottom() - if above_first { 32.0 } else { 36.0 }).with_min_x(all.left() + pad(i));
                widgets::text_in(ui, line, Align2::LEFT_CENTER, t, 12.5, p.muted);
                if i == 0 && let Some(draw) = above.take() {
                    let at = egui::Rect::from_min_size(all.min + vec2(pad(0), 10.0), vec2(all.width(), 26.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::left_to_right(Align::Center)), |ui| draw(ui));
                }
            });
        }
    })
}

/// Space before the text of a column.
fn pad(column: usize) -> f32 {
    if column == 0 { EDGE } else { PAD }
}

/// A column that follows the width of the window.
fn rest() -> Column {
    Column::remainder().at_least(120.0).resizable(false)
}

fn text(ui: &mut Ui, s: &str, color: egui::Color32) {
    ui.add_space(pad(1));
    let r = ui.add(egui::Label::new(RichText::new(s).color(color)).truncate());
    if s.len() > 24 {
        r.on_hover_text(s);
    }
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
            Column::initial(250.0).at_least(120.0),
            rest(),
            Column::initial(136.0),
            Column::initial(84.0),
            Column::initial(148.0),
        ];
        table(ui, "startup", &["Name", "Command", "Type", "Scope", "Status"], cols, p, None).body(|body| {
            body.rows(40.0, list.len(), |mut row| {
                let at = row.index();
                let i = list[at];
                row.col(|ui| {
                    widgets::row_back(ui, p, page, false, hover == Some(at));
                    ui.add_space(pad(0));
                    let (at, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    if !st.thumbs.paint(ui, at, &platform::icon_key(&i.command).into(), 1.0) {
                        icons::paint(ui.painter(), at.shrink(1.5), icons::Icon::Program, p.muted.gamma_multiply(0.7));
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
    let running = all.iter().filter(|s| s.running).count();
    let words = [format!("All {}", all.len()), format!("Running {running}")];
    let only = &mut st.lists.running_only;
    let mut above = |ui: &mut Ui| _ = widgets::choice(ui, p, only, &[(false, &words[0]), (true, &words[1])]);
    let page = ui.max_rect();
    let hover = st.lists.hover.take();
    if list.is_empty() {
        let at = page.with_min_y(page.top() + 72.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| widgets::empty(ui, p, "Nothing matches", "Press Esc to clear the search."));
    }
    ui.scope(|ui| {
        let cols = vec![
            Column::initial(260.0).at_least(150.0),
            rest(),
            Column::initial(80.0),
            Column::initial(108.0),
            Column::initial(112.0),
            Column::initial(88.0),
        ];
        table(ui, "services", &["Name", "Description", "PID", "Status", "Startup", "Scope"], cols, p, Some(&mut above)).body(|body| {
            body.rows(28.0, list.len(), |mut row| {
                let at = row.index();
                let s = list[at];
                let key = (s.id.clone(), s.user);
                let selected = st.lists.selected.as_ref() == Some(&key);
                row.set_selected(selected);
                row.col(|ui| {
                    widgets::row_back(ui, p, page, selected, hover == Some(at));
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

/// What can be done with the selected service, for the status bar.
pub fn service_actions(ui: &mut Ui, p: &Palette, st: &mut State) {
    let Some(Ok(all)) = st.engine.shared.services() else { return };
    let selected = st.lists.selected.as_ref().and_then(|k| all.iter().find(|s| s.id == k.0 && s.user == k.1));
    let Some(s) = selected else {
        ui.add_space(PAD);
        ui.label(RichText::new("Select a service to control it").color(p.muted));
        return;
    };
    for (op, label) in operations(s).into_iter().rev() {
        if widgets::button(ui, p, label).clicked() {
            operate(st, s, op);
        }
    }
    ui.add(egui::Label::new(RichText::new(&s.id).font(strong(BODY)).color(p.text)).truncate());
}

pub fn startup_count(ui: &mut Ui, p: &Palette, st: &State) {
    let Some(Ok(all)) = st.engine.shared.startup() else { return };
    let on = all.iter().filter(|i| i.enabled).count();
    ui.add_space(PAD);
    ui.label(RichText::new(format!("{on} of {} start when you sign in", all.len())).color(p.muted));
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
