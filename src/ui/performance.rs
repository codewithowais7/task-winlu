//! Performance page: live graphs from one minute to a full day.

use super::export::{self, Named};
use super::format as f;
use super::theme::{EDGE, INSET, PAD, Palette, ROUND};
use super::widgets::Figure;
use super::{State, motion, scroll, widgets};
use crate::telemetry::history::{CULPRIT_RES, Metric, Point, Window};
use crate::telemetry::model::*;
use eframe::egui::{self, Align, Align2, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_plot::{FilledArea, GridInput, GridMark, Line, LineStyle, Plot, PlotPoint, PlotPoints, VLine};

pub struct Perf {
    panel: String,
    /// The user moved the time axis, so it no longer follows the clock.
    zoomed: bool,
    /// The page showed the single cores when it was drawn last.
    pub cores: bool,
}

impl Default for Perf {
    fn default() -> Self {
        Self { panel: "cpu".into(), zoomed: false, cores: false }
    }
}

/// What an axis measures: decides its labels and how its top is rounded.
#[derive(Clone, Copy)]
enum Scale {
    Percent,
    Bytes,
    Bits,
    Celsius,
    Watts,
}

impl Scale {
    fn show(self, v: f32) -> String {
        match self {
            Self::Percent => whole(v),
            Self::Bytes => f::rate(v),
            Self::Bits => f::bits(v),
            Self::Celsius => celsius(v),
            Self::Watts => watts(v),
        }
    }
    fn unit(self) -> &'static str {
        match self {
            Self::Percent => "%",
            Self::Bytes | Self::Bits => "bytes/s",
            Self::Celsius => "C",
            Self::Watts => "W",
        }
    }
}

struct Series {
    key: String,
    label: &'static str,
    dashed: bool,
}

struct Chart {
    title: &'static str,
    series: Vec<Series>,
    scale: Scale,
    blame: Option<Metric>,
}

