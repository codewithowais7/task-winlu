//! Performance page: live graphs from one minute to a full day.

use super::export::{self, Named};
use super::format as f;
use super::theme::{BODY, EDGE, INSET, PAD, Palette, ROUND, strong};
use super::{State, scroll, widgets};
use crate::telemetry::history::{CULPRIT_RES, Metric, Point, Window};
use crate::telemetry::model::*;
use eframe::egui::{self, Align, Align2, Color32, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_plot::{FilledArea, GridInput, GridMark, Line, LineStyle, Plot, PlotPoint, PlotPoints, VLine};
use std::sync::Arc;

pub struct Perf {
    panel: String,
    /// The user moved the time axis, so it no longer follows the clock.
    zoomed: bool,
}

impl Default for Perf {
    fn default() -> Self {
        Self { panel: "cpu".into(), zoomed: false }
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
    /// Whether the scale has a known full load, which is what the colours stand for.
    fn has_limit(self) -> bool {
        matches!(self, Self::Percent | Self::Celsius)
    }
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
    let mut facts = vec![
        ("Utilization", f::pct(c.usage)),
        ("Speed", f::opt(c.mhz, f::ghz)),
        ("Base speed", f::opt(c.base_mhz, f::ghz)),
        ("Temperature", f::opt(c.temp, celsius)),
        ("Processes", f::count(c.processes.into())),
        ("Threads", f::count(c.threads.into())),
        (if cfg!(target_os = "linux") { "Open files" } else { "Handles" }, f::opt(c.handles, f::count)),
        ("Up time", f::duration(c.uptime)),
        ("Sockets", f::opt(c.sockets, |v| v.to_string())),
        ("Cores", f::opt(c.physical, |v| v.to_string())),
        ("Logical processors", c.logical.to_string()),
        ("L1 cache", f::opt(c.l1, f::bytes)),
        ("L2 cache", f::opt(c.l2, f::bytes)),
        ("L3 cache", f::opt(c.l3, f::bytes)),
    ];
    if let Some([a, b, d]) = c.load {
        facts.push(("Load (1, 5, 15 min)", format!("{a:.2}  {b:.2}  {d:.2}")));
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
    Panel {
        id: "mem".into(),
        title: "Memory".into(),
        subtitle: format!("{} {kind}", f::bytes(m.total)),
        value: format!("{} / {}  {:.0}%", f::bytes(m.used), f::bytes(m.total), m.percent()),
        spark: "mem".into(),
        spark_max: Some(100.0),
        charts,
        facts: vec![
            ("In use", f::bytes(m.used)),
            ("Available", f::bytes(m.available)),
            ("Cached", f::bytes(m.cached)),
            ("Committed", format!("{} / {}", f::bytes(m.committed), f::bytes(m.commit_limit))),
            ("Swap used", format!("{} / {}", f::bytes(m.swap_used), f::bytes(m.swap_total))),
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
    let mut facts = vec![
        ("Active time", whole(d.active)),
        ("Read", f::rate(d.read)),
        ("Write", f::rate(d.write)),
        ("Transfers", format!("{:.0} /s", d.iops)),
        ("Average response", f::opt(d.latency_ms, |v| format!("{v:.2} ms"))),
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
        facts,
    }
}

fn net(n: &Net) -> Panel {
    let key = |k: &str| format!("net/{}/{k}", n.id);
    Panel {
        id: format!("net/{}", n.id),
        title: n.kind.into(),
        subtitle: n.name.clone(),
        value: if n.up { format!("\u{2193} {}  \u{2191} {}", f::bits(n.rx), f::bits(n.tx)) } else { "Not connected".into() },
        spark: key("rx"),
        spark_max: None,
        charts: vec![pair("Throughput", (key("rx"), "Receive"), (key("tx"), "Send"), Scale::Bits)],
        facts: vec![
            ("Receive", f::bits(n.rx)),
            ("Send", f::bits(n.tx)),
            ("Received in total", f::bytes(n.rx_total)),
            ("Sent in total", f::bytes(n.tx_total)),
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
    if g.vram_total.is_some() {
        charts.push(one("Video memory", key("vram")));
    }
    if g.temp.is_some() {
        charts.push(Chart { scale: Scale::Celsius, ..one("Temperature", key("temp")) });
    }
    if g.power_w.is_some() {
        charts.push(Chart { scale: Scale::Watts, ..one("Power", key("power")) });
    }
    let of = |a: String, b: Option<String>| b.map_or(a.clone(), |b| format!("{a} / {b}"));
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
        facts: vec![
            ("Utilization", f::opt(g.util, whole)),
            ("Video memory", of(f::opt(g.vram_used, f::bytes), g.vram_total.map(f::bytes))),
            ("Temperature", f::opt(g.temp, celsius)),
            ("Power", of(f::opt(g.power_w, watts), g.power_limit_w.map(watts))),
            ("Fan", f::opt(g.fan, whole)),
            ("Core clock", f::opt(g.core_mhz, |v| format!("{v} MHz"))),
            ("Memory clock", f::opt(g.mem_mhz, |v| format!("{v} MHz"))),
            ("Driver", f::opt(g.driver.clone(), |v| v)),
        ],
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
        Scale::Celsius => (top * 1.1).max(100.0),
        Scale::Watts => ceiling(top * 1.05, 10.0, 10.0),
    }
}

pub fn show(ui: &mut Ui, p: &Palette, st: &mut State) {
    let snap = st.snap.clone();
    let list = panels(&snap);
    let at = list.iter().position(|x| x.id == st.perf.panel).unwrap_or(0);
    // The devices stand on the colour of the window's frame, like a sidebar.
    let frame = egui::Frame::new().fill(p.bg.lerp_to_gamma(p.panel, 0.5));
    let r = egui::Panel::left("devices").default_size(264.0).min_size(200.0).max_size(360.0).show_separator_line(false).frame(frame).show(ui, |ui| {
        let out = egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(INSET - 2.0);
            for (i, x) in list.iter().enumerate() {
                if device(ui, p, st, x, i == at, snap.time) {
                    st.perf = Perf { panel: x.id.clone(), zoomed: false };
                }
            }
            ui.add_space(INSET - 2.0);
        });
        scroll::hold(ui, &out);
    });
    let side = r.response.rect;
    ui.painter().vline(side.right() - 0.5, side.y_range(), Stroke::new(1.0, p.border));
    let frame = egui::Frame::new().inner_margin(egui::Margin { left: EDGE as i8, right: 0, top: 16, bottom: 0 });
    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        let panel = &list[at];
        widgets::beside_bar(ui, |ui| head(ui, p, st, panel, snap.time));
        let area = egui::ScrollArea::vertical().auto_shrink(false);
        let out = area.show(ui, |ui| widgets::beside_bar(ui, |ui| {
            let main = (ui.available_height() - 220.0).clamp(200.0, 560.0);
            if panel.id == "cpu" && st.cfg.per_core {
                cores(ui, p, st, &snap);
            } else if let Some(c) = panel.charts.first() {
                chart(ui, p, st, c, snap.time, main, panel.charts.len() > 1);
            } else {
                let text = "This driver does not report utilization. The values below are everything it exposes.";
                ui.label(RichText::new(text).color(p.muted));
            }
            if panel.id == "mem" {
                composition(ui, p, &snap.mem);
            }
            let rest = panel.charts.get(1..).unwrap_or_default();
            let per_row = if ui.available_width() > 640.0 { 2 } else { 1 };
            for pair in rest.chunks(per_row) {
                ui.columns(pair.len(), |cols| {
                    for (ui, c) in cols.iter_mut().zip(pair) {
                        chart(ui, p, st, c, snap.time, 130.0, true);
                    }
                });
            }
            ui.add_space(INSET);
            widgets::facts(ui, p, &panel.facts);
            ui.add_space(EDGE);
        }));
        scroll::hold(ui, &out);
    });
}

fn device(ui: &mut Ui, p: &Palette, st: &State, x: &Panel, on: bool, now: f64) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 68.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{} {}", x.title, x.subtitle)));
    if !ui.is_rect_visible(rect) {
        return r.clicked();
    }
    let back = rect.shrink2(vec2(INSET, 0.0));
    if on || r.hovered() {
        ui.painter().rect_filled(back, ROUND + 1.0, if on { p.selected() } else { p.raised.gamma_multiply(0.75) });
    }
    let graph = egui::Rect::from_min_size(back.min + vec2(PAD, 14.0), vec2(64.0, 40.0));
    ui.painter().hline(graph.x_range(), graph.bottom(), Stroke::new(1.0, p.hover));
    let pts = st.engine.shared.history.read().map(|h| h.window(&x.spark, Window::S60, now)).unwrap_or_default();
    let peak = pts.iter().map(|q| q.max).filter(|v| !v.is_nan()).fold(12_500.0, f32::max);
    widgets::sparkline(ui, p, graph, &pts, x.spark_max.unwrap_or(peak * 1.1), x.spark_max.is_some());
    let text = egui::Rect::from_min_max(pos2(graph.right() + PAD, back.top() + 8.0), back.max - vec2(INSET, 8.0));
    widgets::font_in(ui, text, Align2::LEFT_TOP, &x.title, strong(BODY), p.text);
    widgets::text_in(ui, text, Align2::LEFT_CENTER, &x.subtitle, 12.0, p.muted);
    widgets::text_in(ui, text, Align2::LEFT_BOTTOM, &x.value, 12.5, p.text);
    r.clicked()
}

fn head(ui: &mut Ui, p: &Palette, st: &mut State, panel: &Panel, now: f64) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(&panel.title).heading().color(p.text));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(&panel.value).heading().color(p.text));
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(&panel.subtitle).color(p.muted)).truncate());
            });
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
        ui.menu_button("Export", |ui| {
            for (label, csv) in [("This view as CSV", true), ("This view as JSON", false)] {
                if ui.button(label).clicked() {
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
            }
        });
    });
    ui.add_space(PAD);
}

