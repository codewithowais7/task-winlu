//! The process tables: Processes, Users and Details share this one widget.

use super::format as f;
use super::icons::{self, Icon};
use super::rows::{self, Col, Key, Layout, Request, Row};
use super::theme::{Palette, strong};
use super::thumbs::Thumbs;
use super::totals::Total;
use super::{Dialog, Page, State, export, widgets};
use crate::config::View;
use crate::platform::PRIORITIES;
use crate::telemetry::model::*;
use eframe::egui::{self, Align, Align2, Popup, RichText, Sense, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use std::collections::HashSet;
use std::sync::Arc;

type Stamp = (u64, String, (Col, bool), Layout, u64);

pub struct Table {
    cols: &'static [Col],
    sort: (Col, bool),
    flipped: HashSet<Key>,
    /// Counts changes of `flipped`, to notice when `rows` is stale.
    flips: u64,
    rows: Arc<Vec<Row>>,
    stamp: Option<Stamp>,
    selected: Option<Key>,
    scroll_to: Option<usize>,
}

const PROCESSES: &[Col] =
    &[Col::Name, Col::Cpu, Col::Mem, Col::Disk, Col::Net, Col::Gpu, Col::Pid, Col::Threads, Col::User];
const USERS: &[Col] = &[Col::Name, Col::Cpu, Col::Mem, Col::Disk, Col::Net, Col::Gpu, Col::Pid, Col::Status, Col::Threads];
const DETAILS: &[Col] = &[
    Col::Name,
    Col::Pid,
    Col::Ppid,
    Col::User,
    Col::Status,
    Col::Cpu,
    Col::Rss,
    Col::Virt,
    Col::Priority,
    #[cfg(target_os = "linux")]
    Col::Nice,
    Col::Threads,
    Col::Started,
    Col::Path,
    Col::Cmd,
];

pub fn tables() -> [Table; 3] {
    [PROCESSES, USERS, DETAILS].map(|cols| Table {
        cols,
        sort: (Col::Cpu, true),
        flipped: HashSet::new(),
        flips: 0,
        rows: Arc::default(),
        stamp: None,
        selected: None,
        scroll_to: None,
    })
}

pub fn table_index(page: Page) -> Option<usize> {
    match page {
        Page::Processes => Some(0),
        Page::Users => Some(1),
        Page::Details => Some(2),
        _ => None,
    }
}

impl Table {
    fn row(&self) -> Option<&Row> {
        self.rows.iter().find(|r| Some(&r.key) == self.selected.as_ref())
    }

    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| Some(&r.key) == self.selected.as_ref());
        let to = at.map_or(0, |i| i.saturating_add_signed(by)).min(self.rows.len().saturating_sub(1));
        if let Some(r) = self.rows.get(to) {
            self.selected = Some(r.key.clone());
            self.scroll_to = Some(to);
        }
    }

    fn flip(&mut self, key: &Key) {
        if !self.flipped.remove(key) {
            self.flipped.insert(key.clone());
        }
        self.flips += 1;
    }

    pub fn set_open(&mut self, open: bool) {
        if let Some(r) = self.row()
            && r.open == Some(!open)
        {
            let key = r.key.clone();
            self.flip(&key);
        }
    }

    fn refresh(&mut self, snap: &Snapshot, query: &str, layout: Layout) {
        let stamp = (snap.seq, query.to_owned(), self.sort, layout, self.flips);
        if self.stamp.as_ref() != Some(&stamp) {
            let r = Request { layout, query, sort: self.sort, flipped: &self.flipped };
            self.rows = Arc::new(rows::build(&snap.procs, &r));
            self.stamp = Some(stamp);
        }
    }
}

fn title(c: Col) -> &'static str {
    match c {
        Col::Name => "Name",
        Col::Pid => "PID",
        Col::Ppid => "Parent",
        Col::User => "User",
        Col::Status => "Status",
        Col::Cpu => "CPU",
        Col::Mem => "Memory",
        Col::Disk => "Disk",
        Col::Net => "Network",
        Col::Gpu => "GPU",
        Col::Threads => "Threads",
        Col::Priority => "Priority",
        #[cfg(target_os = "linux")]
        Col::Nice => "Nice",
        Col::Virt => "Virtual",
        Col::Rss => "Resident",
        Col::Started => "Started",
        Col::Path => "Path",
        Col::Cmd => "Command line",
    }
}