struct Panel {
    id: String,
    title: String,
    subtitle: String,
    value: String,
    spark: String,
    spark_max: Option<f32>,
    charts: Vec<Chart>,
    /// What matters most, shown large.
    figures: Vec<Figure>,
    facts: Vec<(&'static str, String)>,
}

fn whole(v: f32) -> String {
    format!("{v:.0}%")
}
fn celsius(v: f32) -> String {
    format!("{v:.0} \u{b0}C")
}
fn watts(v: f32) -> String {
    format!("{v:.1} W")
}

fn figure(name: &'static str, value: String) -> Figure {
    (name, value, String::new())
}

/// How much of something there is, or only how much where the whole is not known.
fn share(name: &'static str, a: String, b: Option<String>) -> Figure {
    let (value, rest) = b.map_or((a.clone(), String::new()), |b| f::part_of(&a, &b));
    (name, value, rest)
}

fn one(title: &'static str, key: String) -> Chart {
    let series = vec![Series { key, label: title, dashed: false }];
    Chart { title, series, scale: Scale::Percent, blame: None }
}

fn panels(s: &Snapshot) -> Vec<Panel> {
    let mut out = vec![cpu(s), memory(s)];
    out.extend(s.disks.iter().map(disk));
    out.extend(s.nets.iter().map(net));
    out.extend(s.gpus.iter().map(gpu));
    out
}

fn cpu(s: &Snapshot) -> Panel {
    let c = &s.cpu;
    let mut charts = vec![Chart { blame: Some(Metric::Cpu), ..one("Utilization", "cpu".into()) }];
    if c.temp.is_some() {
        charts.push(Chart { scale: Scale::Celsius, ..one("Temperature", "cpu/temp".into()) });
    }
    let figures = vec![
        figure("Utilization", whole(c.usage)),
        figure("Speed", f::opt(c.mhz, f::ghz)),
        figure("Temperature", f::opt(c.temp, celsius)),
        figure("Processes", f::count(c.processes.into())),
        figure("Threads", f::count(c.threads.into())),
        figure(if cfg!(target_os = "linux") { "Open files" } else { "Handles" }, f::opt(c.handles, f::count)),
        figure("Up time", f::duration(c.uptime)),
    ];
    let mut facts = vec![
        ("Base speed", f::opt(c.base_mhz, f::ghz)),
        ("Sockets", f::opt(c.sockets, |v| v.to_string())),
        ("Cores", f::opt(c.physical, |v| v.to_string())),
        ("Logical processors", c.logical.to_string()),
        ("L1 cache", f::opt(c.l1, f::bytes)),
        ("L2 cache", f::opt(c.l2, f::bytes)),
        ("L3 cache", f::opt(c.l3, f::bytes)),
    ];
    if let Some([a, b, d]) = c.load {
        facts.push(("Load average", format!("{a:.2}  {b:.2}  {d:.2}")));
    }
    Panel {
        id: "cpu".into(),
        title: "CPU".into(),
        subtitle: c.model.replace("(R)", "").replace("(TM)", ""),
        value: match c.mhz {
            Some(m) => format!("{:.0}%  {}", c.usage, f::ghz(m)),
            None => whole(c.usage),
        },
        spark: "cpu".into(),
        spark_max: Some(100.0),
        charts,
        figures,
        facts,
    }
}

fn memory(s: &Snapshot) -> Panel {
    let m = &s.mem;
    let mut charts = vec![Chart { blame: Some(Metric::Mem), ..one("In use", "mem".into()) }];
    if m.swap_total > 0 {
        charts.push(one("Swap", "swap".into()));
    }
    let kind = [m.kind.clone(), m.form.clone()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let (used, of) = f::part_of(&f::bytes(m.used), &f::bytes(m.total));
    Panel {
        id: "mem".into(),
        title: "Memory".into(),
        subtitle: format!("{} {kind}", f::bytes(m.total)),
        value: format!("{used}{of}  {:.0}%", m.percent()),
        spark: "mem".into(),
        spark_max: Some(100.0),
        charts,
        figures: vec![
            figure("In use", f::bytes(m.used)),
            figure("Available", f::bytes(m.available)),
            figure("Cached", f::bytes(m.cached)),
            share("Committed", f::bytes(m.committed), Some(f::bytes(m.commit_limit))),
            share("Swap used", f::bytes(m.swap_used), Some(f::bytes(m.swap_total))),
        ],
        facts: vec![
            ("Speed", f::opt(m.speed_mts, |v| format!("{v} MT/s"))),
            ("Form factor", f::opt(m.form.clone(), |v| v)),
            ("Slots used", f::opt(m.slots, |(a, b)| format!("{a} of {b}"))),
        ],
    }
}

fn pair(title: &'static str, a: (String, &'static str), b: (String, &'static str), scale: Scale) -> Chart {
    let make = |(key, label), dashed| Series { key, label, dashed };
    Chart { title, series: vec![make(a, false), make(b, true)], scale, blame: None }
}

fn disk(d: &Disk) -> Panel {
    let key = |k: &str| format!("disk/{}/{k}", d.id);
    let throughput = pair("Throughput", (key("read"), "Read"), (key("write"), "Write"), Scale::Bytes);
    let figures = vec![
        figure("Active time", whole(d.active)),
        figure("Average response", f::opt(d.latency_ms, |v| format!("{v:.2} ms"))),
        figure("Read", f::rate(d.read)),
        figure("Write", f::rate(d.write)),
        figure("Transfers", format!("{:.0} /s", d.iops)),
    ];
    let mut facts = vec![
        ("Capacity", f::bytes(d.size)),
        ("Type", f::opt(d.kind, Into::into)),
    ];
    facts.extend(d.volumes.iter().map(|v| ("Volume", format!("{}  {} / {}", v.mount, f::bytes(v.used), f::bytes(v.total)))));
    Panel {
        id: format!("disk/{}", d.id),
        title: format!("Disk {}", d.id),
        subtitle: d.model.clone(),
        value: format!("{:.0}%  {}", d.active, f::opt(d.kind, Into::into)),
        spark: key("active"),
        spark_max: Some(100.0),
        charts: vec![one("Active time", key("active")), Chart { blame: Some(Metric::Disk), ..throughput }],
        figures,
        facts,
    }
}

fn net(n: &Net) -> Panel {
    let key = |k: &str| format!("net/{}/{k}", n.id);
    let (down, up) = f::both_bits(n.rx, n.tx);
    Panel {
        id: format!("net/{}", n.id),
        title: n.kind.into(),
        subtitle: n.name.clone(),
        value: if n.up { format!("\u{2193} {down}  \u{2191} {up}") } else { "Not connected".into() },
        spark: key("rx"),
        spark_max: None,
        charts: vec![pair("Throughput", (key("rx"), "Receive"), (key("tx"), "Send"), Scale::Bits)],
        figures: vec![
            figure("Receive", f::bits(n.rx)),
            figure("Send", f::bits(n.tx)),
            figure("Received in total", f::bytes(n.rx_total)),
            figure("Sent in total", f::bytes(n.tx_total)),
        ],
        facts: vec![
            ("Link speed", f::opt(n.link_mbps, |v| format!("{v} Mbps"))),
            ("Type", n.kind.into()),
            ("IPv4", if n.ipv4.is_empty() { f::NONE.into() } else { n.ipv4.join(", ") }),
            ("IPv6", if n.ipv6.is_empty() { f::NONE.into() } else { n.ipv6.join(", ") }),
            ("MAC address", f::opt(n.mac.clone(), |v| v)),
        ],
    }
}

fn gpu(g: &Gpu) -> Panel {
    let key = |k: &str| format!("gpu/{}/{k}", g.id);
    let mut charts = Vec::new();
    if g.util.is_some() || g.asleep {
        charts.push(one("Utilization", key("util")));
    }
    charts.extend(g.engines.iter().map(|(name, _)| one(name, key(name))));
    if g.vram_total.is_some() {
        charts.push(one("Video memory", key("vram")));
    }
    if g.shared_total.is_some() {
        charts.push(one("Shared memory", key("shared")));
    }
    if g.temp.is_some() {
        charts.push(Chart { scale: Scale::Celsius, ..one("Temperature", key("temp")) });
    }
    if g.power_w.is_some() {
        charts.push(Chart { scale: Scale::Watts, ..one("Power", key("power")) });
    }
    let mut figures = vec![
        figure("Utilization", f::opt(g.util, whole)),
        figure("Temperature", f::opt(g.temp, celsius)),
        share("Video memory", f::opt(g.vram_used, f::bytes), g.vram_total.map(f::bytes)),
    ];
    if let Some(total) = g.shared_total {
        let both = |a: Option<u64>, b: u64| a.unwrap_or(0) + b;
        let used = g.shared_used.unwrap_or(0);
        figures.push(share("Shared memory", f::bytes(used), Some(f::bytes(total))));
        figures.push(share("Both together", f::bytes(both(g.vram_used, used)), Some(f::bytes(both(g.vram_total, total)))));
    }
    figures.push(share("Power", f::opt(g.power_w, watts), g.power_limit_w.map(watts)));
    let mut facts = vec![
        ("Fan", f::opt(g.fan, whole)),
        ("Core clock", f::opt(g.core_mhz, |v| format!("{v} MHz"))),
        ("Memory clock", f::opt(g.mem_mhz, |v| format!("{v} MHz"))),
        ("Driver", f::opt(g.driver.clone(), |v| v)),
    ];
    facts.extend(g.facts.iter().cloned());
    Panel {
        id: format!("gpu/{}", g.id),
        title: "GPU".into(),
        subtitle: g.name.clone(),
        value: match (g.asleep, g.util) {
            (true, _) => "Asleep".into(),
            (_, Some(u)) => format!("{u:.0}%  {}", g.temp.map(celsius).unwrap_or_default()),
            _ => f::opt(g.core_mhz, |v| format!("{v} MHz")),
        },
        spark: key("util"),
        spark_max: Some(100.0),
        charts,
        figures,
        facts,
    }
}

/// Smallest pleasant axis top above `v`: 1, 2 or 5 times a power of the unit.
fn ceiling(v: f32, base: f32, floor: f32) -> f32 {
    let v = v.max(floor);
    let mut unit = floor;
    while unit * base <= v {
        unit *= base;
    }
    let mut step = unit;
    for k in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0] {
        step = unit * k;
        if step >= v {
            break;
        }
    }
    step.max(v)
}

fn axis_top(c: &Chart, data: &[Vec<Point>]) -> f32 {
    let top = data.iter().flatten().map(|p| p.max).filter(|v| !v.is_nan()).fold(0.0, f32::max);
    match c.scale {
        Scale::Percent => 100.0,
        Scale::Bits => ceiling(top * 1.05, 1000.0, 12_500.0),
        Scale::Bytes => ceiling(top * 1.05, 1024.0, 102_400.0),
        // Steps of 20, so that the lines in between are round as well.
        Scale::Celsius => (top / 20.0).ceil().max(5.0) * 20.0,
        Scale::Watts => ceiling(top * 1.05, 10.0, 10.0),
    }
}

/// Height of every chart but the first.
const SMALL: f32 = 90.0;
/// What a chart needs besides its height: its name and the edge of its card.
const AROUND: f32 = 40.0;
/// Height of the card with the bar of what fills the memory.
const COMPOSITION: f32 = 60.0;

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State) {
    let snap = st.snap.clone();
    let list = panels(&snap);
    let at = list.iter().position(|x| x.id == st.perf.panel).unwrap_or(0);
    let r = egui::Panel::left("devices").default_size(232.0).min_size(200.0).max_size(360.0).show_separator_line(false).frame(egui::Frame::NONE).show(ui, |ui| {
        let out = egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(INSET - 2.0);
            for (i, x) in list.iter().enumerate() {
                if device(ui, p, st, x, i == at, snap.time) {
                    st.perf = Perf { panel: x.id.clone(), ..Perf::default() };
                }
            }
            ui.add_space(INSET - 2.0);
        });
        scroll::hold(ui, &out);
    });
    let side = r.response.rect;
    ui.painter().vline(side.right() - 0.5, side.y_range(), Stroke::new(1.0, p.border));
    let frame = egui::Frame::new().inner_margin(egui::Margin { top: 12, ..egui::Margin::ZERO });
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        let panel = &list[at];
        st.perf.cores = panel.id == "cpu" && st.cfg.per_core;
        widgets::between(ui, |ui| head(ui, p, st, panel));
        let area = egui::ScrollArea::vertical().auto_shrink(false);
        let out = area.show(ui, |ui| {
            let view = ui.available_height();
            widgets::between(ui, |ui| {
                // Everything here lies on cards with the same space between them.
                ui.spacing_mut().item_spacing = vec2(INSET, INSET);
                ui.add_space(2.0);
                let rest = panel.charts.get(1..).unwrap_or_default();
                let per_row = if ui.available_width() > 380.0 { 2 } else { 1 };
                // The first chart takes what the rest of the page leaves, so that all of it is in view.
                let mut below = widgets::figures_height(ui, &panel.figures) + widgets::table_height(ui, &panel.facts);
                below += rest.len().div_ceil(per_row) as f32 * (SMALL + AROUND + INSET);
                below += if panel.id == "mem" { COMPOSITION + INSET } else { 0.0 };
                let main = view - below - 3.0 * INSET - EDGE;
                if st.perf.cores {
                    cores(ui, p, st, &snap, main);
                } else if let Some(c) = panel.charts.first() {
                    chart(ui, p, st, c, snap.time, (main - AROUND).clamp(160.0, 620.0));
                } else {
                    let text = "This driver does not report utilization. The values below are everything it exposes.";
                    ui.label(RichText::new(text).color(p.muted));
                }
                if panel.id == "mem" {
                    composition(ui, p, &snap.mem);
                }
                for pair in rest.chunks(per_row) {
                    ui.columns(pair.len(), |cols| {
                        for (ui, c) in cols.iter_mut().zip(pair) {
                            chart(ui, p, st, c, snap.time, SMALL);
                        }
                    });
                }
                widgets::figures(ui, p, &panel.figures);
                widgets::table(ui, p, &panel.facts);
                ui.add_space(INSET);
            });
        });
        scroll::hold(ui, &out);
    });
}