fn cores(ui: &mut Ui, p: &Palette, st: &State, s: &Snapshot) {
    let n = s.cpu.cores.len().max(1);
    let cols = ((ui.available_width() / 150.0) as usize).clamp(1, 8).min(n);
    let size = vec2((ui.available_width() - 4.0 * (cols - 1) as f32) / cols as f32, 74.0);
    let Ok(h) = st.engine.shared.history.read() else { return };
    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
    for row in (0..s.cpu.cores.len()).collect::<Vec<_>>().chunks(cols) {
        ui.horizontal(|ui| {
            for &i in row {
                let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                ui.painter().rect_filled(rect, 6.0, p.raised.gamma_multiply(0.7));
                let pts = h.window(&format!("cpu/{i}"), st.cfg.window, s.time);
                widgets::sparkline(ui, p, rect.with_min_y(rect.top() + 26.0).shrink2(vec2(0.5, 0.0)).with_max_y(rect.bottom() - 1.0), &pts, 100.0, true);
                let label = rect.shrink2(vec2(8.0, 6.0));
                widgets::text_in(ui, label, Align2::LEFT_TOP, &format!("CPU {i}"), 12.0, p.muted);
                widgets::text_in(ui, label, Align2::RIGHT_TOP, &whole(s.cpu.cores[i]), 12.5, p.text);
                let peak = pts.iter().map(|q| q.max).filter(|v| !v.is_nan()).fold(0.0, f32::max);
                r.on_hover_text(format!("Now {}, peak {}", f::pct(s.cpu.cores[i]), f::pct(peak)));
            }
        });
    }
    ui.add_space(6.0);
}