fn hint(c: Col) -> &'static str {
    match c {
        Col::Cpu => "Share of the whole processor",
        Col::Mem => "Memory that only this process uses",
        Col::Disk if cfg!(target_os = "windows") => "All reads and writes per second, including devices and pipes",
        Col::Disk => "Bytes read from and written to storage per second",
        Col::Net if cfg!(target_os = "windows") => "TCP traffic. Windows shows it to administrators only",
        Col::Net => "TCP traffic. Without root, only your own processes can be measured",
        Col::Gpu => "Busiest GPU engine",
        Col::Rss => "Physical memory in use, including shared pages",
        Col::Virt => "Reserved address space",
        _ => "",
    }
}

fn numeric(c: Col) -> bool {
    !matches!(c, Col::Name | Col::User | Col::Status | Col::Path | Col::Cmd | Col::Started)
}

fn column(c: Col, live: bool) -> Column {
    let w = match c {
        // Takes what the others leave, so the numbers stay in view when the window changes.
        // A resizable column would keep its first width instead.
        Col::Name if live => return Column::remainder().at_least(170.0).at_most(620.0).clip(true).resizable(false),
        Col::Name => return Column::initial(240.0).at_least(160.0).clip(true),
        Col::Cmd => return Column::initial(520.0).at_least(120.0).clip(true),
        Col::Path => 260.0,
        Col::User => 96.0,
        Col::Status => 96.0,
        Col::Started => 140.0,
        // Room for a trend beside the total.
        Col::Cpu | Col::Mem | Col::Disk | Col::Net | Col::Gpu if live => 94.0,
        Col::Mem | Col::Disk | Col::Net | Col::Rss | Col::Virt => 84.0,
        _ => 64.0,
    };
    Column::initial(w).at_least(44.0).clip(true)
}

fn value(c: Col, r: &Row, p: Option<&Proc>) -> String {
    let field = |g: &dyn Fn(&Proc) -> String| p.map(g).unwrap_or_default();
    let s = &r.sums;
    match c {
        Col::Name => r.label.to_string(),
        Col::Cpu => f::pct(s.cpu),
        Col::Mem => f::bytes(s.mem),
        Col::Disk => f::opt(s.disk, f::rate),
        Col::Net => f::opt(s.net, f::bits),
        Col::Gpu => f::opt(s.gpu, f::pct),
        Col::Threads => s.threads.to_string(),
        Col::Pid => field(&|p| p.pid.to_string()),
        Col::Ppid => field(&|p| p.ppid.to_string()),
        Col::User => field(&|p| if p.user.is_empty() { f::NONE.into() } else { p.user.to_string() }),
        Col::Status => field(&|p| p.state.label().into()),
        Col::Priority => field(&|p| p.priority.to_string()),
        #[cfg(target_os = "linux")]
        Col::Nice => field(&|p| f::opt(p.nice, |n| n.to_string())),
        Col::Virt => field(&|p| f::bytes(p.virt)),
        Col::Rss => field(&|p| f::bytes(p.rss)),
        Col::Started => field(&|p| f::stamp(p.started)),
        Col::Path => field(&|p| p.exe.to_string()),
        Col::Cmd => field(&|p| p.cmd.to_string()),
    }
}