fn device(ui: &mut Ui, p: &Palette, st: &State, x: &Panel, on: bool, now: f64) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 70.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{} {}", x.title, x.subtitle)));
    if !ui.is_rect_visible(rect) {
        return r.clicked();
    }
    let back = rect.shrink2(vec2(INSET, 0.0));
    let (hot, _) = widgets::touch(ui, &r);
    let lit = motion::blend(ui.ctx(), r.id.with("lit"), on);
    ui.painter().rect_filled(back, ROUND, p.raised.gamma_multiply((0.8 * hot).max(1.3 * lit)));
    let graph = egui::Rect::from_min_size(back.min + vec2(INSET, 14.0), vec2(62.0, 42.0));
    let pts = st.engine.shared.history.read().map(|h| h.window(&x.spark, Window::S60, now)).unwrap_or_default();
    let peak = pts.iter().map(|q| q.max).filter(|v| !v.is_nan()).fold(12_500.0, f32::max);
    widgets::sparkline(ui, p, graph, &pts, x.spark_max.unwrap_or(peak * 1.1));
    let text = egui::Rect::from_min_max(pos2(graph.right() + 10.0, back.top() + 9.0), back.max - vec2(INSET, 9.0));
    widgets::text_in(ui, text, Align2::LEFT_TOP, &x.title, 14.5, p.text);
    widgets::text_in(ui, text.translate(vec2(0.0, 1.5)), Align2::LEFT_CENTER, &x.subtitle, 11.5, p.muted);
    widgets::text_in(ui, text, Align2::LEFT_BOTTOM, &x.value, 12.0, p.muted);
    widgets::focus_ring(ui, p, &r, back, ROUND);
    r.clicked()
}