fn composition(ui: &mut Ui, p: &Palette, m: &Mem) {
    let cached = m.cached.min(m.available);
    let parts = [
        ("In use", m.used, p.burn(m.percent() / 100.0)),
        ("Cache, freed on demand", cached, p.muted.gamma_multiply(0.55)),
        ("Free", m.available - cached, p.raised),
    ];
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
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
    ui.add_space(6.0);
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

fn chart(ui: &mut Ui, p: &Palette, st: &mut State, c: &Chart, now: f64, height: f32, titled: bool) {
    let w = st.cfg.window;
    let data: Vec<Vec<Point>> = match st.engine.shared.history.read() {
        Ok(h) => c.series.iter().map(|s| h.window(&s.key, w, now)).collect(),
        Err(_) => return,
    };
    let top = axis_top(c, &data);
    let end = (now / w.resolution()).floor() * w.resolution();
    let begin = end - w.seconds() + w.resolution();
    ui.push_id((c.title, &c.series[0].key), |ui| {
        ui.vertical(|ui| {
            if titled || c.series.len() > 1 {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(c.title).font(strong(BODY)).color(p.text));
                    if c.series.len() > 1 {
                        ui.add_space(8.0);
                        for s in &c.series {
                            legend(ui, p, s);
                        }
                    }
                });
            }
            let most = f64::from(ui.available_width() - 60.0) / 95.0;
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
                .grid_color(p.border)
                .grid_fade(0.0)
                .x_grid_spacer(move |g| time_grid(g, most))
                .y_grid_spacer(move |_| {
                    let step = f64::from(top) / 4.0;
                    (0..=4).map(|i| GridMark { value: step * f64::from(i), step_size: step }).collect()
                })
                .x_axis_formatter(|m, range| {
                    // A label at the very edge would run into the other axis.
                    let edge = (range.end() - range.start()) * 0.03;
                    if m.value < range.start() + edge || m.value > range.end() - edge {
                        return String::new();
                    }
                    let t = f::clock(m.value);
                    if m.step_size < 60.0 { t } else { t[..5].to_owned() }
                })
                .y_axis_formatter(move |m, _| scale.show(m.value as f32))
                .y_axis_min_width(48.0);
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
                    draw(plot, p, s, pts, c.scale.has_limit(), i, w.resolution() > 1.0);
                }
                if let Some(at) = plot.pointer_coordinate().filter(|_| plot.response().hovered()) {
                    let t = nearest(&data[0], at.x).map_or(at.x, |i| data[0][i].t);
                    plot.vline(VLine::new("cursor", t).stroke(Stroke::new(1.0, p.muted)));
                }
            });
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
    ui.add_space(6.0);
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
    let stroke = Stroke::new(2.0, if s.dashed { p.muted } else { p.text });
    if s.dashed {
        ui.painter().extend(egui::Shape::dashed_line(&ends, stroke, 4.0, 3.0));
    } else {
        ui.painter().line_segment(ends, stroke);
    }
    ui.label(RichText::new(s.label).small().color(p.muted));
}

