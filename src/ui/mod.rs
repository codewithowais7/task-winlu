//! Application shell: navigation, top bar, dialogs, notices and shortcuts.

mod export;
mod format;
mod icons;
mod inspector;
mod lists;
mod performance;
mod procs;
mod rows;
mod settings;
mod theme;
mod thumbs;
mod totals;
mod widgets;

use crate::config::Config;
use crate::platform;
use crate::telemetry::engine::{Engine, Event};
use crate::telemetry::model::*;
use crate::tray::{Tray, TrayEvent};
use eframe::egui::{self, Align, Color32, Key as K, Layout, Modifiers, RichText, Sense, Ui, ViewportCommand, vec2};
use icons::Icon;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{Palette, strong};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Processes,
    Performance,
    Startup,
    Services,
    Users,
    Details,
    Settings,
}

const PAGES: [(Page, Icon, &str); 7] = [
    (Page::Processes, Icon::Processes, "Processes"),
    (Page::Performance, Icon::Performance, "Performance"),
    (Page::Startup, Icon::Startup, "Startup apps"),
    (Page::Services, Icon::Services, "Services"),
    (Page::Users, Icon::Users, "Users"),
    (Page::Details, Icon::Details, "Details"),
    (Page::Settings, Icon::Settings, "Settings"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Quit,
    Tray,
}

enum Dialog {
    Confirm { title: String, body: String, button: String, actions: Vec<Action> },
    Admin(Vec<Action>),
    Affinity { targets: Vec<ProcRef>, cores: Option<Vec<bool>> },
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
    /// Offers to show this file.
    file: Option<String>,
}

/// Everything that outlives a window, so closing to the tray loses nothing.
pub struct State {
    pub engine: Engine,
    pub cfg: Config,
    pub tray: Option<Tray>,
    pub exit: Exit,
    tray_error: Option<String>,
    saved: Config,
    page: Page,
    snap: Arc<Snapshot>,
    paused: bool,
    query: String,
    focus_search: bool,
    tables: [procs::Table; 3],
    perf: performance::Perf,
    lists: lists::Lists,
    thumbs: thumbs::Thumbs,
    live: totals::Live,
    inspector: inspector::Inspector,
    dialog: Option<Dialog>,
    toasts: Vec<Toast>,
}

impl State {
    pub fn new(engine: Engine, cfg: Config) -> Self {
        let mut s = Self {
            thumbs: thumbs::Thumbs::start(engine.shared.clone()),
            live: totals::Live::default(),
            page: PAGES[cfg.page.min(PAGES.len() - 1)].0,
            saved: cfg.clone(),
            engine,
            cfg,
            tray: None,
            exit: Exit::Quit,
            tray_error: None,
            snap: Arc::default(),
            paused: false,
            query: String::new(),
            focus_search: false,
            tables: procs::tables(),
            perf: performance::Perf::default(),
            lists: lists::Lists::default(),
            inspector: inspector::Inspector::default(),
            dialog: None,
            toasts: Vec::new(),
        };
        s.sync_tray();
        s
    }

    fn sync_tray(&mut self) {
        self.tray_error = None;
        if !self.cfg.keep_in_tray {
            self.tray = None;
        } else if self.tray.is_none() {
            match Tray::start(self.engine.shared.clone()) {
                Ok(t) => self.tray = Some(t),
                Err(e) => self.tray_error = Some(e),
            }
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            until: Instant::now() + Duration::from_secs(if error { 8 } else { 4 }),
            file: None,
        });
    }

    fn act(&self, actions: impl IntoIterator<Item = Action>) {
        for a in actions {
            self.engine.act(a, false);
        }
    }

    /// Runs `actions`, first asking when the user wants that or when it is risky.
    fn act_confirmed(&mut self, actions: Vec<Action>, title: String, body: &str, button: &str, risky: bool) {
        if actions.is_empty() {
            return;
        }
        if self.cfg.confirm || risky {
            self.dialog = Some(Dialog::Confirm { title, body: body.into(), button: button.into(), actions });
        } else {
            self.act(actions);
        }
    }

    fn events(&mut self) {
        while let Ok(e) = self.engine.events.try_recv() {
            match e {
                Event::Details(p, d) => {
                    if let Some(Dialog::Affinity { targets, cores }) = &mut self.dialog
                        && targets.first() == Some(&p)
                        && cores.is_none()
                    {
                        *cores = Some(d.as_ref().map(|d| d.affinity.clone()).unwrap_or_default());
                    }
                    self.inspector.receive(&p, d);
                }
                Event::Done { action, result: Ok(note) } => {
                    if !matches!(action, Action::OpenLocation(_)) {
                        let note = if note.is_empty() { String::new() } else { format!(" ({note})") };
                        self.toast(format!("{}: done{note}", action.describe()), false);
                    }
                }
                Event::Done { action, result: Err(ActionError::NeedsAdmin) } => match &mut self.dialog {
                    Some(Dialog::Admin(list)) => list.push(action),
                    _ => self.dialog = Some(Dialog::Admin(vec![action])),
                },
                Event::Done { action, result: Err(e) } => self.toast(format!("{}: {e}", action.describe()), true),
            }
        }
    }
}