/// Saves what the page shows now.
pub fn save(st: &mut State, csv: bool) {
    let (list, now) = (panels(&st.snap), st.snap.time);
    let Some(panel) = list.iter().find(|x| x.id == st.perf.panel).or(list.first()) else { return };
    let named: Vec<Named> = match st.engine.shared.history.read() {
        Ok(h) => {
            let take = |(c, s): (&Chart, &Series)| {
                let points = h.window(&s.key, st.cfg.window, now);
                Named { name: s.label.into(), unit: c.scale.unit(), points }
            };
            panel.charts.iter().flat_map(|c| c.series.iter().map(move |s| (c, s))).map(take).collect()
        }
        Err(_) => Vec::new(),
    };
    let saved = export::series(&panel.id, st.cfg.window.label(), &named, csv);
    export::report(st, saved);
}

fn head(ui: &mut Ui, p: &Palette, st: &mut State, panel: &Panel) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(&panel.title).heading().color(p.text));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(&panel.subtitle).size(14.5).color(p.text)).truncate());
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = PAD;
        let windows = Window::ALL.map(|w| (w, w.label()));
        if widgets::choice(ui, p, &mut st.cfg.window, &windows) {
            st.perf.zoomed = false;
        }
        if panel.id == "cpu" {
            widgets::choice(ui, p, &mut st.cfg.per_core, &[(false, "Overall"), (true, "Per core")]);
        }
        if st.perf.zoomed && widgets::button(ui, p, "Reset zoom").clicked() {
            st.perf.zoomed = false;
        }
    });
    ui.add_space(2.0);
}