/// Draws each unbroken stretch on its own, so gaps in the recording stay gaps.
fn draw<'a>(plot: &mut egui_plot::PlotUi<'a>, p: &Palette, s: &Series, pts: &[Point], load: bool, n: usize, band: bool) {
    // Percentages and temperatures take the colour of their height. Rates have no full load, so they stay grey.
    let p = *p;
    let tone = move |y: f64| if load { p.burn(y as f32 / 100.0) } else { p.text };
    for (k, run) in pts.split(|q| q.avg.is_nan()).enumerate().filter(|r| !r.1.is_empty()) {
        let line = |v: fn(&Point) -> f32| run.iter().map(|q| PlotPoint::new(q.t, v(q))).collect::<Vec<_>>();
        if !s.dashed {
            // The plot ignores the callback's alpha, so the tint is mixed with the background.
            let tint = move |q: PlotPoint| p.panel.lerp_to_gamma(tone(q.y), if load { 0.17 } else { 0.10 });
            let area = Line::new(format!("area {n} {k}"), PlotPoints::Owned(line(|q| q.avg)))
                .stroke(Stroke::new(0.0, Color32::TRANSPARENT))
                .fill(0.0)
                .fill_alpha(1.0)
                .gradient_color(Arc::new(tint), true)
                .allow_hover(false);
            plot.line(area);
            if band && run.len() > 1 {
                // Lowest to highest value inside each bucket.
                let col = |v: fn(&Point) -> f32| run.iter().map(|q| f64::from(v(q))).collect::<Vec<_>>();
                let xs: Vec<f64> = run.iter().map(|q| q.t).collect();
                let range = FilledArea::new(format!("range {n} {k}"), &xs, &col(|q| q.min), &col(|q| q.max));
                plot.add(range.fill_color(p.muted.gamma_multiply(0.30)).allow_hover(false));
            }
        }
        let style = if s.dashed { LineStyle::Dashed { length: 6.0 } } else { LineStyle::Solid };
        let line = Line::new(format!("line {n} {k}"), PlotPoints::Owned(line(|q| q.avg)));
        let line = line.color(if s.dashed { p.muted } else { p.text }).width(1.8).style(style).allow_hover(false);
        plot.line(if load { line.gradient_color(Arc::new(move |q: PlotPoint| tone(q.y)), false) } else { line });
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
    fn the_busiest_programs_take_little_room() {
        let p = Palette::pick(&crate::config::Config::default(), true);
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
