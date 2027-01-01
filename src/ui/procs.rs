//! The process tables: Processes, Users and Details share this one widget.

use super::format as f;
use super::icons::{self, Icon};
use super::rows::{self, Col, Key, Layout, Request, Row};
use super::motion;
use super::theme::{CELL, EDGE, INSET, Palette};
use super::thumbs::Thumbs;
use super::totals::Total;
use super::{Dialog, Page, State, scroll, theme, widgets};
use crate::config::View;
use crate::platform::PRIORITIES;
use crate::telemetry::model::*;
use eframe::egui::{self, Align, Align2, FontId, Popup, Rect, RichText, Sense, Stroke, Ui, vec2};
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
    /// The rows before the last change of `flipped`. The ones that came fade in.
    before: HashSet<Key>,
    rows: Arc<Vec<Row>>,
    stamp: Option<Stamp>,
    selected: Option<Key>,
    scroll_to: Option<usize>,
    /// To be brought into view as soon as its row is known.
    wanted: Option<Key>,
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
    #[cfg(target_os = "windows")]
    Col::Commit,
    Col::Threads,
    #[cfg(target_os = "windows")]
    Col::Handles,
    Col::Cores,
    Col::Read,
    Col::Write,
    Col::Reads,
    Col::Writes,
    Col::Started,
    Col::Path,
    Col::Cmd,
];

/// The columns of Details that the user wants, in their order. The name always stands first.
fn chosen(titles: &[String]) -> Vec<Col> {
    if titles.is_empty() {
        return DETAILS.to_vec();
    }
    // Another version, or the other system, may have saved a column that is not known here.
    let others = titles.iter().filter_map(|t| DETAILS[1..].iter().find(|c| title(**c) == t));
    [Col::Name].iter().chain(others).copied().collect()
}

fn titles(cols: &[Col]) -> Vec<String> {
    cols.iter().map(|c| title(*c).to_owned()).collect()
}

/// Shows a column of Details or hides it. One that comes back stands where it usually does.
fn switch_column(cols: &mut Vec<Col>, c: Col) {
    if let Some(at) = cols.iter().position(|x| *x == c) {
        cols.remove(at);
        return;
    }
    let after = DETAILS.iter().skip_while(|x| **x != c).skip(1).find_map(|next| cols.iter().position(|x| x == next));
    cols.insert(after.unwrap_or(cols.len()), c);
}

/// Which columns Details has.
pub fn columns(ui: &mut Ui, chosen_now: &mut Vec<String>) {
    let mut cols = chosen(chosen_now);
    egui::Grid::new("columns").spacing(vec2(24.0, 4.0)).show(ui, |ui| {
        for (i, c) in DETAILS[1..].iter().enumerate() {
            if ui.checkbox(&mut cols.contains(c), title(*c)).changed() {
                switch_column(&mut cols, *c);
                *chosen_now = titles(&cols);
            }
            if i % 3 == 2 {
                ui.end_row();
            }
        }
    });
}

/// What can be done with one column of Details. `true` to choose from all of them.
fn column_menu(ui: &mut Ui, c: Col, chosen_now: &mut Vec<String>) -> bool {
    let mut cols = chosen(chosen_now);
    let at = cols.iter().position(|x| *x == c).unwrap_or(0);
    let last = cols.len() - 1;
    if c != Col::Name {
        let mut done = true;
        if ui.add_enabled(at > 1, egui::Button::new("Move left")).clicked() {
            cols.swap(at, at - 1);
        } else if ui.add_enabled(at < last, egui::Button::new("Move right")).clicked() {
            cols.swap(at, at + 1);
        } else if ui.button("Hide").clicked() {
            cols.remove(at);
        } else {
            done = false;
        }
        if done {
            *chosen_now = titles(&cols);
        }
        ui.separator();
    }
    ui.button("Choose columns\u{2026}").clicked()
}