/// Every logical processor on a card of its own. Together they fill `room` if they can.
fn cores(ui: &mut Ui, p: &Palette, st: &State, s: &Snapshot, room: f32) {
    let c = &s.cpu;
    let cols = widgets::even_cols(c.cores.len(), ((ui.available_width() + INSET) / (112.0 + INSET)) as usize);
    let rows = c.cores.len().div_ceil(cols).max(1) as f32;
    let height = ((room + INSET) / rows - INSET).clamp(78.0, 128.0);
    let size = vec2((ui.available_width() - INSET * (cols - 1) as f32) / cols as f32, height.floor());
    let Ok(h) = st.engine.shared.history.read() else { return };
    for row in (0..c.cores.len()).collect::<Vec<_>>().chunks(cols) {
        ui.horizontal(|ui| {
            for &i in row {
                let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let temp = c.temps.get(i).copied().flatten().map(celsius);
                let name = format!("CPU {i}");
                widgets::card_at(ui, p, rect);
                let pts = h.window(&format!("cpu/{i}"), st.cfg.window, s.time);
                let text = rect.shrink2(vec2(10.0, 8.0));
                widgets::trace(ui, p, text.with_min_y(text.top() + 40.0), &pts, 100.0);
                widgets::text_in(ui, text, Align2::LEFT_TOP, &name, 12.0, p.muted);
                widgets::text_in(ui, text.translate(vec2(0.0, 15.0)), Align2::LEFT_TOP, &whole(c.cores[i]), 17.0, p.text);
                if let Some(t) = &temp {
                    widgets::text_in(ui, text, Align2::RIGHT_TOP, t, 12.0, p.text);
                }
                let peak = pts.iter().map(|q| q.max).filter(|v| !v.is_nan()).fold(0.0, f32::max);
                let mut note = format!("{name}: {} now, {} at most", f::pct(c.cores[i]), f::pct(peak));
                if let Some(t) = &temp {
                    note += &format!("\nIts core is at {t}");
                }
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, note.clone()));
                r.on_hover_text_at_pointer(note);
            }
        });
    }
}

fn composition(ui: &mut Ui, p: &Palette, m: &Mem) {
    let cached = m.cached.min(m.available);
    let parts = [
        ("In use", m.used, p.accent),
        ("Cache, freed on demand", cached, p.accent.gamma_multiply(0.35)),
        ("Free", m.available - cached, p.raised),
    ];
    widgets::card(ui, egui::Margin::same(PAD as i8), p, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().interact_size.y = 16.0;
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
        let mut x = bar.left();
        for (i, (name, v, color)) in parts.into_iter().enumerate() {
            let w = bar.width() * (v as f64 / m.total.max(1) as f64) as f32;
            let r = egui::Rect::from_min_size(pos2(x, bar.top()), vec2((w - 2.0).max(0.0), bar.height()));
            let (first, last) = (if i == 0 { 4 } else { 1 }, if i == 2 { 4 } else { 1 });
            ui.painter().rect_filled(r, egui::CornerRadius { nw: first, sw: first, ne: last, se: last }, color);
            ui.interact(r, ui.scope_id().with(name), Sense::hover()).on_hover_text(format!("{name}: {}", f::bytes(v)));
            x += w;
        }
        ui.horizontal_wrapped(|ui| {
            for (name, v, color) in parts {
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, color);
                ui.label(RichText::new(format!("{name}  {}", f::bytes(v))).small().color(p.muted));
                ui.add_space(8.0);
            }
        });
    });
}

