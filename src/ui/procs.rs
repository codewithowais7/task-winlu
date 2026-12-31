//! The process tables: Processes, Users and Details share this one widget.

use super::format as f;
use super::icons::{self, Icon};
use super::rows::{self, Col, Key, Layout, Request, Row};
use super::motion;
use super::theme::{BODY, EDGE, PAD, Palette, strong};
use super::thumbs::Thumbs;
use super::totals::Total;
use super::{Dialog, Page, State, export, scroll, widgets};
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
    /// The row under the pointer in the last frame.
    hover: Option<usize>,
    /// Where the user pulled the end of the list.
    pulled: Option<f32>,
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
        hover: None,
        pulled: None,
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

fn column(c: Col, live: bool, names: f32) -> Column {
    let w = match c {
        // Takes what the others leave, so the numbers stay in view when the window changes.
        // A resizable column would keep its first width instead.
        Col::Name if live => return Column::remainder().at_least(names).clip(true).resizable(false),
        Col::Name => return Column::initial(248.0).at_least(160.0).clip(true),
        Col::Cmd => return Column::initial(520.0).at_least(120.0).clip(true),
        Col::Path => 260.0,
        Col::User => 108.0,
        Col::Status => 104.0,
        Col::Started => 172.0,
        Col::Threads => 84.0,
        // Room for a total in large type.
        Col::Cpu | Col::Mem | Col::Disk | Col::Net | Col::Gpu if live => LOAD,
        Col::Mem | Col::Disk | Col::Net | Col::Rss | Col::Virt => 92.0,
        _ => 76.0,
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
    // Only what is worth a look: from 0.5% CPU, or about 70 MB on a computer with 16 GB.
    if v < 0.0125 { 0.0 } else { v.clamp(0.0, 1.0).sqrt() }
}

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State, t: usize) {
    let snap = st.snap.clone();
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
    let live = t != 2;
    if live {
        st.live.refresh(&snap, st.engine.shared.history.read().ok().as_deref());
    }
    let (totals, thumbs, view) = (&st.live.items, &mut st.thumbs, &mut st.cfg.view);
    let sessions = &snap.sessions;
    let row_height = if live { 32.0 } else { 28.0 };
    let mut clicked: Option<usize> = None;
    let mut flip: Option<Key> = None;
    let mut menu = false;
    let mut inspect = false;
    // Without groups or branches there is nothing to unfold, so no room is kept for it.
    let folds = list.iter().any(|r| r.open.is_some());

    let page = ui.max_rect();
    let hover = table.hover.take();
    // How busy a cell is. Headings of groups never are.
    let load = |i: usize, c: Col| list.get(i).filter(|r| !matches!(r.key, Key::Section(_))).map_or(0.0, |r| heat(c, &r.sums, &snap));
    ui.scope(|ui| {
        let wide = egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.visuals_mut().table.cell_margin = egui::Margin::ZERO;
            let mut b = TableBuilder::new(ui)
                .id_salt(("processes", t))
                .sense(Sense::click())
                .resizable(true)
                .auto_shrink(false)
                .cell_layout(egui::Layout::left_to_right(Align::Center));
            // In a narrow window the names and the five loads stay, and the rest is reached by scrolling.
            let names = (page.width() - 5.0 * (LOAD + 1.0)).clamp(180.0, 330.0);
            for c in table.cols {
                b = b.column(column(*c, live, names));
            }
            if let Some(y) = table.pulled.take() {
                b = b.vertical_scroll_offset(y);
            }
            if let Some(i) = table.scroll_to.take() {
                b = b.scroll_to_row(i, None);
            }
            let body = b.header(if live { HEAD } else { 36.0 }, |mut h| {
                for &c in table.cols {
                    let total = totals.iter().find(|x| live && x.col == c);
                    h.col(|ui| {
                        header(ui, p, c, total, live, &mut table.sort);
                        if live && c == Col::Name {
                            let line = egui::Rect::from_min_size(ui.max_rect().min + vec2(EDGE, 8.0), vec2(ui.max_rect().width() - EDGE, 26.0));
                            let new = egui::UiBuilder::new().max_rect(line).layout(egui::Layout::left_to_right(Align::Center));
                            ui.scope_builder(new, |ui| above_names(ui, p, t, view, sessions));
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, list.len(), |mut line| {
                    let i = line.index();
                    let r = &list[i];
                    let selected = table.selected.as_ref() == Some(&r.key);
                    line.set_selected(selected);
                    let proc = r.index.map(|i| &snap.procs[i]);
                    for &c in table.cols {
                        line.col(|ui| {
                            if c == Col::Name {
                                widgets::row_back(ui, p, page, selected, hover == Some(i));
                                name_cell(ui, p, r, &snap, folds, thumbs, &mut flip);
                            } else {
                                let h = [i.wrapping_sub(1), i, i + 1].map(|i| load(i, c));
                                cell(ui, p, c, r, proc, h);
                            }
                        });
                    }
                    let resp = line.response();
                    if resp.hovered() {
                        table.hover = Some(i);
                    }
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
            table.pulled = scroll::pull(ui, &body);
        });
        scroll::hold(ui, &wide);
    });
    if table.hover != hover {
        ui.ctx().request_repaint();
    }

    if list.is_empty() {
        let at = page.with_min_y(page.top() + HEAD);
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| widgets::empty(ui, p, "Nothing matches", "Press Esc to clear the search."));
    }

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
            ui.set_min_width(216.0);
            context_menu(ui, st, t);
        });
    if inspect {
        inspect_selected(st, t);
    }
}

/// Height of a header with totals: the number, its name, and the last minute as a strip that
/// touches the column below.
const HEAD: f32 = 76.0;
const STRIP: f32 = 20.0;
/// Width of a column with a load.
const LOAD: f32 = 96.0;

/// What stands above the names: the ways to list them, or who is signed in.
fn above_names(ui: &mut Ui, p: &Palette, t: usize, view: &mut View, sessions: &[Session]) {
    if t == 0 {
        widgets::choice(ui, p, view, &[(View::Grouped, "Apps"), (View::Tree, "Tree"), (View::Flat, "List")]);
        return;
    }
    let all: Vec<String> = sessions.iter().map(|s| format!("{}: {}, {}", s.user, s.state, s.kind)).collect();
    ui.add(egui::Label::new(RichText::new(all.join("   ")).color(p.muted)).truncate());
}

/// A column title that sorts. Columns with a `total` also show it for the whole machine.
fn header(ui: &mut Ui, p: &Palette, c: Col, total: Option<&Total>, live: bool, sort: &mut (Col, bool)) {
    let on = sort.0 == c;
    let all = ui.max_rect();
    let r = ui.interact(all, ui.scope_id().with(title(c)), Sense::click());
    let color = if on || r.hovered() { p.text } else { p.muted };
    let rect = egui::Rect::from_min_max(egui::pos2(all.left() + if c == Col::Name { EDGE } else { PAD }, all.top()), all.max - vec2(PAD, 0.0));
    // With totals above, every title sits on the same lower line.
    let line = if live { rect.with_min_y(rect.bottom() - STRIP - 18.0).with_max_y(rect.bottom() - STRIP) } else { rect };
    let align = if numeric(c) { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let font = if on { strong(12.5) } else { egui::FontId::proportional(12.5) };
    let text = widgets::font_in(ui, line, align, title(c), font, color);
    if on {
        let x = if numeric(c) { text.left() - 9.0 } else { text.right() + 9.0 };
        let at = egui::pos2(x, line.center().y + 0.5);
        let tip = if sort.1 { 1.0 } else { -1.0 };
        let shape = [vec2(-3.5, -2.0 * tip), vec2(3.5, -2.0 * tip), vec2(0.0, 2.5 * tip)].map(|v| at + v).to_vec();
        ui.painter().with_clip_rect(all).add(egui::Shape::convex_polygon(shape, p.text, egui::Stroke::NONE));
    }
    let mut label = title(c).to_owned();
    if let Some(t) = total {
        let value = f::opt(t.percent, |v| format!("{v:.0}%"));
        let color = match t.percent {
            None => p.muted,
            Some(v) if v >= 90.0 => p.burn(1.0),
            Some(_) => p.text,
        };
        let above = rect.with_min_y(rect.top() + 8.0).with_max_y(line.top());
        widgets::font_in(ui, above, Align2::RIGHT_CENTER, &value, strong(22.0), color);
        let strip = egui::Rect::from_min_max(egui::pos2(all.left() + 1.0, all.bottom() - STRIP), all.max - vec2(1.0, 0.0));
        widgets::sparkline(ui, p, strip, &t.trend, t.top, c != Col::Net);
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

fn name_cell(ui: &mut Ui, p: &Palette, r: &Row, snap: &Snapshot, folds: bool, thumbs: &mut Thumbs, flip: &mut Option<Key>) {
    let section = matches!(r.key, Key::Section(_));
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.add_space(if folds { EDGE - 6.0 } else { EDGE } + f32::from(r.depth) * 20.0);
    if folds {
        let (at, _) = ui.allocate_exact_size(vec2(18.0, ui.available_height()), Sense::hover());
        if let Some(open) = r.open {
            let hit = ui.interact(at, ui.scope_id().with(("open", &r.key)), Sense::click());
            let turn = motion::blend(ui.ctx(), egui::Id::unique(("turn", &r.key)), open);
            let square = egui::Rect::from_center_size(at.center(), vec2(14.0, 14.0));
            icons::paint(ui.painter(), square, Icon::Fold(turn), if hit.hovered() { p.text } else { p.muted });
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, &*r.label));
            if hit.clicked() {
                *flip = Some(r.key.clone());
            }
        }
        ui.add_space(4.0);
    }
    if section {
        ui.add(egui::Label::new(RichText::new(&*r.label).font(strong(13.0)).color(p.text)).truncate());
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
        ui.add_space(10.0);
    }
    ui.add(egui::Label::new(RichText::new(&*r.label).color(p.text)).truncate());
    let mut note = |text: &str, color| {
        ui.add_space(8.0);
        ui.label(RichText::new(text).small().color(color));
    };
    if r.index.is_none() {
        note(&r.members.len().to_string(), p.muted);
    }
    // Only the states that explain why a program does not react.
    match state {
        Some(ProcState::Suspended) => note("Suspended", p.text),
        #[cfg(target_os = "linux")]
        Some(ProcState::Zombie) => note("Zombie", p.bad),
        _ => {}
    }
}

/// `heat` is how busy the cell above, this one and the one below are.
fn cell(ui: &mut Ui, p: &Palette, c: Col, r: &Row, proc: Option<&Proc>, heat: [f32; 3]) {
    let rect = ui.max_rect();
    let section = matches!(r.key, Key::Section(_));
    let [above, here, below] = heat;
    if here > 0.0 {
        // Busy neighbours grow together into one shape that is round only where it ends.
        let end = |next: f32| if next > 0.0 { 0 } else { 6 };
        let round = egui::CornerRadius { nw: end(above), ne: end(above), sw: end(below), se: end(below) };
        let gap = if below > 0.0 { 1.0 } else { 0.0 };
        ui.painter().rect_filled(egui::Rect::from_min_max(rect.min + vec2(1.0, 0.0), rect.max - vec2(1.0, gap)), round, p.cell(here));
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
        Some(ProcState::Suspended) if c == Col::Status => p.text,
        #[cfg(target_os = "linux")]
        Some(ProcState::Zombie) if c == Col::Status => p.bad,
        _ if quiet => p.muted,
        _ => p.text,
    };
    let align = if numeric(c) { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    widgets::text_in(ui, rect.shrink2(vec2(PAD, 0.0)), align, &text, BODY, color);
    if matches!(c, Col::Cmd | Col::Path) && text.len() > 30 {
        ui.interact(rect, ui.scope_id().with("full"), Sense::hover()).on_hover_text(text);
    }
}

/// What can be done with the selected row, from right to left.
pub fn actions(ui: &mut Ui, p: &Palette, st: &mut State, t: usize) {
    let targets = targets(st, t);
    ui.add_enabled_ui(!targets.is_empty(), |ui| {
        if widgets::main_button(ui, p, "End task").on_hover_text("Ask the program to close (Del)").clicked() {
            end_selected(st, t);
        }
        if widgets::button(ui, p, "Properties").on_hover_text("Enter").clicked() {
            inspect_selected(st, t);
        }
        let stopped = targets.iter().any(|q| q.state == ProcState::Suspended);
        let (label, make): (_, fn(ProcRef) -> Action) =
            if stopped { ("Resume", Action::Resume) } else { ("Suspend", Action::Suspend) };
        if widgets::button(ui, p, label).clicked() {
            suspend(st, &targets, make, label);
        }
    });
    if t == 2 {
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