pub fn tables() -> [Table; 3] {
    [PROCESSES, USERS, DETAILS].map(|cols| Table {
        cols,
        sort: (Col::Cpu, true),
        flipped: HashSet::new(),
        flips: 0,
        before: HashSet::new(),
        rows: Arc::default(),
        stamp: None,
        selected: None,
        scroll_to: None,
        wanted: None,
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
        self.before = self.rows.iter().map(|r| r.key.clone()).collect();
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
        if let Some(key) = self.wanted.take() {
            self.scroll_to = self.rows.iter().position(|r| r.key == key);
            self.selected = Some(key);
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
        #[cfg(target_os = "windows")]
        Col::Commit => "Commit",
        #[cfg(target_os = "windows")]
        Col::Handles => "Handles",
        Col::Cores => "CPU affinity",
        Col::Read => "Read",
        Col::Write => "Written",
        Col::Reads => "Reads/s",
        Col::Writes => "Writes/s",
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
        #[cfg(target_os = "windows")]
        Col::Commit => "Memory that Windows keeps ready for this process, in RAM or in the page file",
        #[cfg(target_os = "windows")]
        Col::Handles => "Open files, registry keys, windows and other things of the system",
        Col::Cores => "The logical processors that this process may run on",
        Col::Read => "Bytes read per second",
        Col::Write => "Bytes written per second",
        Col::Reads => "How often it reads per second, also from the cache",
        Col::Writes => "How often it writes per second, also to the cache",
        _ => "",
    }
}

fn numeric(c: Col) -> bool {
    // Windows has names for its priorities.
    !matches!(c, Col::Name | Col::User | Col::Status | Col::Path | Col::Cmd | Col::Started | Col::Cores) && !(c == Col::Priority && cfg!(target_os = "windows"))
}

/// Whether a column tells how busy something is. These are tinted, and joined without gaps.
fn is_load(c: Col) -> bool {
    matches!(c, Col::Cpu | Col::Mem | Col::Disk | Col::Net | Col::Gpu)
}

/// Width of a column in the tables that show loads.
fn live_width(c: Col) -> f32 {
    match c {
        Col::User => 96.0,
        Col::Status => 88.0,
        Col::Pid => 64.0,
        Col::Threads => 74.0,
        Col::Mem => 94.0,
        _ => 82.0,
    }
}

/// The columns that fit in `room` beside names that can still be read. The loads always stay,
/// and the Details page has everything.
fn fitting(cols: &[Col], room: f32) -> Vec<Col> {
    let mut left = room - NAMES - cols.iter().filter(|c| is_load(**c)).map(|c| live_width(*c)).sum::<f32>();
    let mut fits = |c: &Col| {
        if *c == Col::Name || is_load(*c) {
            return true;
        }
        left -= live_width(*c);
        left >= 0.0
    };
    cols.iter().copied().filter(|c| fits(c)).collect()
}

fn column(c: Col, live: bool) -> Column {
    let w = match c {
        // Takes what the others leave, so the numbers stay in view when the window changes.
        Col::Name if live => return Column::remainder().at_least(NAMES_LEAST).clip(true).resizable(false),
        _ if live => return Column::exact(live_width(c)).clip(true),
        Col::Name => return Column::initial(210.0).at_least(160.0).clip(true),
        // The last one goes on to the edge of a wide window.
        Col::Cmd => return Column::remainder().at_least(520.0).clip(true).resizable(false),
        Col::Path => 260.0,
        Col::User => 132.0,
        Col::Status => 80.0,
        Col::Started => 104.0,
        #[cfg(target_os = "linux")]
        Col::Nice => 52.0,
        Col::Rss | Col::Virt | Col::Read | Col::Write => 82.0,
        #[cfg(target_os = "windows")]
        Col::Commit => 82.0,
        #[cfg(target_os = "windows")]
        Col::Priority => 106.0,
        Col::Cores => 92.0,
        Col::Pid | Col::Ppid | Col::Cpu => 62.0,
        _ => 66.0,
    };
    Column::initial(w).at_least(44.0).clip(true)
}

fn value(c: Col, r: &Row, p: Option<&Proc>, now: f64) -> String {
    // Threads of the kernel have no memory of their own, which is not the same as using little.
    let memory = |v: u64| if v == 0 { f::NONE.to_owned() } else { f::bytes(v) };
    let field = |g: &dyn Fn(&Proc) -> String| p.map(g).unwrap_or_default();
    let s = &r.sums;
    match c {
        Col::Name => r.label.to_string(),
        Col::Cpu => f::table_pct(s.cpu),
        Col::Mem => f::table_bytes(s.mem),
        Col::Disk => f::opt(s.disk, f::table_rate),
        Col::Net => f::opt(s.net, f::table_bits),
        Col::Gpu => f::opt(s.gpu, f::table_pct),
        Col::Threads => s.threads.to_string(),
        Col::Pid => field(&|p| p.pid.to_string()),
        Col::Ppid => field(&|p| p.ppid.to_string()),
        Col::User => field(&|p| if p.user.is_empty() { f::NONE.into() } else { p.user.to_string() }),
        Col::Status => field(&|p| p.state.label().into()),
        Col::Priority => field(&|p| priority(p.priority)),
        #[cfg(target_os = "linux")]
        Col::Nice => field(&|p| f::opt(p.nice, |n| n.to_string())),
        Col::Virt => field(&|p| memory(p.virt)),
        Col::Rss => field(&|p| memory(p.rss)),
        #[cfg(target_os = "windows")]
        Col::Commit => field(&|p| f::opt(p.commit, memory)),
        #[cfg(target_os = "windows")]
        Col::Handles => field(&|p| f::opt(p.handles, |n| n.to_string())),
        Col::Cores => field(&|p| p.cores.as_deref().unwrap_or(f::NONE).to_owned()),
        Col::Read => field(&|p| f::opt(p.disk_read, f::table_rate)),
        Col::Write => field(&|p| f::opt(p.disk_write, f::table_rate)),
        Col::Reads => field(&|p| f::opt(p.reads, |n| format!("{n:.0}"))),
        Col::Writes => field(&|p| f::opt(p.writes, |n| format!("{n:.0}"))),
        Col::Started => field(&|p| f::moment(p.started, now)),
        Col::Path => field(&|p| p.exe.to_string()),
        Col::Cmd => field(&|p| p.cmd.to_string()),
    }
}

/// The name of a base priority on Windows. Some processes of the system have one between the names.
pub fn priority(v: i32) -> String {
    let name = match v {
        4 => "Low",
        6 => "Below normal",
        8 => "Normal",
        10 => "Above normal",
        13 => "High",
        24 => "Realtime",
        _ => "",
    };
    if cfg!(target_os = "linux") || name.is_empty() { v.to_string() } else { name.into() }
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
    // A few clear steps. Many shades that are almost the same would only look restless.
    (v.clamp(0.0, 1.0).sqrt() * STEPS).round() / STEPS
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
    let (totals, thumbs) = (&st.live.items, &mut st.thumbs);
    let mut clicked: Option<usize> = None;
    let mut flip: Option<Key> = None;
    let mut menu = false;
    let mut inspect = false;
    // Without groups or branches there is nothing to unfold, so no room is kept for it.
    let folds = list.iter().any(|r| r.open.is_some());
    // Under a title everything is one step deeper, which its place already tells.
    let titled = u8::from(list.iter().any(|r| matches!(r.key, Key::Section(_))));

    let page = ui.max_rect();
    let hover = table.hover.take();
    let cols = if live { fitting(table.cols, page.width()) } else { chosen(&st.cfg.columns) };
    let is_section = |r: &Row| matches!(r.key, Key::Section(_));
    let unfold = if table.before.is_empty() { 1.0 } else { motion::appear(ui.ctx(), egui::Id::unique(("unfold", t, table.flips)), 0.16) };
    if unfold >= 1.0 {
        table.before.clear();
    }
    let (columns, mut choose) = (&mut st.cfg.columns, false);
    ui.scope(|ui| {
        let wide = egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.visuals_mut().table.cell_margin = egui::Margin::ZERO;
            let mut b = TableBuilder::new(ui)
                // The widths belong to the columns, not to their places.
                .id_salt(("processes", t, (!live).then_some(&cols)))
                .sense(Sense::click())
                .resizable(true)
                .auto_shrink(false)
                .cell_layout(egui::Layout::left_to_right(Align::Center));
            for c in &cols {
                b = b.column(column(*c, live));
            }
            if let Some(y) = table.pulled.take() {
                b = b.vertical_scroll_offset(y);
            }
            if let Some(i) = table.scroll_to.take() {
                b = b.scroll_to_row(i, None);
            }
            let body = b.header(if live { HEAD } else { 34.0 }, |mut h| {
                for &c in &cols {
                    let total = totals.iter().find(|x| live && x.col == c);
                    h.col(|ui| {
                        let r = header(ui, p, c, total, &mut table.sort);
                        if !live {
                            Popup::context_menu(&r).style(theme::menu).show(|ui| choose |= column_menu(ui, c, columns));
                        }
                    });
                }
            })
            .body(|body| {
                let heights = list.iter().map(|r| if is_section(r) { 42.0 } else { ROW });
                body.heterogeneous_rows(heights, |mut line| {
                    let i = line.index();
                    let r = &list[i];
                    let selected = table.selected.as_ref() == Some(&r.key);
                    line.set_selected(selected);
                    let fresh = unfold < 1.0 && !table.before.contains(&r.key);
                    let proc = r.index.map(|i| &snap.procs[i]);
                    let veil = widgets::row_veil(p, selected, hover == Some(i) && !is_section(r));
                    for &c in &cols {
                        line.col(|ui| {
                            if fresh {
                                ui.multiply_opacity(unfold);
                            }
                            if c == Col::Name {
                                widgets::row_back(ui, page, veil);
                                name_cell(ui, p, r, &snap, folds.then_some(titled), thumbs, &mut flip);
                                return;
                            }
                            if live && is_load(c) && !is_section(r) {
                                // One surface from the first row to the last. The veil of the row lies over it.
                                ui.painter().rect_filled(ui.max_rect(), 0.0, p.cell(heat(c, &r.sums, &snap)).blend(veil));
                            }
                            edge(ui, p);
                            if !is_section(r) {
                                cell(ui, p, c, r, proc, snap.time);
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
        // A column that is cut off by the edge of the window fades out there.
        if wide.content_size.x - wide.state.clamped_offset().x > wide.inner_rect.width() + 1.0 {
            widgets::fade_right(ui, wide.inner_rect, p.panel);
        }
    });
    if table.hover != hover {
        ui.ctx().request_repaint();
    }
    if choose {
        st.dialog = Some(Dialog::Columns);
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
        .style(theme::menu)
        .open_memory(menu.then_some(egui::SetOpenCommand::Bool(true)))
        .show(|ui| {
            ui.set_min_width(216.0);
            context_menu(ui, st, t);
        });
    if inspect {
        inspect_selected(st, t);
    }
}

/// Height of a header with totals: the number and its name.
const HEAD: f32 = 54.0;
const ROW: f32 = 28.0;
/// Names get at least this much room before any column but the loads is shown, ...
const NAMES: f32 = 230.0;
/// ... and never less than this. A window that is narrower still scrolls sideways.
const NAMES_LEAST: f32 = 160.0;
/// How many shades of load there are.
const STEPS: f32 = 7.0;

/// The ways to list the processes.
pub fn views(ui: &mut Ui, p: &Palette, st: &mut State) {
    widgets::choice(ui, p, &mut st.cfg.view, &[(View::Grouped, "Apps"), (View::Tree, "Tree"), (View::Flat, "List")]);
}

/// Sorts like a click on the title of a column. Choosing the same one again turns the order around.
pub fn sort_menu(ui: &mut Ui, st: &mut State, t: usize) {
    let table = &mut st.tables[t];
    let room = ui.ctx().content_rect().height() * 0.6;
    egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
        for &c in table.cols {
            if ui.selectable_label(table.sort.0 == c, title(c)).clicked() {
                sort_by(&mut table.sort, c);
            }
        }
    });
}

fn sort_by(sort: &mut (Col, bool), c: Col) {
    *sort = if sort.0 == c { (c, !sort.1) } else { (c, numeric(c)) };
}

/// Who is signed in.
pub fn sessions(ui: &mut Ui, p: &Palette, st: &State) {
    let all: Vec<String> = st.snap.sessions.iter().map(|s| format!("{}: {}, {}", s.user, s.state, s.kind)).collect();
    // What can be done stands to the right of it.
    let room = (ui.available_width() - 420.0).max(0.0);
    let (rect, r) = ui.allocate_exact_size(vec2(room, 28.0), Sense::hover());
    let all = all.join("   ");
    widgets::text_in(ui, rect, Align2::LEFT_CENTER, &all, CELL, p.muted);
    r.on_hover_text(all);
}

/// The fine line at the left of a column. It runs from the header to the last row.
fn edge(ui: &Ui, p: &Palette) {
    let rect = ui.max_rect();
    ui.painter().vline(rect.left() + 0.5, rect.y_range(), Stroke::new(1.0, p.border));
}

/// A column title that sorts. Columns with a `total` also show it for the whole machine.
fn header(ui: &mut Ui, p: &Palette, c: Col, total: Option<&Total>, sort: &mut (Col, bool)) -> egui::Response {
    let on = sort.0 == c;
    let all = ui.max_rect();
    let r = in_view(ui, title(c), Sense::click());
    let full = total.and_then(|t| t.percent).is_some_and(|v| v >= 90.0);
    if full {
        ui.painter().rect_filled(all, 0.0, p.cell(1.0));
    }
    let hot = motion::blend(ui.ctx(), r.id.with("hot"), r.hovered());
    ui.painter().rect_filled(all, 0.0, p.raised.gamma_multiply(hot));
    if c != Col::Name {
        edge(ui, p);
    }
    if on {
        widgets::sort_mark(ui, p, all, sort.1);
    }
    let left = if c == Col::Name { EDGE } else { INSET };
    let rect = Rect::from_min_max(all.min + vec2(left, 0.0), all.max - vec2(INSET, 0.0));
    let align = if numeric(c) { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    // Every title sits on the same low line, so the totals have the room above it.
    let line = rect.with_min_y(rect.bottom() - 23.0).with_max_y(rect.bottom() - 5.0);
    widgets::text_in(ui, line, align, title(c), CELL, if on || full { p.text } else { p.muted });
    let mut label = title(c).to_owned();
    if let Some(t) = total {
        let value = f::opt(t.percent, |v| format!("{v:.0}%"));
        let above = rect.with_min_y(rect.top() + 11.0).with_max_y(line.top());
        widgets::font_in(ui, above, Align2::RIGHT_CENTER, &value, FontId::proportional(17.0), if t.percent.is_some() { p.text } else { p.muted });
        label = format!("{label} {value}");
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    if r.clicked() {
        sort_by(sort, c);
    }
    if total.is_none() && hint(c).is_empty() {
        return r;
    }
    r.on_hover_ui(|ui| {
        if let Some(t) = total {
            ui.label(RichText::new(&t.detail).color(p.text));
            let (graph, _) = ui.allocate_exact_size(vec2(240.0, 56.0), Sense::hover());
            widgets::sparkline(ui, p, graph, &t.trend, t.top);
        }
        ui.label(RichText::new(hint(c)).small().color(p.muted));
    })
}

/// The chevron that opens and closes a row. `at` is where it is drawn and where it can be hit.
fn fold(ui: &mut Ui, p: &Palette, r: &Row, open: bool, at: Rect, flip: &mut Option<Key>) {
    let hit = ui.interact(at, ui.scope_id().with(("open", &r.key)), Sense::click());
    let turn = motion::blend(ui.ctx(), egui::Id::unique(("turn", &r.key)), open);
    let square = Rect::from_center_size(at.center(), vec2(12.0, 12.0));
    icons::paint(ui.painter(), square, Icon::Fold(turn), if hit.hovered() { p.text } else { p.muted });
    hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, &*r.label));
    if hit.clicked() {
        *flip = Some(r.key.clone());
    }
}

/// `folds` is there when some rows can be opened, and tells how many steps not to indent.
fn name_cell(ui: &mut Ui, p: &Palette, r: &Row, snap: &Snapshot, folds: Option<u8>, thumbs: &mut Thumbs, flip: &mut Option<Key>) {
    if matches!(r.key, Key::Section(_)) {
        // The title of a part of the list, with air above it.
        let rect = ui.max_rect();
        let line = Rect::from_min_max(rect.min + vec2(EDGE, 10.0), rect.max - vec2(24.0, 2.0));
        let text = widgets::font_in(ui, line, Align2::LEFT_CENTER, &r.label, FontId::proportional(15.5), p.text);
        fold(ui, p, r, r.open == Some(true), Rect::from_center_size(egui::pos2(text.right() + 14.0, line.center().y), vec2(22.0, 22.0)), flip);
        return;
    }
    ui.spacing_mut().item_spacing.x = 0.0;
    let depth = f32::from(r.depth.saturating_sub(folds.unwrap_or(0)));
    ui.add_space(if folds.is_some() { EDGE - 4.0 } else { EDGE } + depth * 20.0);
    if folds.is_some() {
        let (at, _) = ui.allocate_exact_size(vec2(20.0, ui.available_height()), Sense::hover());
        if let Some(open) = r.open {
            fold(ui, p, r, open, at, flip);
        }
        ui.add_space(6.0);
    }
    let state = r.index.map(|i| snap.procs[i].state);
    let suspended = state == Some(ProcState::Suspended);
    if let Some(q) = r.index.or(r.members.first().copied()).map(|i| &snap.procs[i]) {
        let (at, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        let opacity = if suspended { 0.45 } else { 1.0 };
        // A row for a whole user stands for a person, not for a program.
        let person = r.index.is_none() && r.depth == 0;
        if person || !thumbs.paint(ui, at, &q.icon, opacity) {
            let (icon, color) = match q.kind {
                _ if person => (Icon::Users, p.text),
                ProcKind::System => (Icon::Settings, p.muted),
                _ => (Icon::Program, p.accent),
            };
            icons::paint(ui.painter(), at, icon, color.gamma_multiply(opacity));
        }
        ui.add_space(8.0);
    }
    let members = if r.index.is_none() { format!("({})", r.members.len()) } else { String::new() };
    // A long name leaves room for the number behind it.
    let behind = if members.is_empty() { 0.0 } else { widgets::text_width(ui, &members, FontId::proportional(CELL)) + 7.0 };
    let room = vec2((ui.available_width() - behind).max(0.0), ui.available_height());
    ui.allocate_ui(room, |ui| ui.add(egui::Label::new(RichText::new(&*r.label).size(CELL).color(p.text)).truncate()));
    let mut note = |text: &str, color| {
        ui.add_space(5.0);
        ui.label(RichText::new(text).size(CELL).color(color));
    };
    if !members.is_empty() {
        note(&members, p.muted);
    }
    // Only the states that explain why a program does not react.
    match state {
        Some(ProcState::Suspended) => note("Suspended", p.muted),
        #[cfg(target_os = "linux")]
        Some(ProcState::Zombie) => note("Zombie", p.bad),
        _ => {}
    }
}

fn cell(ui: &mut Ui, p: &Palette, c: Col, r: &Row, proc: Option<&Proc>, now: f64) {
    let rect = ui.max_rect();
    let text = value(c, r, proc, now);
    // What says how much a program needs stands out from what only describes it.
    let quiet = !(is_load(c) || matches!(c, Col::Rss | Col::Virt)) || text == f::NONE;
    let color = match proc.map(|q| q.state) {
        Some(ProcState::Suspended) if c == Col::Status => p.text,
        #[cfg(target_os = "linux")]
        Some(ProcState::Zombie) if c == Col::Status => p.bad,
        _ if quiet => p.muted,
        _ => p.text,
    };
    let align = if numeric(c) { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let whole = widgets::text_in(ui, rect.shrink2(vec2(INSET, 0.0)), align, &text, CELL, color);
    let full = match (c, proc) {
        (Col::Started, Some(q)) => f::stamp(q.started),
        _ if whole => return,
        _ => text,
    };
    in_view(ui, "full", Sense::hover()).on_hover_text(full);
}

/// Feels the pointer only where the cell can be seen. A note stays open for as long as the pointer
/// is in what it belongs to, so it would outlive a column that the properties cover.
fn in_view(ui: &Ui, id: &str, sense: Sense) -> egui::Response {
    ui.interact(ui.max_rect().intersect(ui.clip_rect()), ui.scope_id().with(id), sense)
}

/// What can be done with the selected row, from right to left.
pub fn actions(ui: &mut Ui, p: &Palette, st: &mut State, t: usize) {
    let targets = targets(st, t);
    // Without room for the names, the icons have to do.
    let named = ui.available_width() > 330.0;
    let act = |ui: &mut Ui, icon: Icon, label: &str, tip: &str| {
        if named { widgets::action(ui, p, icon, label).on_hover_text(tip) } else { widgets::icon_button(ui, p, icon, label) }.clicked()
    };
    ui.add_enabled_ui(!targets.is_empty(), |ui| {
        if act(ui, Icon::Info, "Properties", "Enter") {
            inspect_selected(st, t);
        }
        let stopped = targets.iter().any(|q| q.state == ProcState::Suspended);
        if stopped && act(ui, Icon::Play, "Resume", "Let the program go on") {
            suspend(st, &targets, Action::Resume, "Resume");
        } else if !stopped && act(ui, Icon::Sleep, "Suspend", "Stop the program for a while") {
            suspend(st, &targets, Action::Suspend, "Suspend");
        }
        if act(ui, Icon::End, "End task", "Ask the program to close (Del)") {
            end_selected(st, t);
        }
    });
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
    // On Wayland no program may bring another one to the front.
    #[cfg(target_os = "windows")]
    if first.kind == ProcKind::App && ui.button("Switch to").clicked() {
        st.act([Action::SwitchTo(all.iter().map(|p| p.pid).collect())]);
    }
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
    if t != 2 && ui.button("Go to details").clicked() {
        // A search for the group may leave out this process of it.
        st.query.clear();
        st.tables[2].wanted = Some(Key::Proc(first.pid, first.start));
        st.page = Page::Details;
    }
    if ui.button("Properties").clicked() {
        st.inspector.open(first.to_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loads_are_always_in_view_and_the_rest_only_with_room_for_names() {
        let count = |room| fitting(PROCESSES, room).len();
        assert_eq!(count(300.0), 6, "the name and the five loads");
        assert_eq!(fitting(PROCESSES, 756.0).last(), Some(&Col::Pid), "a window on half of a full HD screen");
        assert_eq!(count(1400.0), PROCESSES.len());
        for room in (400..1400).step_by(20).map(|r| r as f32) {
            let taken: f32 = fitting(PROCESSES, room).iter().skip(1).map(|c| live_width(*c)).sum();
            assert!(count(room) == 6 || room - taken >= NAMES, "{room}: names keep {}", room - taken);
        }
    }

    #[test]
    fn details_shows_the_columns_that_were_chosen() {
        assert_eq!(chosen(&[]), DETAILS);
        let saved = ["Command line", "PID", "Something of the next version"].map(String::from);
        assert_eq!(chosen(&saved), [Col::Name, Col::Cmd, Col::Pid]);
        // Without any other column, the name is left, and not everything again.
        assert_eq!(chosen(&titles(&[Col::Name])), [Col::Name]);
        let mut cols = vec![Col::Name, Col::Path, Col::Pid];
        for c in [Col::Pid, Col::User, Col::Cmd] {
            switch_column(&mut cols, c);
        }
        assert_eq!(cols, [Col::Name, Col::User, Col::Path, Col::Cmd]);
        let names: HashSet<_> = titles(DETAILS).into_iter().collect();
        assert_eq!(names.len(), DETAILS.len(), "two columns with one title cannot be told apart");
    }

    fn a_thread_of_the_kernel() -> (Row, Proc) {
        let p = Proc {
            pid: 2,
            ppid: 0,
            start: 1,
            started: 1_790_000_000.0,
            name: "kthreadd".into(),
            app: None,
            kind: ProcKind::System,
            exe: "".into(),
            icon: "".into(),
            cmd: "".into(),
            user: "root".into(),
            state: ProcState::Running,
            cpu: 0.0,
            mem: 0,
            rss: 0,
            virt: 0,
            disk_read: None,
            disk_write: None,
            reads: None,
            writes: None,
            net: None,
            gpu: None,
            threads: 1,
            priority: 20,
            nice: Some(0),
            cores: None,
            handles: None,
            commit: None,
        };
        let key = Key::Proc(p.pid, p.start);
        (Row { key, label: p.name.clone(), depth: 0, index: Some(0), members: vec![0], open: None, sums: rows::Sums::default() }, p)
    }

    #[test]
    fn a_note_goes_away_when_the_properties_cover_its_column() {
        let pal = Palette::pick(&crate::config::Config::default(), true, None);
        let (r, p) = a_thread_of_the_kernel();
        let place = Rect::from_min_size(egui::pos2(300.0, 100.0), vec2(104.0, HEAD));
        // The pointer rests on `on`. They open after a second, and the table ends left of the column then.
        let shown = |on: &str, note: &str, add: &dyn Fn(&mut Ui)| {
            let seen = widgets::tests::resting(on, |i, ui| {
                ui.set_clip_rect(ui.clip_rect().with_max_x(if i < 30 { 800.0 } else { 290.0 }));
                ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| add(ui));
            });
            [29, 59].map(|i| seen[i].iter().any(|t| t == note))
        };
        let (short, whole) = (f::moment(p.started, p.started), f::stamp(p.started));
        assert_eq!(shown(&short, &whole, &|ui| cell(ui, &pal, Col::Started, &r, Some(&p), p.started)), [true, false], "a cell");
        let c = Col::Rss;
        assert_eq!(shown(title(c), hint(c), &|ui| _ = header(ui, &pal, c, None, &mut (Col::Cpu, true))), [true, false], "a title");
    }

    #[test]
    fn a_path_is_repeated_at_the_pointer_only_when_a_part_of_it_cannot_be_read() {
        let pal = Palette::pick(&crate::config::Config::default(), true, None);
        let place = Rect::from_min_size(egui::pos2(300.0, 100.0), vec2(260.0, ROW));
        let times = |path: &str, right: f32| {
            let (r, mut p) = a_thread_of_the_kernel();
            p.exe = path.into();
            let seen = widgets::tests::resting(path, |_, ui| {
                ui.set_clip_rect(ui.clip_rect().with_max_x(right));
                ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| cell(ui, &pal, Col::Path, &r, Some(&p), p.started));
            });
            seen[59].iter().filter(|t| *t == path).count()
        };
        assert_eq!(times("/usr/libexec/gsd-disk-utility-no", 800.0), 1, "all of it is there");
        assert_eq!(times("/usr/libexec/evolution-data-server/evolution-alarm-notify", 800.0), 2, "longer than the column");
        assert_eq!(times("/usr/bin/gnome-shell", 400.0), 2, "the window ends before the path does");
    }

    #[test]
    fn a_thread_of_the_kernel_shows_no_memory_instead_of_none_used() {
        let (r, mut p) = a_thread_of_the_kernel();
        let show = |p: &Proc| [Col::Rss, Col::Virt].map(|c| value(c, &r, Some(p), p.started));
        assert_eq!(show(&p), [f::NONE, f::NONE]);
        (p.rss, p.virt) = (3 << 20, 5 << 20);
        assert_eq!(show(&p), ["3.0 MB", "5.0 MB"]);
    }

    #[test]
    fn a_busy_program_stands_out_from_an_idle_one() {
        let snap = Snapshot { mem: Mem { total: 16 << 30, ..Mem::default() }, ..Snapshot::default() };
        let cpu = |cpu| heat(Col::Cpu, &rows::Sums { cpu, ..Default::default() }, &snap);
        let shades: Vec<f32> = [0.0, 0.1, 3.0, 12.0, 40.0, 90.0].map(cpu).to_vec();
        assert!(shades.is_sorted() && shades[0] == 0.0 && shades[1] == 0.0, "{shades:?}");
        assert!(shades[2] > 0.0 && shades[3] > shades[2] && shades[5] == 1.0, "{shades:?}");
        assert_eq!(heat(Col::Gpu, &rows::Sums::default(), &snap), 0.0, "no number is no load");
    }
}