/// Marks at round clock times, at most `most` of them.
fn time_grid(g: GridInput, most: f64) -> Vec<GridMark> {
    let span = g.bounds.1 - g.bounds.0;
    let steps = [5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 14400, 21600].map(f64::from);
    let step = steps.into_iter().find(|s| span / s <= most).unwrap_or(43200.0);
    // Round in local time: with +5:30 an even hour is not a multiple of an hour in UTC.
    let shift = f::utc_offset(g.bounds.1);
    let first = ((g.bounds.0 + shift) / step).ceil() as i64;
    let last = ((g.bounds.1 + shift) / step).floor() as i64;
    (first..=last).map(|i| GridMark { value: i as f64 * step - shift, step_size: step }).collect()
}

fn chart(ui: &mut Ui, p: &Palette, st: &mut State, c: &Chart, now: f64, height: f32) {
    let w = st.cfg.window;
    let data: Vec<Vec<Point>> = match st.engine.shared.history.read() {
        Ok(h) => c.series.iter().map(|s| h.window(&s.key, w, now)).collect(),
        Err(_) => return,
    };
    let top = axis_top(c, &data);
    let end = (now / w.resolution()).floor() * w.resolution();
    let begin = end - w.seconds() + w.resolution();
    let margin = egui::Margin { left: PAD as i8, right: PAD as i8, top: 9, bottom: 6 };
    ui.push_id((c.title, &c.series[0].key), |ui| {
        widgets::card(ui, margin, p, |ui| {
            ui.spacing_mut().item_spacing.y = 9.0;
            ui.spacing_mut().interact_size.y = 16.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(c.title).size(12.5).color(p.text));
                if c.series.len() > 1 {
                    ui.add_space(8.0);
                    for s in &c.series {
                        legend(ui, p, s);
                    }
                }
            });
            let most = f64::from(ui.available_width() - 60.0) / 95.0;
            // Half of a label, as a part of the whole width.
            let side = 32.0 / f64::from(ui.available_width() - 60.0).max(100.0);
            let (scale, zoomed) = (c.scale, st.perf.zoomed);
            ui.visuals_mut().override_text_color = Some(p.muted);
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(12.0));
            let plot = Plot::new("plot")
                .height(height)
                .show_background(false)
                .set_margin_fraction(egui::Vec2::ZERO)
                .show_crosshair(false)
                .label_formatter(|_| None)
                .allow_zoom(false)
                .allow_scroll(false)
                .allow_boxed_zoom(false)
                .allow_double_click_reset(false)
                .allow_axis_zoom_drag(false)
                .allow_drag([true, false])
                .grid_color(p.accent.gamma_multiply(0.14))
                .grid_fade(0.0)
                .x_grid_spacer(move |g| time_grid(g, most))
                .y_grid_spacer(move |_| {
                    let lines = if height < 150.0 { 2 } else { 4 };
                    let step = f64::from(top) / f64::from(lines);
                    (0..=lines).map(|i| GridMark { value: step * f64::from(i), step_size: step }).collect()
                })
                .x_axis_formatter(|m, range| {
                    // A label at the very edge would run into the other axis.
                    let edge = (range.end() - range.start()) * side;
                    if m.value < range.start() + edge || m.value > range.end() - edge {
                        return String::new();
                    }
                    let t = f::clock(m.value);
                    if m.step_size < 60.0 { t } else { t[..5].to_owned() }
                })
                .y_axis_formatter(move |m, _| scale.show(m.value as f32))
                .y_axis_min_width(48.0);
            // Lies below the lines, but only the plot knows where it goes.
            let area = ui.painter().add(egui::Shape::Noop);
            let r = plot.show(ui, |plot| {
                if !zoomed {
                    plot.set_plot_bounds_x(begin..=end);
                }
                // A little headroom, so a line at the very top is not cut in half.
                plot.set_plot_bounds_y(0.0..=f64::from(top) * 1.02);
                if plot.response().hovered() {
                    // Ctrl + wheel or a pinch; the plain wheel scrolls the page.
                    let factor = plot.ctx().input(|i| i.zoom_delta());
                    if factor != 1.0 {
                        plot.zoom_bounds_around_hovered(vec2(factor, 1.0));
                    }
                }
                for (i, (s, pts)) in c.series.iter().zip(&data).enumerate() {
                    draw(plot, p, s, pts, i, w.resolution() > 1.0);
                }
                if let Some(at) = plot.pointer_coordinate().filter(|_| plot.response().hovered()) {
                    let t = nearest(&data[0], at.x).map_or(at.x, |i| data[0][i].t);
                    plot.vline(VLine::new("cursor", t).stroke(Stroke::new(1.0, p.muted)));
                }
            });
            let frame = *r.transform.frame();
            let place = |q: &Point| r.transform.position_from_point(&PlotPoint::new(q.t, q.avg));
            let below = c.series.iter().zip(&data).filter(|x| !x.0.dashed);
            let shapes = below.flat_map(|(_, pts)| pts.split(|q| q.avg.is_nan())).map(|run| {
                widgets::below(&run.iter().map(place).collect::<Vec<_>>(), frame.y_range(), p.accent)
            });
            ui.painter().with_clip_rect(frame.intersect(ui.clip_rect())).set(area, egui::Shape::Vec(shapes.collect()));
            // The same thin frame as around the small graphs.
            ui.painter().rect_stroke(frame, 4.0, Stroke::new(1.0, p.accent.gamma_multiply(0.28)), StrokeKind::Inside);
            let resp = r.response;
            let pinched = resp.hovered() && ui.input(|i| i.zoom_delta()) != 1.0;
            if resp.dragged() || pinched {
                st.perf.zoomed = true;
            }
            if resp.double_clicked() {
                st.perf.zoomed = false;
            }
            let hover = resp.hover_pos().map(|pos| r.transform.value_from_position(pos).x);
            if let Some(i) = hover.and_then(|x| nearest(&data[0], x)) {
                resp.on_hover_ui_at_pointer(|ui| tooltip(ui, p, st, c, &data, i, w));
            }
        });
    });
}