pub struct App<'a> {
    st: &'a mut State,
    pal: Palette,
    applied: Option<(bool, usize, u32)>,
    on_top: bool,
}

impl<'a> App<'a> {
    pub fn new(cc: &eframe::CreationContext<'_>, st: &'a mut State) -> Self {
        cc.egui_ctx.set_fonts(theme::fonts(platform::system_fonts));
        st.thumbs.new_window();
        // Plain +/- zoom would bypass the saved setting.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        st.engine.attach(Some(cc.egui_ctx.clone()));
        st.exit = Exit::Quit;
        let pal = Palette::pick(&st.cfg, true);
        Self { st, pal, applied: None, on_top: false }
    }

    fn style(&mut self, ctx: &egui::Context) {
        let system_dark = ctx.system_theme() != Some(egui::Theme::Light);
        self.pal = Palette::pick(&self.st.cfg, system_dark);
        let now = (self.pal.dark, self.st.cfg.accent, self.st.cfg.zoom.to_bits());
        if self.applied != Some(now) {
            self.applied = Some(now);
            theme::apply(ctx, &self.pal);
            ctx.set_zoom_factor(self.st.cfg.zoom);
        }
        if self.on_top != self.st.cfg.always_on_top {
            self.on_top = self.st.cfg.always_on_top;
            let level = if self.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let st = &mut *self.st;
        let press = |m: Modifiers, k: K| ctx.input_mut(|i| i.consume_key(m, k));
        if press(Modifiers::COMMAND, K::F) {
            if matches!(st.page, Page::Performance | Page::Settings) {
                st.page = Page::Processes;
            }
            st.focus_search = true;
        }
        if press(Modifiers::NONE, K::Escape) {
            if st.dialog.is_some() {
                st.dialog = None;
            } else if ctx.egui_wants_keyboard_input() {
                ctx.memory_mut(|m| m.stop_text_input());
            } else if !st.query.is_empty() {
                st.query.clear();
            } else {
                st.inspector.close();
            }
        }
        // Everything below is a plain key, which belongs to a text field while one is active.
        if ctx.egui_wants_keyboard_input() || st.dialog.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        for (i, k) in [K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7].into_iter().enumerate() {
            if press(Modifiers::NONE, k) {
                st.page = PAGES[i].0;
            }
        }
        if press(Modifiers::NONE, K::Space) {
            st.paused = !st.paused;
        }
        if let Some(t) = procs::table_index(st.page) {
            if press(Modifiers::NONE, K::Delete) {
                procs::end_selected(st, t);
            }
            for (k, step) in [(K::ArrowDown, 1), (K::ArrowUp, -1), (K::PageDown, 15), (K::PageUp, -15)] {
                if press(Modifiers::NONE, k) {
                    st.tables[t].step(step);
                }
            }
            for (k, open) in [(K::ArrowRight, true), (K::ArrowLeft, false)] {
                if press(Modifiers::NONE, k) {
                    st.tables[t].set_open(open);
                }
            }
            if press(Modifiers::NONE, K::Enter) {
                procs::inspect_selected(st, t);
            }
        }
    }

    fn rail(&mut self, ui: &mut Ui) {
        let (p, st) = (self.pal, &mut *self.st);
        // A narrow window needs the room for the table.
        let wide = st.cfg.rail_labels && ui.available_width() > 940.0;
        let frame = egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 10, right: 6, top: 12, bottom: 12 });
        let panel = egui::Panel::left("rail").resizable(false).show_separator_line(false);
        panel.exact_size(if wide { 196.0 } else { 58.0 }).frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let tip = if wide { "Hide the labels" } else { "Show the labels" };
            if brand(ui, &p, &mut st.thumbs, wide, tip).clicked() {
                st.cfg.rail_labels = !st.cfg.rail_labels;
            }
            ui.add_space(10.0);
            // Painted below the items, and filled in once the selected one is known.
            let mark = ui.painter().add(egui::Shape::Noop);
            for (i, (page, icon, name)) in PAGES.iter().enumerate() {
                if *page == Page::Settings {
                    ui.add_space((ui.available_height() - 44.0).max(0.0));
                }
                let tip = format!("{name} ({})", i + 1);
                let r = rail_item(ui, &p, *icon, if wide { name } else { "" }, st.page == *page, &tip);
                if st.page == *page {
                    // The highlight slides to the page that was picked.
                    let y = ui.ctx().animate_value_with_time(egui::Id::unique("rail mark"), r.rect.top(), 0.12);
                    let rect = egui::Rect::from_min_size(egui::pos2(r.rect.left(), y), r.rect.size());
                    ui.painter().set(mark, egui::Shape::rect_filled(rect, 9.0, p.raised));
                }
                if r.clicked() {
                    st.page = *page;
                }
            }
        });
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let (p, st) = (self.pal, &mut *self.st);
        let frame = egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 12, right: 16, top: 12, bottom: 10 });
        egui::Panel::top("bar").resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let title = PAGES.iter().find(|x| x.0 == st.page).map_or("", |x| x.2);
                ui.label(RichText::new(title).heading().color(p.text));
                ui.add_space(12.0);
                if !matches!(st.page, Page::Performance | Page::Settings) {
                    search(ui, &p, st);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (icon, tip) = if st.paused { (Icon::Play, "Resume (Space)") } else { (Icon::Pause, "Pause (Space)") };
                    if widgets::icon_button(ui, &p, icon, tip).clicked() {
                        st.paused = !st.paused;
                    }
                    let speeds = [(500, "0.5s"), (1000, "1s"), (2000, "2s")];
                    let pick = ui.scope(|ui| widgets::segmented(ui, &p, &mut st.cfg.interval_ms, &speeds));
                    if pick.inner {
                        st.engine.set_interval(st.cfg.interval_ms);
                    }
                    pick.response.on_hover_text("How often the numbers change");
                    if st.paused {
                        ui.label(RichText::new("Paused").color(p.warn))
                            .on_hover_text("The view is frozen. History is still being recorded.");
                    } else if !matches!(st.page, Page::Processes | Page::Users | Page::Performance) {
                        // Those three pages show the same numbers larger.
                        pills(ui, &p, &st.snap);
                    }
                });
            });
        });
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let (p, st) = (self.pal, &mut *self.st);
        let Some(mut dialog) = st.dialog.take() else { return };
        let mut keep = true;
        let r = egui::Modal::new(egui::Id::unique("dialog")).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            let title = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).font(strong(16.0)).color(p.text));
                ui.add_space(4.0);
            };
            let buttons = |ui: &mut Ui, ok: &str, color: Color32, enabled: bool| {
                let mut picked = None;
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = egui::Button::new(RichText::new(ok).color(Color32::WHITE)).fill(color);
                    let b = ui.add_enabled(enabled, b);
                    if b.clicked() || enabled && ui.input(|i| i.key_pressed(K::Enter)) {
                        picked = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        picked = Some(false);
                    }
                });
                picked
            };
            match &mut dialog {
                Dialog::Confirm { title: t, body, button, actions } => {
                    title(ui, t);
                    ui.label(RichText::new(body.as_str()).color(p.muted));
                    if let Some(yes) = buttons(ui, button, Color32::from_rgb(0xC9, 0x37, 0x37), true) {
                        keep = false;
                        if yes {
                            st.act(std::mem::take(actions));
                        }
                    }
                }
                Dialog::Admin(actions) => {
                    title(ui, "Administrator rights needed");
                    for a in actions.iter().take(8) {
                        ui.label(RichText::new(a.describe()).color(p.text));
                    }
                    let how = "This belongs to the system or another user. You will be asked to authorize only this action.";
                    ui.label(RichText::new(how).color(p.muted));
                    if let Some(yes) = buttons(ui, "Continue", p.fill, true) {
                        keep = false;
                        if yes {
                            for a in std::mem::take(actions) {
                                st.engine.act(a, true);
                            }
                        }
                    }
                }
                Dialog::Affinity { targets, cores } => {
                    title(ui, "CPU affinity");
                    let who = targets.first().map(|t| t.name.as_str()).unwrap_or_default();
                    ui.label(RichText::new(format!("Cores that {who} may run on")).color(p.muted));
                    match cores {
                        None => _ = ui.spinner(),
                        Some(c) if c.is_empty() => _ = ui.label("The current affinity is not available."),
                        Some(c) => {
                            ui.horizontal(|ui| {
                                if ui.button("All").clicked() {
                                    c.fill(true);
                                }
                                if ui.button("None").clicked() {
                                    c.fill(false);
                                }
                            });
                            egui::Grid::new("cores").spacing(vec2(14.0, 6.0)).show(ui, |ui| {
                                for (i, on) in c.iter_mut().enumerate() {
                                    ui.checkbox(on, format!("CPU {i}"));
                                    if i % 4 == 3 {
                                        ui.end_row();
                                    }
                                }
                            });
                        }
                    }
                    let any = cores.as_ref().is_some_and(|c| c.contains(&true));
                    if let Some(yes) = buttons(ui, "Apply", p.fill, any) {
                        keep = false;
                        if let (true, Some(c)) = (yes, cores.take()) {
                            st.act(targets.drain(..).map(|t| Action::SetAffinity(t, c.clone())));
                        }
                    }
                }
            }
        });
        if keep && !r.should_close() && st.dialog.is_none() {
            st.dialog = Some(dialog);
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        let (p, st) = (self.pal, &mut *self.st);
        let now = Instant::now();
        st.toasts.retain(|t| t.until > now);
        let Some(next) = st.toasts.iter().map(|t| t.until).min() else { return };
        ctx.request_repaint_after(next - now);
        let mut open = None;
        let area = egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground);
        area.anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0)).show(ctx, |ui| {
            for t in st.toasts.iter().rev().take(4) {
                let edge = if t.error { p.bad } else { p.border };
                widgets::card(&p).fill(p.raised).stroke(egui::Stroke::new(1.0, edge)).inner_margin(10).show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(&t.text).color(p.text)).wrap());
                        if let Some(f) = &t.file
                            && ui.button("Show file").clicked()
                        {
                            open = Some(f.clone());
                        }
                    });
                });
            }
        });
        if let Some(f) = open {
            st.act([Action::OpenLocation(f)]);
        }
    }

    fn close_requests(&mut self, ctx: &egui::Context) {
        let st = &mut *self.st;
        while let Some(e) = st.tray.as_ref().and_then(|t| t.events.try_recv().ok()) {
            match e {
                TrayEvent::Show => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayEvent::Quit => {
                    st.exit = Exit::Quit;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
        }
        let (closing, minimized) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized == Some(true)));
        st.engine.set_visible(!minimized);
        if st.tray.is_some() && (closing || minimized) {
            st.exit = Exit::Tray;
            if !closing {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}

impl eframe::App for App<'_> {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.close_requests(ctx);
        self.st.events();
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.style(&ctx);
        self.shortcuts(&ctx);
        self.st.thumbs.receive();
        if !self.st.paused {
            self.st.snap = self.st.engine.shared.snapshot();
        }
        self.rail(ui);
        self.top_bar(ui);
        let (p, st) = (self.pal, &mut *self.st);
        inspector::show(ui, &p, st);
        let frame = egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 12, right: 16, top: 0, bottom: 14 });
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if st.snap.seq == 0 {
                ui.centered_and_justified(egui::Ui::spinner);
                return;
            }
            match st.page {
                Page::Processes => procs::show(ui, &p, st, 0),
                Page::Users => procs::show(ui, &p, st, 1),
                Page::Details => procs::show(ui, &p, st, 2),
                Page::Performance => performance::show(ui, &p, st),
                Page::Startup => lists::startup(ui, &p, st),
                Page::Services => lists::services(ui, &p, st),
                Page::Settings => settings::show(ui, &p, st),
            }
        });
        self.dialogs(ui);
        self.toasts(&ctx);
        let st = &mut *self.st;
        st.cfg.page = PAGES.iter().position(|x| x.0 == st.page).unwrap_or(0);
        if st.cfg != st.saved && !ctx.input(|i| i.pointer.any_down()) {
            st.cfg.save();
            st.saved = st.cfg.clone();
        }
    }
}

