//! Application shell: tabs, status bar, dialogs, notices and shortcuts.

mod export;
mod format;
mod icons;
mod inspector;
mod licences;
mod lists;
mod motion;
mod performance;
mod procs;
mod rows;
mod scroll;
mod settings;
mod theme;
mod thumbs;
mod totals;
mod widgets;

use crate::config::Config;
use crate::platform;
use crate::telemetry::engine::{Engine, Event};
use crate::telemetry::model::*;
use crate::telemetry::update::Updates;
use crate::tray::{Call, Tray};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Align, Key as K, Layout, Margin, Modifiers, RichText, Sense, Stroke, Ui, ViewportCommand, vec2};
use icons::Icon;
use egui::emath::TSTransform;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{BODY, EDGE, INSET, PAD, Palette, ROUND, strong};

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

const PAGES: [(Page, &str); 7] = [
    (Page::Processes, "Processes"),
    (Page::Performance, "Performance"),
    (Page::Startup, "Startup"),
    (Page::Services, "Services"),
    (Page::Users, "Users"),
    (Page::Details, "Details"),
    (Page::Settings, "Settings"),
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
    Licences,
}

struct Toast {
    text: String,
    error: bool,
    born: Instant,
    /// Without an end it stays until the user closes it.
    until: Option<Instant>,
    /// A button, and what it does.
    offer: Option<(&'static str, Action)>,
}

/// Everything that outlives a window, so closing to the tray loses nothing.
pub struct State {
    pub engine: Engine,
    pub cfg: Config,
    pub tray: Option<Tray>,
    /// From the tray, and from Task Winlu being started again.
    pub calls: Receiver<Call>,
    call: Sender<Call>,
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
    updates: Updates,
}

impl State {
    pub fn new(engine: Engine, cfg: Config) -> Self {
        let (call, calls) = crossbeam_channel::unbounded();
        let mut s = Self {
            thumbs: thumbs::Thumbs::start(engine.shared.clone()),
            live: totals::Live::default(),
            page: PAGES[cfg.page.min(PAGES.len() - 1)].0,
            saved: cfg.clone(),
            engine,
            cfg,
            tray: None,
            calls,
            call,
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
            updates: Updates::default(),
        };
        s.sync_tray();
        s
    }

    /// Brings up the window, from any thread and also when there is none.
    pub fn show_from_outside(&self) -> impl Fn() + Send + use<> {
        let (call, shared) = (self.call.clone(), self.engine.shared.clone());
        move || {
            call.send(Call::Show).ok();
            shared.repaint();
        }
    }