fn nearest(pts: &[Point], x: f64) -> Option<usize> {
    let (first, last) = (pts.first()?, pts.last()?);
    if pts.len() < 2 || x < first.t - 1.0 || x > last.t + 1.0 {
        return None;
    }
    let step = (last.t - first.t) / (pts.len() - 1) as f64;
    Some((((x - first.t) / step).round().max(0.0) as usize).min(pts.len() - 1))
}

fn legend(ui: &mut Ui, p: &Palette, s: &Series) {
    let (r, _) = ui.allocate_exact_size(vec2(18.0, 10.0), Sense::hover());
    let ends = [r.left_center(), r.right_center()];
    let stroke = Stroke::new(1.6, p.accent);
    if s.dashed {
        ui.painter().extend(egui::Shape::dashed_line(&ends, stroke, 4.0, 3.0));
    } else {
        ui.painter().line_segment(ends, stroke);
    }
    ui.label(RichText::new(s.label).small().color(p.muted));
}

/// Draws each unbroken stretch on its own, so gaps in the recording stay gaps.
fn draw<'a>(plot: &mut egui_plot::PlotUi<'a>, p: &Palette, s: &Series, pts: &[Point], n: usize, band: bool) {
    for (k, run) in pts.split(|q| q.avg.is_nan()).enumerate().filter(|r| !r.1.is_empty()) {
        let line = |v: fn(&Point) -> f32| run.iter().map(|q| PlotPoint::new(q.t, v(q))).collect::<Vec<_>>();
        if !s.dashed && band && run.len() > 1 {
            // Lowest to highest value inside each bucket.
            let col = |v: fn(&Point) -> f32| run.iter().map(|q| f64::from(v(q))).collect::<Vec<_>>();
            let xs: Vec<f64> = run.iter().map(|q| q.t).collect();
            let range = FilledArea::new(format!("range {n} {k}"), &xs, &col(|q| q.min), &col(|q| q.max));
            plot.add(range.fill_color(p.accent.gamma_multiply(0.28)).allow_hover(false));
        }
        let style = if s.dashed { LineStyle::Dashed { length: 6.0 } } else { LineStyle::Solid };
        let line = Line::new(format!("line {n} {k}"), PlotPoints::Owned(line(|q| q.avg)));
        plot.line(line.color(p.accent).width(1.5).style(style).allow_hover(false));
    }
}

fn tooltip(ui: &mut Ui, p: &Palette, st: &State, c: &Chart, data: &[Vec<Point>], i: usize, w: Window) {
    let t = data[0][i].t;
    let when = if w.seconds() > 43_200.0 { f::stamp(t) } else { f::clock(t) };
    ui.label(RichText::new(when).small().color(p.muted));
    for (s, pts) in c.series.iter().zip(data) {
        let q = pts[i];
        if q.avg.is_nan() {
            ui.label(RichText::new("Not recorded").color(p.muted));
            return;
        }
        let mut text = format!("{}  {}", s.label, c.scale.show(q.avg));
        if w.resolution() > 1.0 {
            text += &format!("   ({} to {})", c.scale.show(q.min), c.scale.show(q.max));
        }
        ui.label(RichText::new(text).color(p.text));
    }
    let Some(metric) = c.blame else { return };
    let top = st.engine.shared.history.read().map(|h| h.culprits.during(metric, t, w.resolution())).unwrap_or_default();
    if !top.is_empty() {
        busiest(ui, p, metric, &top, w.resolution().max(CULPRIT_RES));
    }
}