fn rail_item(ui: &mut Ui, p: &Palette, icon: Icon, label: &str, on: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tip));
    if !on && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(rect, 9.0, p.panel);
    }
    let color = if on || r.hovered() { p.text } else { p.muted };
    let at = egui::Rect::from_center_size(rect.left_center() + vec2(21.0, 0.0), vec2(20.0, 20.0));
    icons::paint(ui.painter(), at, icon, if on { p.accent } else { color });
    if label.is_empty() {
        return r.on_hover_text(tip);
    }
    let text = egui::Rect::from_min_max(egui::pos2(rect.left() + 44.0, rect.top()), rect.max);
    let font = if on { strong(13.5) } else { egui::FontId::proportional(13.5) };
    widgets::font_in(ui, text, egui::Align2::LEFT_CENTER, label, font, color);
    r
}

/// The app's icon and name. A click folds the navigation.
fn brand(ui: &mut Ui, p: &Palette, thumbs: &mut thumbs::Thumbs, wide: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let at = egui::Rect::from_center_size(rect.left_center() + vec2(21.0, 0.0), vec2(26.0, 26.0));
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 9.0, p.panel);
        icons::paint(ui.painter(), at.shrink(3.0), Icon::Menu, p.text);
    } else {
        thumbs.paint_app(ui, at);
    }
    if wide {
        let text = egui::Rect::from_min_max(egui::pos2(rect.left() + 44.0, rect.top()), rect.max);
        widgets::font_in(ui, text, egui::Align2::LEFT_CENTER, "Taskdeck", strong(15.0), p.text);
    }
    r.on_hover_text(tip)
}