/// How strongly to tint a cell, 0 to 1.
fn heat(c: Col, s: &rows::Sums, snap: &Snapshot) -> f32 {
    let v = match c {
        Col::Cpu => s.cpu / 40.0,
        Col::Mem => percent(s.mem, snap.mem.total) / 30.0,
        Col::Disk => s.disk.unwrap_or(0.0) / 100e6,
        Col::Net => s.net.unwrap_or(0.0) / 12e6,
        Col::Gpu => s.gpu.unwrap_or(0.0) / 60.0,
        _ => 0.0,
    };
    if v < 0.004 { 0.0 } else { v.clamp(0.0, 1.0).sqrt() }
}

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State, t: usize) {
    let snap = st.snap.clone();
    toolbar(ui, p, st, t);
    let layout = match t {
        0 => Layout::Processes(st.cfg.view.into()),
        1 => Layout::ByUser,
        _ => Layout::Processes(rows::ViewKey::Flat),
    };
    let query = std::mem::take(&mut st.query);
    st.tables[t].refresh(&snap, &query, layout);
    st.query = query;
    let table = &mut st.tables[t];
    let list = table.rows.clone();
    if list.is_empty() {
        return widgets::empty(ui, p, "Nothing matches", "Press Esc to clear the search.");
    }

    let live = t != 2;
    if live {
        st.live.refresh(&snap, st.engine.shared.history.read().ok().as_deref());
    }
    let (totals, thumbs) = (&st.live.items, &mut st.thumbs);
    let row_height = if live { 32.0 } else { 26.0 };
    let mut clicked: Option<usize> = None;
    let mut flip: Option<Key> = None;
    let mut menu = false;
    let mut inspect = false;
    // Without groups or branches there is nothing to unfold, so no room is kept for it.
    let folds = list.iter().any(|r| r.open.is_some());

    widgets::card(p).inner_margin(egui::Margin { left: 6, right: 4, top: 4, bottom: 6 }).show(ui, |ui| {
        egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.visuals_mut().table.cell_margin = egui::Margin::ZERO;
            let mut b = TableBuilder::new(ui)
                .id_salt(("processes", t))
                .sense(Sense::click())
                .resizable(true)
                .auto_shrink(false)
                .cell_layout(egui::Layout::left_to_right(Align::Center));
            for c in table.cols {
                b = b.column(column(*c, live));
            }
            if let Some(i) = table.scroll_to.take() {
                b = b.scroll_to_row(i, None);
            }
            b.header(if live { 58.0 } else { 32.0 }, |mut h| {
                for &c in table.cols {
                    let total = totals.iter().find(|x| live && x.col == c);
                    h.col(|ui| {
                        if live && c == Col::Name {
                            let at = ui.max_rect().shrink2(vec2(8.0, 9.0));
                            let n = format!("{} processes", f::count(snap.procs.len() as u64));
                            widgets::text_in(ui, at, Align2::LEFT_TOP, &n, 12.5, p.muted);
                        }
                        header(ui, p, c, total, live, &mut table.sort);
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, list.len(), |mut line| {
                    let i = line.index();
                    let r = &list[i];
                    line.set_selected(table.selected.as_ref() == Some(&r.key));
                    let proc = r.index.map(|i| &snap.procs[i]);
                    for &c in table.cols {
                        line.col(|ui| {
                            if c == Col::Name {
                                name_cell(ui, p, r, &snap, folds, thumbs, &mut flip);
                            } else {
                                cell(ui, p, c, r, proc, &snap);
                            }
                        });
                    }
                    let resp = line.response();
                    if resp.clicked() || resp.secondary_clicked() {
                        clicked = Some(i);
                        menu |= resp.secondary_clicked();
                    }
                    if resp.double_clicked() {
                        match r.open {
                            Some(_) => flip = Some(r.key.clone()),
                            None => inspect = true,
                        }
                    }
                });
            });
        });
    });

    if let Some(i) = clicked {
        table.selected = Some(list[i].key.clone());
        if !menu && st.inspector.is_open() {
            inspect = true;
        }
    }
    if let Some(k) = flip {
        table.flip(&k);
    }
    // The menu acts on the selected process, never on "whatever row is now under the mouse":
    // rows move while the menu is open.
    let id = ui.scope_id().with("process menu");
    if menu {
        Popup::open_id(ui.ctx(), id);
    }
    Popup::new(id, ui.ctx().clone(), egui::PopupAnchor::PointerFixed, ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(Align::Min))
        .style(egui::containers::menu::menu_style)
        .open_memory(menu.then_some(egui::SetOpenCommand::Bool(true)))
        .show(|ui| {
            ui.set_min_width(210.0);
            context_menu(ui, st, t);
        });
    if inspect {
        inspect_selected(st, t);
    }
}

