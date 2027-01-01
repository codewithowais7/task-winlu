//! Application shell: the state behind the window, dialogs, notices and shortcuts.

mod export;
mod format;
mod frame;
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
use crate::platform::{self, SHORTCUT, Shortcut};
use crate::telemetry::engine::{Engine, Event, Job};
use crate::telemetry::model::*;
use crate::telemetry::update::Updates;
use crate::tray::{Call, Tray};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Align, Key as K, Layout, Margin, Modifiers, RichText, Ui, ViewportCommand, vec2};
use icons::Icon;
use egui::emath::TSTransform;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{EDGE, INSET, PAD, Palette, strong};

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Quit,
    Tray,
    /// Only to come back at once with a new window.
    Again,
}

enum Dialog {
    Confirm { title: String, body: String, button: String, actions: Vec<Action> },
    Admin(Vec<Action>),
    Affinity { targets: Vec<ProcRef>, cores: Option<Vec<bool>> },
    Licences,
    Columns,
}

/// Stands in the corner as long as the download runs.
const LOADING: &str = "Downloading the new version\u{2026}";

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
    /// Go to the search field, once in the frame that comes.
    want_search: bool,
    focus_search: bool,
    /// The names of the pages are open for a moment, in a window too narrow for them.
    peek: bool,
    /// The colour the user chose for the whole desktop.
    accent: Option<egui::Color32>,
    tables: [procs::Table; 3],
    perf: performance::Perf,
    lists: lists::Lists,
    thumbs: thumbs::Thumbs,
    live: totals::Live,
    inspector: inspector::Inspector,
    dialog: Option<Dialog>,
    toasts: Vec<Toast>,
    updates: Updates,
    /// `None` until the desktop has answered.
    shortcut: Option<Shortcut>,
    /// The new version, to start when this one has ended.
    pub restart: Option<std::path::PathBuf>,
    /// Of the window before this one: its size, and whether it filled the screen.
    pub size: Option<(egui::Vec2, bool)>,
}

impl State {
    pub fn new(engine: Engine, cfg: Config) -> Self {
        let (call, calls) = crossbeam_channel::unbounded();
        let mut s = Self {
            thumbs: thumbs::Thumbs::start(engine.shared.clone()),
            live: totals::Live::default(),
            page: frame::PAGES[cfg.page.min(frame::PAGES.len() - 1)].0,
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
            want_search: false,
            focus_search: false,
            peek: false,
            accent: None,
            tables: procs::tables(),
            perf: performance::Perf::default(),
            lists: lists::Lists::default(),
            inspector: inspector::Inspector::default(),
            dialog: None,
            toasts: Vec::new(),
            updates: Updates::default(),
            shortcut: None,
            restart: None,
            size: None,
        };
        s.sync_tray();
        s.engine.request(Job::Shortcut);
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
        self.toast_for(text, error, if error { 8 } else { 4 });
    }

    fn toast_for(&mut self, text: impl Into<String>, error: bool, seconds: u64) {
        let until = Some(Instant::now() + Duration::from_secs(seconds));
        self.toasts.push(Toast { text: text.into(), error, born: Instant::now(), until, offer: None });
    }

    /// Asks something. It stays until the user closes it.
    fn offer(&mut self, text: String, button: &'static str, action: Action) {
        self.toasts.push(Toast { text, error: false, born: Instant::now(), until: None, offer: Some((button, action)) });
    }

    /// The keys may be set up once: by itself where Task Winlu was installed, or else if the user
    /// agrees. After that they are the user's business.
    fn learn_shortcut(&mut self, now: Shortcut) {
        if !self.cfg.shortcut_known && !matches!(now, Shortcut::Unavailable(_)) {
            self.cfg.shortcut_known = true;
            if now != Shortcut::Off {
                // It is there already, or the keys have another use.
            } else if platform::installed() {
                self.act([Action::SetShortcut(true)]);
            } else {
                self.offer(format!("Open Task Winlu from anywhere with {SHORTCUT}?"), "Turn on", Action::SetShortcut(true));
            }
        }
        if now == Shortcut::On {
            // Somebody was faster in the settings.
            self.toasts.retain(|t| !matches!(t.offer, Some((_, Action::SetShortcut(true)))));
        }
        self.shortcut = Some(now);
    }