fn search(ui: &mut Ui, p: &Palette, st: &mut State) {
    let id = egui::Id::unique("search");
    let edge = if ui.memory(|m| m.has_focus(id)) { p.accent } else { Color32::TRANSPARENT };
    let frame = egui::Frame::new().fill(p.raised).stroke(egui::Stroke::new(1.0, edge)).corner_radius(8);
    frame.inner_margin(egui::Margin::symmetric(9, 3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Search, p.muted);
            let edit = egui::TextEdit::singleline(&mut st.query)
                .id(id)
                .hint_text("Search (Ctrl+F)")
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .min_size(vec2(0.0, 24.0))
                .desired_width(210.0);
            let r = ui.add(edit);
            if std::mem::take(&mut st.focus_search) {
                r.request_focus();
            }
            if !st.query.is_empty() && widgets::icon_button(ui, p, Icon::Close, "Clear").clicked() {
                st.query.clear();
            }
        });
    });
}

fn pills(ui: &mut Ui, p: &Palette, s: &Snapshot) {
    let gpu = s.gpus.iter().filter_map(|g| g.util).reduce(f32::max);
    let items = [
        ("Temp", s.cpu.temp.map(|t| format!("{t:.0}\u{b0}C")), p.muted),
        ("GPU", gpu.map(|v| format!("{v:.0}%")), p.gpu),
        ("RAM", Some(format!("{:.0}%", s.mem.percent())), p.mem),
        ("CPU", Some(format!("{:.0}%", s.cpu.usage)), p.cpu),
    ];
    // Fixed widths, so the bar does not jitter with every update.
    let width = |label: &str| if label == "Temp" { 98.0 } else { 84.0 };
    let mut items: Vec<_> = items.into_iter().filter_map(|(label, value, color)| Some((label, value?, color))).collect();
    // In a narrow window the first ones give way, so the CPU stays.
    let room = ui.available_width() - 12.0;
    while items.iter().map(|i| width(i.0) + ui.spacing().item_spacing.x).sum::<f32>() > room && !items.is_empty() {
        items.remove(0);
    }
    // Drawn right to left.
    for (label, value, color) in items {
        let (rect, _) = ui.allocate_exact_size(vec2(width(label), 26.0), Sense::hover());
        ui.painter().rect_filled(rect, 13.0, p.panel);
        ui.painter().circle_filled(rect.left_center() + vec2(12.0, 0.0), 3.0, color);
        let text = egui::Rect::from_min_max(rect.min + vec2(20.0, 0.0), rect.max - vec2(10.0, 0.0));
        widgets::text_in(ui, text, egui::Align2::LEFT_CENTER, label, 11.5, p.muted);
        widgets::text_in(ui, text, egui::Align2::RIGHT_CENTER, &value, 12.5, p.text);
    }
}