/// A column title that sorts. Columns with a `total` also show it for the whole machine,
/// with the last minute beside it.
fn header(ui: &mut Ui, p: &Palette, c: Col, total: Option<&Total>, live: bool, sort: &mut (Col, bool)) {
    let on = sort.0 == c;
    let r = ui.interact(ui.max_rect(), ui.scope_id().with(title(c)), Sense::click());
    let color = if on || r.hovered() { p.text } else { p.muted };
    let rect = ui.max_rect().shrink2(vec2(8.0, 0.0));
    // With totals above, every title sits on the same lower line.
    let line = if live { egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 25.0), rect.max - vec2(0.0, 7.0)) } else { rect };
    let align = if numeric(c) { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let font = if on { strong(12.5) } else { egui::FontId::proportional(12.5) };
    let text = widgets::font_in(ui, line, align, title(c), font, color);
    if on {
        let x = if numeric(c) { text.left() - 9.0 } else { text.right() + 9.0 };
        let at = egui::pos2(x, line.center().y + 0.5);
        let tip = if sort.1 { 1.0 } else { -1.0 };
        let shape = [vec2(-3.5, -2.0 * tip), vec2(3.5, -2.0 * tip), vec2(0.0, 2.5 * tip)].map(|v| at + v).to_vec();
        ui.painter().with_clip_rect(ui.max_rect()).add(egui::Shape::convex_polygon(shape, p.accent, egui::Stroke::NONE));
    }
    let mut label = title(c).to_owned();
    if let Some(t) = total {
        let hue = hue(p, c);
        let value = f::opt(t.percent, |v| format!("{v:.0}%"));
        let above = egui::Rect::from_min_max(rect.min + vec2(0.0, 8.0), egui::pos2(rect.right(), line.top() + 1.0));
        let busy = t.percent.is_some_and(|v| v >= 90.0);
        let color = if t.percent.is_none() { p.muted } else if busy { p.bad } else { p.text };
        let number = widgets::font_in(ui, above, Align2::RIGHT_CENTER, &value, strong(18.0), color);
        let trend = egui::Rect::from_min_max(above.min + vec2(0.0, 3.0), egui::pos2(number.left() - 8.0, above.bottom() - 3.0));
        if trend.width() > 14.0 {
            widgets::sparkline(ui, trend, &t.trend, t.top, hue);
        }
        label = format!("{label} {value}");
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    if r.clicked() {
        *sort = if on { (c, !sort.1) } else { (c, numeric(c)) };
    }
    if total.is_some() || !hint(c).is_empty() {
        r.on_hover_ui(|ui| {
            if let Some(t) = total {
                ui.label(RichText::new(&t.detail).color(p.text));
            }
            ui.label(RichText::new(hint(c)).small().color(p.muted));
        });
    }
}

fn hue(p: &Palette, c: Col) -> egui::Color32 {
    match c {
        Col::Mem => p.mem,
        Col::Disk => p.disk,
        Col::Net => p.net,
        Col::Gpu => p.gpu,
        _ => p.cpu,
    }
}

fn name_cell(ui: &mut Ui, p: &Palette, r: &Row, snap: &Snapshot, folds: bool, thumbs: &mut Thumbs, flip: &mut Option<Key>) {
    let section = matches!(r.key, Key::Section(_));
    ui.add_space(4.0 + f32::from(r.depth) * 18.0);
    if folds {
        let (at, _) = ui.allocate_exact_size(vec2(18.0, ui.available_height()), Sense::hover());
        if let Some(open) = r.open {
            let hit = ui.interact(at, ui.scope_id().with(("open", &r.key)), Sense::click());
            let icon = if open { Icon::Down } else { Icon::Right };
            let square = egui::Rect::from_center_size(at.center(), vec2(14.0, 14.0));
            icons::paint(ui.painter(), square, icon, if hit.hovered() { p.text } else { p.muted });
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, &*r.label));
            if hit.clicked() {
                *flip = Some(r.key.clone());
            }
        }
        ui.add_space(3.0);
    }
    if section {
        ui.add(egui::Label::new(RichText::new(&*r.label).font(strong(13.5)).color(p.text)).truncate());
        return;
    }
    let state = r.index.map(|i| snap.procs[i].state);
    let suspended = state == Some(ProcState::Suspended);
    if let Some(q) = r.index.or(r.members.first().copied()).map(|i| &snap.procs[i]) {
        let (at, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        let opacity = if suspended { 0.45 } else { 1.0 };
        // A row for a whole user stands for a person, not for a program.
        let person = r.index.is_none() && r.depth == 0;
        if person || !thumbs.paint(ui, at, &q.icon, opacity) {
            let icon = match q.kind {
                _ if person => Icon::Users,
                ProcKind::System => Icon::Settings,
                _ => Icon::Program,
            };
            icons::paint(ui.painter(), at.shrink(1.5), icon, p.muted.gamma_multiply(0.7));
        }
        ui.add_space(9.0);
    }
    ui.add(egui::Label::new(RichText::new(&*r.label).color(p.text)).truncate());
    let mut note = |text: &str, color| {
        ui.add_space(7.0);
        ui.label(RichText::new(text).small().color(color));
    };
    if r.index.is_none() {
        note(&r.members.len().to_string(), p.muted);
    }
    // Only the states that explain why a program does not react.
    match state {
        Some(ProcState::Suspended) => note("Suspended", p.warn),
        #[cfg(target_os = "linux")]
        Some(ProcState::Zombie) => note("Zombie", p.bad),
        _ => {}
    }
}

