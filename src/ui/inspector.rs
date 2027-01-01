//! Properties drawer for one process.

use super::format as f;
use super::icons::{self, Icon};
use super::theme::{EDGE, INSET, PAD, Palette, strong};
use super::{State, scroll, widgets};
use crate::telemetry::engine::Job;
use crate::telemetry::model::*;
use eframe::egui::{self, Align, RichText, Ui};
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(2);

pub const WIDTH: f32 = 316.0;

#[derive(Default)]
pub struct Inspector {
    target: Option<ProcRef>,
    /// Not open but with a target: sliding out.
    open: bool,
    details: Option<Result<Details, ActionError>>,
    asked: Option<Instant>,
}

impl Inspector {
    pub fn open(&mut self, p: ProcRef) {
        if self.target.as_ref() != Some(&p) {
            *self = Self { target: Some(p), ..Self::default() };
        }
        self.open = true;
    }
    pub fn close(&mut self) {
        self.open = false;
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn receive(&mut self, p: &ProcRef, d: Result<Details, ActionError>) {
        if self.target.as_ref() == Some(p) {
            self.details = Some(d);
        }
    }
}

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State) {
    let Some(target) = st.inspector.target.clone() else { return };
    if st.inspector.open && !matches!(st.inspector.details, Some(Err(_))) && st.inspector.asked.is_none_or(|t| !st.paused && t.elapsed() > REFRESH) {
        st.inspector.asked = Some(Instant::now());
        st.engine.request(Job::Inspect(target.clone()));
    }
    let snap = st.snap.clone();
    let proc = snap.procs.iter().find(|q| q.pid == target.pid && q.start == target.start);
    let frame = egui::Frame::new().inner_margin(egui::Margin { left: EDGE as i8, right: 0, top: 12, bottom: 0 });
    let panel = egui::Panel::right("inspector").default_size(WIDTH).min_size(288.0).max_size(560.0).drag_to_open(false).frame(frame);
    let mut open = st.inspector.open;
    let shown = panel.show_collapsible(ui, &mut open, |ui| {
        widgets::beside_bar(ui, |ui| ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, p, Icon::Close, "Close (Esc)").clicked() {
                    st.inspector.close();
                }
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    if let Some(q) = proc {
                        let (at, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                        if !st.thumbs.paint(ui, at, &q.icon, 1.0) {
                            icons::paint(ui.painter(), at.shrink(2.0), Icon::Program, p.accent);
                        }
                    }
                    ui.add(egui::Label::new(RichText::new(&target.name).font(strong(15.0)).color(p.text)).truncate());
                });
            });
        }));
        let Some(q) = proc else {
            ui.label(RichText::new("This process has ended.").color(p.muted));
            return;
        };
        let area = egui::ScrollArea::vertical().auto_shrink(false);
        let out = area.show(ui, |ui| widgets::beside_bar(ui, |ui| {
            let mut items = vec![
                ("PID", q.pid.to_string()),
                ("Status", q.state.label().into()),
                ("CPU", f::pct(q.cpu)),
                ("Memory", f::bytes(q.mem)),
                ("Read", f::opt(q.disk_read, f::rate)),
                ("Written", f::opt(q.disk_write, f::rate)),
                ("Network (TCP)", f::opt(q.net, f::bits)),
                ("User", if q.user.is_empty() { f::NONE.into() } else { q.user.to_string() }),
                ("Started", f::stamp(q.started)),
                ("Running for", f::duration(snap.time - q.started)),
                ("Priority", q.priority.to_string()),
            ];
            let parent = snap.procs.iter().find(|x| x.pid == q.ppid && x.start <= q.start);
            items.push(("Parent", parent.map_or_else(|| q.ppid.to_string(), |x| format!("{} ({})", x.name, x.pid))));
            ui.add_space(INSET);
            widgets::facts(ui, p, &items);
            copyable(ui, p, "Executable", &q.exe);
            copyable(ui, p, "Command line", &q.cmd);

            let d = match &st.inspector.details {
                None => {
                    ui.spinner();
                    return;
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("No further details: {e}.")).color(p.muted));
                    return;
                }
                Some(Ok(d)) => d,
            };
            let mut more: Vec<(&str, String)> = d.facts.iter().map(|(k, v)| (&**k, v.to_string())).collect();
            if !d.affinity.is_empty() {
                let on = d.affinity.iter().filter(|c| **c).count();
                more.push(("CPU affinity", if on == d.affinity.len() { format!("All {on} logical processors") } else { format!("{} ({on} of {})", core_names(d.affinity.iter().copied()), d.affinity.len()) }));
            }
            ui.add_space(INSET);
            widgets::facts(ui, p, &more);
            ui.add_space(PAD);
            section(ui, p, "Memory", d.memory.len(), true, |ui| {
                let max = d.memory.iter().map(|m| m.1).max().unwrap_or(1).max(1);
                for (k, v) in &d.memory {
                    line(ui, p, k, &f::bytes(*v));
                    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, p.raised);
                    let w = r.width() * (*v as f64 / max as f64) as f32;
                    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w, 4.0)), 2.0, p.accent);
                }
            });
            section(ui, p, "Threads", d.threads.len(), false, |ui| list(ui, p, &d.threads, "None that you may see."));
            section(ui, p, d.files_label, d.files.len(), false, |ui| list(ui, p, &d.files, "None that you may see."));
            let note = d.env_note.as_deref().unwrap_or("Empty.");
            section(ui, p, "Environment", d.env.len(), false, |ui| list(ui, p, &d.env, note));
            ui.add_space(EDGE);
        }));
        scroll::hold(ui, &out);
    });
    // Dragging the edge far enough to the right also closes it.
    st.inspector.open &= open;
    if shown.is_none() && !st.inspector.open {
        st.inspector = Inspector::default();
    }
}

fn line(ui: &mut Ui, p: &Palette, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).color(p.muted));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(v).color(p.text)).truncate().selectable(true));
        });
    });
}

fn copyable(ui: &mut Ui, p: &Palette, k: &str, v: &str) {
    if v.is_empty() {
        return;
    }
    ui.add_space(INSET);
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).small().color(p.muted));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(v.into());
            }
        });
    });
    let short: String = v.chars().take(400).collect();
    ui.add(egui::Label::new(RichText::new(short).color(p.text)).wrap().selectable(true));
}

fn section(ui: &mut Ui, p: &Palette, title: &str, n: usize, open: bool, body: impl FnOnce(&mut Ui)) {
    let head = RichText::new(format!("{title} ({n})")).color(p.text);
    let color = p.muted;
    let icon = move |ui: &mut Ui, turn: f32, r: &egui::Response| {
        let at = egui::Rect::from_center_size(r.rect.center(), egui::vec2(14.0, 14.0));
        icons::paint(ui.painter(), at, Icon::Fold(turn), color);
    };
    egui::CollapsingHeader::new(head).id_salt(title).default_open(open).icon(icon).show(ui, body);
}

fn list(ui: &mut Ui, p: &Palette, items: &[String], empty: &str) {
    if items.is_empty() {
        ui.label(RichText::new(empty).color(p.muted));
        return;
    }
    let out = egui::ScrollArea::vertical().max_height(260.0).show_rows(ui, 16.0, items.len(), |ui, range| {
        for s in &items[range] {
            ui.add(egui::Label::new(RichText::new(s).small().color(p.muted)).truncate().selectable(true));
        }
    });
    scroll::hold(ui, &out);
}