    fn get_update(&mut self) {
        if !std::mem::replace(&mut self.updates.loading, true) {
            self.toasts.push(Toast { text: LOADING.into(), error: false, born: Instant::now(), until: None, offer: None });
            self.act([Action::GetUpdate]);
        }
    }

    fn got_update(&mut self, result: Result<String, ActionError>) {
        self.updates.loading = false;
        self.toasts.retain(|t| t.text != LOADING);
        match result {
            // The page is open instead.
            Ok(file) if file.is_empty() => {}
            Ok(file) => {
                self.updates.ready = Some(file.clone().into());
                self.offer("The new version is ready.".into(), "Install and restart", Action::InstallUpdate(file.into()));
            }
            Err(e) => self.toast(format!("{}: {e}", Action::GetUpdate.describe()), true),
        }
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
                        self.offer(format!("Task Winlu {version} is available."), "Download", Action::GetUpdate);
                    }
                }
                Event::Shortcut(now) => self.learn_shortcut(now),
                Event::Done { action: Action::SetShortcut(on), result: Ok(_) } => {
                    let does = if on { "now opens Task Winlu. You can change this in the settings." } else { "no longer opens Task Winlu." };
                    self.toast_for(format!("{SHORTCUT} {does}"), false, 7);
                }
                Event::Done { action: Action::GetUpdate, result } => self.got_update(result),
                Event::Done { action: Action::InstallUpdate(_), result: Ok(program) } => {
                    self.restart = Some(program.into());
                    #[cfg(target_os = "windows")]
                    platform::stay_in_front();
                    self.call.send(Call::Quit).ok();
                    self.engine.shared.repaint();
                }
                Event::Done { action, result: Ok(note) } => {
                    #[cfg(target_os = "windows")]
                    if matches!(action, Action::SwitchTo(_)) {
                        continue;
                    }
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
    applied: Option<(Palette, u32, bool)>,
    on_top: bool,
    wheel: scroll::Wheel,
    desktop: theme::Desktop,
    born: Instant,
    /// What comes after this window is decided.
    leaving: bool,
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
        let needed = st.cfg.theme == crate::config::Theme::System || st.cfg.accent == 0;
        let desktop = theme::Desktop::new(&cc.egui_ctx, needed);
        let pal = Palette::pick(&st.cfg, true, desktop.accent());
        Self { st, pal, applied: None, on_top: false, wheel: scroll::Wheel::default(), desktop, born: Instant::now(), leaving: false }
    }

    fn style(&mut self, ctx: &egui::Context, window: &eframe::Frame) {
        let system_dark = ctx.system_theme() != Some(egui::Theme::Light);
        self.st.accent = self.desktop.accent();
        self.pal = Palette::pick(&self.st.cfg, system_dark, self.st.accent);
        let calm = self.desktop.calm();
        let now = (self.pal, self.st.cfg.zoom.to_bits(), calm);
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
            st.want_search = true;
        }
        // One layer at a time: an open menu takes the key for itself.
        if !egui::Popup::is_any_open(ctx) && press(Modifiers::NONE, K::Escape) {
            if st.dialog.is_some() {
                st.dialog = None;
            } else if std::mem::take(&mut st.peek) {
                ctx.memory_mut(|m| m.stop_text_input());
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
                st.page = frame::PAGES[i].0;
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

    fn dialogs(&mut self, ui: &mut Ui) {
        let (p, st) = (self.pal, &mut *self.st);
        let Some(mut dialog) = st.dialog.take() else { return };
        let mut keep = true;
        // It grows the last few percent into place while the page behind it dims.
        let come = motion::appear(ui.ctx(), egui::Id::unique("dialog opens"), 0.2);
        let middle = ui.ctx().content_rect().center().to_vec2();
        let grow = TSTransform::from_translation(middle) * TSTransform::from_scaling(0.95 + 0.05 * come) * TSTransform::from_translation(-middle);
        let frame = egui::Frame::new().fill(p.float).stroke(p.rim()).corner_radius(8).shadow(p.shadow(16)).inner_margin(20);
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
                Dialog::Columns => {
                    title(ui, "Columns of Details");
                    ui.label(RichText::new("Right-click the title of a column to move or hide it.").color(p.muted));
                    ui.add_space(INSET);
                    procs::columns(ui, &mut st.cfg.columns);
                    ui.add_space(PAD);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        keep = !widgets::main_button(ui, &p, "Done").clicked();
                        if widgets::button(ui, &p, "Show all").clicked() {
                            st.cfg.columns.clear();
                        }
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
        area.anchor(egui::Align2::RIGHT_BOTTOM, vec2(-EDGE, -EDGE)).show(ctx, |ui| {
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
                    let frame = egui::Frame::new().fill(p.float).stroke(edge).corner_radius(8).shadow(p.shadow(8));
                    frame.inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(&t.text).color(p.text)).wrap());
                            if let Some((label, action)) = &t.offer
                                && widgets::button(ui, &p, label).clicked()
                            {
                                wanted = Some(action.clone());
                            }
                            let close = t.until.is_none() && widgets::icon_button(ui, &p, Icon::Close, "Close").clicked();
                            // An offer that was accepted has done its work.
                            if close || wanted.is_some() && wanted.as_ref() == t.offer.as_ref().map(|o| &o.1) {
                                t.until = Some(now + Duration::from_secs_f32(OUT));
                                ctx.request_repaint();
                            }
                        });
                    });
                });
            }
        });
        match wanted {
            Some(Action::GetUpdate) => st.get_update(),
            #[cfg(target_os = "windows")]
            Some(a @ Action::ShareTemperature(_)) => st.engine.act(a, true),
            other => st.act(other),
        }
    }

    fn close_requests(&mut self, ctx: &egui::Context) {
        let st = &mut *self.st;
        while let Ok(call) = st.calls.try_recv() {
            match call {
                // On Wayland a window cannot come to the front by itself, but a new one opens there.
                Call::Show if native_wayland() => {
                    let (focused, full) = ctx.input(|i| (i.viewport().focused == Some(true), i.viewport().maximized == Some(true)));
                    // One that has just opened is already on its way.
                    if !focused && self.born.elapsed() > Duration::from_secs(1) {
                        st.size = Some((ctx.content_rect().size() * ctx.zoom_factor(), full));
                        st.exit = Exit::Again;
                        self.leaving = true;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                        return;
                    }
                }
                Call::Show => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                Call::Quit => {
                    st.exit = Exit::Quit;
                    self.leaving = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
        }
        let (closing, minimized) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized == Some(true)));
        st.engine.set_visible(!minimized);
        st.engine.set_cores(st.page == Page::Performance && st.perf.cores);
        if !self.leaving && st.tray.is_some() && (closing || minimized) {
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
        let (p, st) = (self.pal, &mut *self.st);
        frame::ground(ui.painter(), &p, ctx.content_rect());
        frame::pages(ui, &p, st);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            frame::sheet(ui, &p);
            frame::bar(ui, &p, st);
            inspector::show(ui, &p, st);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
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
        });
        #[cfg(target_os = "windows")]
        if st.page == Page::Performance && st.snap.cpu.temp_locked && !std::mem::replace(&mut st.cfg.temperature_known, true) {
            let text = "Show the CPU temperature? Windows asks for an administrator, only this once.";
            st.offer(text.into(), "Show", Action::ShareTemperature(true));
        }
        self.dialogs(ui);
        self.toasts(&ctx);
        let st = &mut *self.st;
        let page = frame::PAGES.iter().position(|x| x.0 == st.page).unwrap_or(0);
        if page != st.cfg.page && st.page == Page::Settings {
            // The user may have changed it in the settings of the desktop.
            st.engine.request(Job::Shortcut);
        }
        st.cfg.page = page;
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