fn cell(ui: &mut Ui, p: &Palette, c: Col, r: &Row, proc: Option<&Proc>, snap: &Snapshot) {
    let rect = ui.max_rect();
    let section = matches!(r.key, Key::Section(_));
    let h = if section { 0.0 } else { heat(c, &r.sums, snap) };
    if h > 0.0 {
        ui.painter().rect_filled(rect.shrink2(vec2(2.0, 2.0)), 5.0, hue(p, c).gamma_multiply(0.06 + 0.4 * h));
    }
    let text = value(c, r, proc);
    // Zeros step back, so the programs that do something stand out.
    let idle = match c {
        Col::Cpu => r.sums.cpu < 0.05,
        Col::Disk => r.sums.disk.is_some_and(|v| v < 1.0),
        Col::Net => r.sums.net.is_some_and(|v| v < 1.0),
        Col::Gpu => r.sums.gpu.is_some_and(|v| v < 0.05),
        _ => false,
    };
    let quiet = section || idle || matches!(c, Col::Pid | Col::Ppid | Col::User | Col::Status | Col::Path | Col::Cmd | Col::Started | Col::Threads) || text == f::NONE;
    let color = match proc.map(|q| q.state) {
        Some(ProcState::Suspended) if c == Col::Status => p.warn,
        #[cfg(target_os = "linux")]
        Some(ProcState::Zombie) if c == Col::Status => p.bad,
        _ if quiet => p.muted,
        _ => p.text,
    };
    let align = if numeric(c) { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    widgets::text_in(ui, rect.shrink2(vec2(8.0, 0.0)), align, &text, 13.0, color);
    if matches!(c, Col::Cmd | Col::Path) && text.len() > 30 {
        ui.interact(rect, ui.scope_id().with("full"), Sense::hover()).on_hover_text(text);
    }
}

fn toolbar(ui: &mut Ui, p: &Palette, st: &mut State, t: usize) {
    ui.horizontal(|ui| {
        match t {
            0 => {
                let views = [(View::Grouped, "Apps"), (View::Tree, "Tree"), (View::Flat, "List")];
                widgets::segmented(ui, p, &mut st.cfg.view, &views);
            }
            1 => {
                for s in &st.snap.sessions {
                    let color = if s.state == "Active" { p.good } else { p.muted };
                    ui.scope(|ui| widgets::status(ui, p, color, &format!("{}: {}, {}", s.user, s.state, s.kind)));
                    ui.add_space(8.0);
                }
            }
            _ => {
                ui.label(RichText::new(format!("{} processes", st.snap.procs.len())).color(p.muted));
                ui.menu_button("Export", |ui| {
                    for (label, csv) in [("Snapshot as CSV", true), ("Snapshot as JSON", false)] {
                        if ui.button(label).clicked() {
                            let saved = export::processes(&st.snap, csv);
                            export::report(st, saved);
                        }
                    }
                });
            }
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let targets = targets(st, t);
            ui.add_enabled_ui(!targets.is_empty(), |ui| {
                let end = egui::Button::new(RichText::new("End task").color(p.bad));
                if ui.add(end).on_hover_text("Ask the program to close (Del)").clicked() {
                    end_selected(st, t);
                }
                if ui.button("Properties").on_hover_text("Enter").clicked() {
                    inspect_selected(st, t);
                }
                let stopped = targets.iter().any(|q| q.state == ProcState::Suspended);
                let (label, make): (_, fn(ProcRef) -> Action) =
                    if stopped { ("Resume", Action::Resume) } else { ("Suspend", Action::Suspend) };
                if ui.button(label).clicked() {
                    suspend(st, &targets, make, label);
                }
            });
        });
    });
    ui.add_space(6.0);
}

/// Processes behind the selected row. Headings and whole users are never a target.
fn targets(st: &State, t: usize) -> Vec<Proc> {
    let Some(sel) = &st.tables[t].selected else { return Vec::new() };
    let procs = &st.snap.procs;
    match sel {
        Key::Section(_) => Vec::new(),
        Key::Group(_) if t == 1 => Vec::new(),
        // Resolved from the newest snapshot, so filtering does not shrink the group.
        Key::Group(name) => {
            let section = st.tables[t].row().and_then(|r| r.members.first()).and_then(|i| procs.get(*i)).map(|p| p.kind);
            let same = |p: &&Proc| p.app.as_ref().unwrap_or(&p.name) == name && Some(p.kind) == section;
            procs.iter().filter(same).cloned().collect()
        }
        Key::Proc(pid, start) => procs.iter().filter(|p| p.pid == *pid && p.start == *start).cloned().collect(),
    }
}