/// The busiest programs in the `span` seconds around the mouse. It hides as little of the chart as it can.
fn busiest(ui: &mut Ui, p: &Palette, metric: Metric, top: &[(Str, f32)], span: f64) {
    ui.set_max_width(ui.min_rect().width().max(240.0));
    ui.separator();
    ui.label(RichText::new(format!("Busiest programs in these {span} seconds")).small().color(p.muted));
    for (name, v) in top {
        let v = match metric {
            Metric::Cpu => f::pct(*v),
            Metric::Mem => f::bytes(*v as u64),
            Metric::Disk => f::rate(*v),
        };
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(v).color(p.muted));
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(&**name).color(p.text)).truncate());
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_tops_are_round_and_never_below_the_data() {
        assert_eq!(ceiling(0.0, 1000.0, 12_500.0), 12_500.0);
        assert_eq!(ceiling(30_000.0, 1000.0, 12_500.0), 62_500.0);
        for v in [1.0, 9e4, 3.3e6, 7.7e8, 4e10] {
            let c = ceiling(v, 1024.0, 102_400.0);
            assert!(c >= v && c <= v.max(102_400.0) * 2.6, "{v} -> {c}");
        }
    }

    #[test]
    fn time_marks_are_round_local_times() {
        let now = 1_790_000_000.0;
        let marks = time_grid(GridInput { bounds: (now - 86400.0, now), base_step_size: 1.0 }, 7.0);
        assert!((3..=8).contains(&marks.len()));
        for m in marks {
            assert!(f::clock(m.value).ends_with(":00:00"), "{}", f::clock(m.value));
        }
    }

    #[test]
    fn a_unit_stands_only_once_in_the_narrow_list() {
        let mem = Mem { total: 16 << 30, used: 8 << 30, ..Mem::default() };
        assert_eq!(memory(&Snapshot { mem, ..Snapshot::default() }).value, "8.0 / 16.0 GB  50%");
        // In kilobits per second.
        let value = |rx: f32, tx: f32| net(&Net { up: true, rx: rx * 125.0, tx: tx * 125.0, ..Net::default() }).value;
        assert_eq!(value(175.0, 259.0), "\u{2193} 175  \u{2191} 259 Kbps");
        assert_eq!(value(250e3, 500.0), "\u{2193} 250  \u{2191} 0.5 Mbps", "the unit of the faster one");
        assert_eq!(value(0.0, 0.0), "\u{2193} 0  \u{2191} 0 Kbps");
    }

    #[test]
    fn the_busiest_programs_take_little_room() {
        let p = Palette::pick(&crate::config::Config::default(), true, None);
        let long = "a program with a name that is much too long for a small note next to the mouse";
        let top = [(Str::from("Terminal"), 25.0), (Str::from(long), 3.0)];
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0));
        let mut note = egui::Rect::NOTHING;
        let out = egui::Context::default().run_ui(egui::RawInput { screen_rect: Some(area), ..Default::default() }, |ui| {
            ui.set_max_width(500.0);
            note = ui.scope(|ui| busiest(ui, &p, Metric::Cpu, &top, 10.0)).response.rect;
        });
        let text = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
            _ => None,
        };
        let texts: Vec<_> = out.shapes.iter().filter_map(text).collect();
        out.drop_without_applying_deltas();
        let place = |t: &str| texts.iter().find(|x| x.0 == t).unwrap_or_else(|| panic!("no {t:?} in {texts:?}")).1;
        assert!(note.width() < 300.0, "{} wide", note.width());
        assert!(place(long).right() < place("3.0%").left(), "the name runs into its number");
        assert!(note.contains_rect(place("25.0%")) && note.contains_rect(place("3.0%")), "{note} {texts:?}");
        assert!(texts.iter().any(|t| t.0.contains("10 seconds")), "says which time it is about: {texts:?}");
    }

    #[test]
    fn hover_picks_the_nearest_bucket() {
        let pts: Vec<Point> = (0..5).map(|i| Point { t: f64::from(i) * 2.0, min: 0.0, avg: 0.0, max: 0.0 }).collect();
        assert_eq!(nearest(&pts, 5.2), Some(3));
        assert_eq!(nearest(&pts, 50.0), None);
        assert_eq!(nearest(&[], 1.0), None);
    }
}