    fn sync_tray(&mut self) {
        self.tray_error = None;
        if !self.cfg.keep_in_tray {
            self.tray = None;
        } else if self.tray.is_none() {
            match Tray::start(self.engine.shared.clone(), self.call.clone()) {
                Ok(t) => self.tray = Some(t),
                Err(e) => self.tray_error = Some(e),
            }
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            born: Instant::now(),
            until: Some(Instant::now() + Duration::from_secs(if error { 8 } else { 4 })),
            offer: None,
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
                Event::Update(answer) => {
                    if let Some(version) = self.updates.receive(answer, Instant::now()) {
                        self.toasts.push(Toast {
                            text: format!("Task Winlu {version} is available."),
                            error: false,
                            born: Instant::now(),
                            until: None,
                            offer: Some(("Download", Action::GetUpdate)),
                        });
                    }
                }
                Event::Done { action, result: Ok(note) } => {
                    if !matches!(action, Action::OpenLocation(_) | Action::GetUpdate) {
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
    applied: Option<(bool, usize, u32, bool)>,
    on_top: bool,
    wheel: scroll::Wheel,
    desktop: theme::Desktop,
}

impl<'a> App<'a> {
    pub fn new(cc: &eframe::CreationContext<'_>, st: &'a mut State) -> Self {
        platform::fit(cc);
        cc.egui_ctx.set_fonts(theme::fonts(platform::system_fonts));
        st.thumbs.new_window();
        // Plain +/- zoom would bypass the saved setting.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        st.engine.attach(Some(cc.egui_ctx.clone()));
        st.exit = Exit::Quit;
        let pal = Palette::pick(&st.cfg, true);
        let desktop = theme::Desktop::new(&cc.egui_ctx, st.cfg.theme == crate::config::Theme::System);
        Self { st, pal, applied: None, on_top: false, wheel: scroll::Wheel::default(), desktop }
    }

    fn style(&mut self, ctx: &egui::Context, window: &eframe::Frame) {
        let system_dark = ctx.system_theme() != Some(egui::Theme::Light);
        self.pal = Palette::pick(&self.st.cfg, system_dark);
        let calm = self.desktop.calm();
        let now = (self.pal.dark, self.st.cfg.accent, self.st.cfg.zoom.to_bits(), calm);
        if self.applied != Some(now) {
            self.applied = Some(now);
            theme::apply(ctx, &self.pal, calm);
            platform::title_bar(ctx, window, self.pal.dark, [self.pal.bg, self.pal.text]);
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
        // One layer at a time: an open menu takes the key for itself.
        if !egui::Popup::is_any_open(ctx) && press(Modifiers::NONE, K::Escape) {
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

    fn tabs(&mut self, ui: &mut Ui) {
        const SEARCH: f32 = 240.0;
        let (p, st) = (self.pal, &mut *self.st);
        let list = !matches!(st.page, Page::Performance | Page::Settings);
        let mut below = false;
        let strip = |name: &str, margin: Margin| {
            let frame = egui::Frame::new().fill(p.bg).inner_margin(margin);
            egui::Panel::top(name.to_owned()).resizable(false).show_separator_line(false).frame(frame)
        };
        let edge = INSET as i8;
        let r = strip("tabs", Margin { left: edge, right: edge, top: 4, bottom: edge }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let names = PAGES.map(|x| x.1);
                let words: f32 = names.iter().map(|n| widgets::text_width(ui, n, strong(BODY))).sum();
                let pad = ((ui.available_width() - words - SEARCH - EDGE) / (2 * PAGES.len()) as f32).clamp(INSET, PAD);
                let open = PAGES.iter().position(|x| x.0 == st.page).unwrap_or(0);
                if let Some(i) = widgets::tabs(ui, &p, &names, open, pad) {
                    st.page = PAGES[i].0;
                }
                // Without room beside the tabs, the search gets its own line.
                below = list && ui.available_width() < 170.0;
                if list && !below {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        search(ui, &p, st, (ui.available_width() - PAD).min(SEARCH));
                    });
                }
            });
        });
        let mut last = r.response.rect;
        if below {
            let r = strip("search", Margin { left: edge, right: edge, top: 0, bottom: edge }).show(ui, |ui| search(ui, &p, st, ui.available_width()));
            last = r.response.rect;
        }
        ui.painter().hline(last.x_range(), last.bottom() - 0.5, Stroke::new(1.0, p.border));
    }

    /// The bottom line: what is shown on the left, what can be done about it on the right.
    fn status(&mut self, ui: &mut Ui) {
        let (p, st) = (self.pal, &mut *self.st);
        // The icon has a margin of its own, so its line starts where the text of the page does.
        let frame = egui::Frame::new().fill(p.bg).inner_margin(Margin { left: 14, right: INSET as i8, top: INSET as i8, bottom: INSET as i8 });
        let r = egui::Panel::bottom("status").resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let room = ui.available_width();
                let (icon, tip) = if st.paused { (Icon::Play, "Resume (Space)") } else { (Icon::Pause, "Pause (Space)") };
                if widgets::icon_button(ui, &p, icon, tip).clicked() {
                    st.paused = !st.paused;
                }
                if st.paused {
                    let font = strong(13.0);
                    let width = widgets::text_width(ui, "Paused", font.clone()) + 16.0;
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
                    ui.painter().rect_filled(rect, 6.0, p.accent);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Paused", font, p.on_accent);
                    r.on_hover_text("The view is frozen. History is still being recorded.");
                } else {
                    let name = |ms: u64| format!("Every {} s", ms as f32 / 1000.0);
                    let now = RichText::new(name(st.cfg.interval_ms)).color(p.muted);
                    let menu = egui::containers::menu::MenuButton::from_button(egui::Button::new(now).fill(egui::Color32::TRANSPARENT));
                    let r = menu.ui(ui, |ui| {
                        for ms in [500, 1000, 2000] {
                            if ui.selectable_label(st.cfg.interval_ms == ms, name(ms)).clicked() {
                                st.cfg.interval_ms = ms;
                                st.engine.set_interval(ms);
                            }
                        }
                    });
                    r.0.on_hover_text("How often the numbers change");
                }
                let table = procs::table_index(st.page);
                if room > if table.is_some() { 660.0 } else { 520.0 } {
                    summary(ui, &p, &st.snap, table.is_none_or(|t| t == 2) && st.page != Page::Performance);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match st.page {
                    Page::Services => lists::service_actions(ui, &p, st),
                    Page::Startup => lists::startup_count(ui, &p, st),
                    _ => {
                        if let Some(t) = table {
                            procs::actions(ui, &p, st, t);
                        }
                    }
                });
            });
        });
        let rect = r.response.rect;
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.border));
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let (p, st) = (self.pal, &mut *self.st);
        let Some(mut dialog) = st.dialog.take() else { return };
        let mut keep = true;
        // It grows the last few percent into place while the page behind it dims.
        let come = motion::appear(ui.ctx(), egui::Id::unique("dialog opens"), 0.2);
        let middle = ui.ctx().content_rect().center().to_vec2();
        let grow = TSTransform::from_translation(middle) * TSTransform::from_scaling(0.95 + 0.05 * come) * TSTransform::from_translation(-middle);
        let frame = egui::Frame::new().fill(p.float).stroke(p.rim()).corner_radius(14).shadow(p.shadow(16)).inner_margin(EDGE);
        let dim = egui::Color32::from_black_alpha((come * if p.dark { 130.0 } else { 70.0 }) as u8);
        let modal = egui::Modal::new(egui::Id::unique("dialog")).frame(egui::Frame::NONE).backdrop_color(dim);
        let r = modal.show(ui.ctx(), |ui| _ = ui.with_visual_transform(grow, |ui| frame.show(ui, |ui| {
            let room = ui.ctx().content_rect().width() - 4.0 * EDGE;
            ui.set_width(if matches!(dialog, Dialog::Licences) { licences::WIDTH.min(room) } else { 380.0 });
            let title = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).font(strong(16.0)).color(p.text));
            };
            let buttons = |ui: &mut Ui, ok: &str, enabled: bool| {
                let mut picked = None;
                ui.add_space(PAD);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = ui.add_enabled_ui(enabled, |ui| widgets::main_button(ui, &p, ok)).inner;
                    if b.clicked() || enabled && ui.input(|i| i.key_pressed(K::Enter)) {
                        picked = Some(true);
                    }
                    if widgets::button(ui, &p, "Cancel").clicked() {
                        picked = Some(false);
                    }
                });
                picked
            };
            match &mut dialog {
                Dialog::Confirm { title: t, body, button, actions } => {
                    title(ui, t);
                    ui.label(RichText::new(body.as_str()).color(p.muted));
                    if let Some(yes) = buttons(ui, button, true) {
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
                    if let Some(yes) = buttons(ui, "Continue", true) {
                        keep = false;
                        if yes {
                            for a in std::mem::take(actions) {
                                st.engine.act(a, true);
                            }
                        }
                    }
                }
                Dialog::Licences => {
                    title(ui, "Licences");
                    licences::show(ui, &p, 190.0);
                    ui.add_space(PAD);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        keep = !widgets::button(ui, &p, "Close").clicked();
                    });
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
                                if widgets::button(ui, &p, "All").clicked() {
                                    c.fill(true);
                                }
                                if widgets::button(ui, &p, "None").clicked() {
                                    c.fill(false);
                                }
                            });
                            let w = &mut ui.visuals_mut().widgets;
                            for state in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                                state.corner_radius = 4.into();
                            }
                            egui::Grid::new("cores").spacing(vec2(16.0, 4.0)).show(ui, |ui| {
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
                    if let Some(yes) = buttons(ui, "Apply", any) {
                        keep = false;
                        if let (true, Some(c)) = (yes, cores.take()) {
                            st.act(targets.drain(..).map(|t| Action::SetAffinity(t, c.clone())));
                        }
                    }
                }
            }
        })));
        if keep && !r.should_close() && st.dialog.is_none() {
            st.dialog = Some(dialog);
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        const IN: f32 = 0.22;
        const OUT: f32 = 0.16;
        let (p, calm, st) = (self.pal, self.desktop.calm(), &mut *self.st);
        let now = Instant::now();
        st.toasts.retain(|t| t.until.is_none_or(|end| end > now));
        if let Some(next) = st.toasts.iter().filter_map(|t| t.until).min() {
            // Sleeps until the next notice starts to leave.
            ctx.request_repaint_after((next - now).saturating_sub(Duration::from_secs_f32(OUT)));
        }
        let mut wanted = None;
        let area = egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground);
        area.anchor(egui::Align2::RIGHT_BOTTOM, vec2(-PAD, -56.0)).show(ctx, |ui| {
            for t in st.toasts.iter_mut().rev().take(4) {
                let (age, left) = ((now - t.born).as_secs_f32(), t.until.map_or(f32::MAX, |end| (end - now).as_secs_f32()));
                let (come, stay) = if calm { (1.0, 1.0) } else { (egui::emath::easing::cubic_out((age / IN).min(1.0)), (left / OUT).min(1.0)) };
                if come * stay < 1.0 {
                    ctx.request_repaint();
                }
                let rise = egui::emath::TSTransform::from_translation(vec2(0.0, 14.0 * (1.0 - come)));
                ui.with_visual_transform(rise, |ui| {
                    ui.multiply_opacity(come * stay);
                    let edge = if t.error { egui::Stroke::new(1.0, p.bad.gamma_multiply(0.7)) } else { p.rim() };
                    let frame = egui::Frame::new().fill(p.float).stroke(edge).corner_radius(10).shadow(p.shadow(8));
                    frame.inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(&t.text).color(p.text)).wrap());
                            if let Some((label, action)) = &t.offer
                                && widgets::button(ui, &p, label).clicked()
                            {
                                wanted = Some(action.clone());
                            }
                            if t.until.is_none() && widgets::icon_button(ui, &p, Icon::Close, "Close").clicked() {
                                t.until = Some(now + Duration::from_secs_f32(OUT));
                                ctx.request_repaint();
                            }
                        });
                    });
                });
            }
        });
        st.act(wanted);
    }

    fn close_requests(&mut self, ctx: &egui::Context) {
        let st = &mut *self.st;
        while let Ok(call) = st.calls.try_recv() {
            match call {
                Call::Show => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    // On Wayland a window can only ask to come to the front.
                    if native_wayland() && !ctx.input(|i| i.viewport().focused == Some(true)) {
                        ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
                    }
                }
                Call::Quit => {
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
        if self.st.cfg.updates && self.st.updates.due(Instant::now()) {
            self.st.engine.look_for_update();
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.desktop.follow(ctx, input);
        self.wheel.name(ctx, input);
    }

    fn ui(&mut self, ui: &mut Ui, window: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.style(&ctx, window);
        self.wheel.wake(&ctx);
        self.shortcuts(&ctx);
        self.st.thumbs.receive();
        if !self.st.paused {
            self.st.snap = self.st.engine.shared.snapshot();
        }
        self.tabs(ui);
        self.status(ui);
        let (p, st) = (self.pal, &mut *self.st);
        inspector::show(ui, &p, st);
        // Every page reaches the edges of the window.
        let frame = egui::Frame::new().fill(p.panel);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if st.snap.seq == 0 {
                ui.centered_and_justified(egui::Ui::spinner);
                return;
            }
            // Another page fades in instead of flashing up.
            ui.multiply_opacity(motion::appear(&ctx, egui::Id::unique(("page", st.page as u8)), 0.16));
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

/// Wayland does not let a program keep itself on top or bring itself to the front.
fn native_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn search(ui: &mut Ui, p: &Palette, st: &mut State, width: f32) {
    let id = egui::Id::unique("search");
    let focus = motion::blend(ui.ctx(), id.with("ring"), ui.memory(|m| m.has_focus(id)));
    let ring = egui::Stroke::new(2.0 * focus, p.accent.gamma_multiply(0.55 * focus));
    let r = egui::Frame::new().fill(p.raised).corner_radius(ROUND).inner_margin(Margin::symmetric(8, 0)).show(ui, |ui| {
        ui.allocate_ui_with_layout(vec2(width - 16.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(vec2(width - 16.0, 30.0));
            ui.spacing_mut().item_spacing.x = 6.0;
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Search, p.muted);
            let clear = if st.query.is_empty() { 0.0 } else { 30.0 };
            let edit = egui::TextEdit::singleline(&mut st.query)
                .id(id)
                .hint_text("Search (Ctrl+F)")
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .min_size(vec2(0.0, 28.0))
                .desired_width(ui.available_width() - clear);
            let r = ui.add(edit);
            if std::mem::take(&mut st.focus_search) {
                r.request_focus();
            }
            if !st.query.is_empty() && widgets::icon_button(ui, p, Icon::Close, "Clear").clicked() {
                st.query.clear();
            }
        });
    });
    ui.painter().rect_stroke(r.response.rect, ROUND, ring, egui::StrokeKind::Outside);
}

/// The computer in a few words. `load` is left out where the page already shows it larger.
fn summary(ui: &mut Ui, p: &Palette, s: &Snapshot, load: bool) {
    let gpu = s.gpus.iter().filter_map(|g| g.util).reduce(f32::max);
    let mut items = vec![(format!("{} processes", format::count(s.procs.len() as u64)), "0,000 processes")];
    if load {
        items.push((format!("CPU {:.0}%", s.cpu.usage), "CPU 100%"));
        items.push((format!("Memory {:.0}%", s.mem.percent()), "Memory 100%"));
        items.extend(gpu.map(|v| (format!("GPU {v:.0}%"), "GPU 100%")));
    }
    for (text, widest) in items {
        // Fixed widths, so the line does not jitter with every update.
        let width = widgets::text_width(ui, widest, egui::FontId::proportional(BODY));
        ui.add_space(INSET);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        widgets::text_in(ui, rect, egui::Align2::LEFT_CENTER, &text, BODY, p.muted);
    }
}