fn what(targets: &[Proc]) -> String {
    let first = targets.first().map(|p| p.app.as_ref().unwrap_or(&p.name).to_string()).unwrap_or_default();
    match targets {
        [p] => format!("{} ({})", p.name, p.pid),
        _ => format!("{first} ({} processes)", targets.len()),
    }
}

fn risky(targets: &[Proc]) -> bool {
    targets.iter().any(|p| p.kind == ProcKind::System || p.pid == 1)
}

const SYSTEM_WARNING: &str = "This is a system process. Without it, the computer may become unstable or log you out.";

pub fn end_selected(st: &mut State, t: usize) {
    let all = targets(st, t);
    let roots = rows::roots(&all, &(0..all.len()).collect::<Vec<_>>());
    let actions: Vec<Action> = roots.iter().map(|i| Action::EndTask(all[*i].to_ref())).collect();
    if risky(&all) {
        st.act_confirmed(actions, format!("End {}?", what(&all)), SYSTEM_WARNING, "End task", true);
    } else {
        st.act(actions);
    }
}

fn suspend(st: &mut State, targets: &[Proc], make: fn(ProcRef) -> Action, label: &str) {
    let actions: Vec<Action> = targets.iter().map(|p| make(p.to_ref())).collect();
    if label == "Suspend" && risky(targets) {
        st.act_confirmed(actions, format!("Suspend {}?", what(targets)), SYSTEM_WARNING, label, true);
    } else {
        st.act(actions);
    }
}

pub fn inspect_selected(st: &mut State, t: usize) {
    if let Some(p) = targets(st, t).into_iter().min_by_key(|p| p.start) {
        st.inspector.open(p.to_ref());
    }
}

fn context_menu(ui: &mut Ui, st: &mut State, t: usize) {
    let all = targets(st, t);
    let Some(first) = all.iter().min_by_key(|p| p.start).cloned() else {
        ui.label("This process has ended.");
        return;
    };
    let refs = || all.iter().map(Proc::to_ref);
    if ui.button("End task").clicked() {
        end_selected(st, t);
    }
    if ui.button("Force kill").clicked() {
        let body = if risky(&all) { SYSTEM_WARNING } else { "Unsaved work in this program is lost." };
        st.act_confirmed(refs().map(Action::ForceKill).collect(), format!("Force kill {}?", what(&all)), body, "Force kill", risky(&all));
    }
    if all.len() == 1 && ui.button("End process tree").clicked() {
        let body = if risky(&all) { SYSTEM_WARNING } else { "This also ends every process it started. Unsaved work is lost." };
        let title = format!("End {} and its children?", what(&all));
        st.act_confirmed(vec![Action::KillTree(first.to_ref())], title, body, "End tree", risky(&all));
    }
    ui.separator();
    if ui.button("Suspend").clicked() {
        suspend(st, &all, Action::Suspend, "Suspend");
    }
    if ui.button("Resume").clicked() {
        suspend(st, &all, Action::Resume, "Resume");
    }
    ui.menu_button("Set priority", |ui| {
        for (label, v) in PRIORITIES {
            let on = first.nice == Some(*v);
            if ui.selectable_label(on, *label).clicked() {
                st.act(refs().map(|r| Action::SetPriority(r, *v)));
                ui.close();
            }
        }
    });
    if ui.button("Set CPU affinity\u{2026}").clicked() {
        st.engine.request(crate::telemetry::engine::Job::Inspect(first.to_ref()));
        let mut list: Vec<ProcRef> = refs().filter(|r| r.pid != first.pid).collect();
        list.insert(0, first.to_ref());
        st.dialog = Some(Dialog::Affinity { targets: list, cores: None });
    }
    ui.separator();
    if ui.add_enabled(!first.exe.is_empty(), egui::Button::new("Open file location")).clicked() {
        st.act([Action::OpenLocation(first.exe.to_string())]);
    }
    if ui.add_enabled(!first.cmd.is_empty(), egui::Button::new("Copy command line")).clicked() {
        ui.ctx().copy_text(first.cmd.to_string());
    }
    if ui.add_enabled(!first.exe.is_empty(), egui::Button::new("Copy path")).clicked() {
        ui.ctx().copy_text(first.exe.to_string());
    }
    ui.separator();
    if ui.button("Properties").clicked() {
        st.inspector.open(first.to_ref());
    }
}
