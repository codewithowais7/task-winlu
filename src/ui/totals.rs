//! The whole machine in five numbers. The process tables show them in their column headers.

use super::format as f;
use super::rows::Col;
use crate::telemetry::history::{History, Point, Window};
use crate::telemetry::model::*;

pub struct Total {
    pub col: Col,
    /// Percent, or `None` when the system does not report it.
    pub percent: Option<f32>,
    /// The number in words, for the tooltip.
    pub detail: String,
    pub trend: Vec<Point>,
    /// The value at the top of the trend.
    pub top: f32,
}

/// The totals of one snapshot, so that they are worked out once and not in every frame.
#[derive(Default)]
pub struct Live {
    seq: u64,
    pub items: Vec<Total>,
}

impl Live {
    pub fn refresh(&mut self, s: &Snapshot, history: Option<&History>) {
        if self.seq == s.seq && !self.items.is_empty() {
            return;
        }
        self.seq = s.seq;
        self.items = totals(s);
        let Some(h) = history else { return };
        for t in &mut self.items {
            let keys: Vec<String> = match t.col {
                Col::Cpu => vec!["cpu".into()],
                Col::Mem => vec!["mem".into()],
                Col::Disk => s.disks.iter().map(|d| format!("disk/{}/active", d.id)).collect(),
                Col::Net => main_net(s).iter().map(|n| format!("net/{}/rx", n.id)).collect(),
                _ => s.gpus.iter().map(|g| format!("gpu/{}/util", g.id)).collect(),
            };
            t.trend = keys.iter().map(|k| h.window(k, Window::S60, s.time)).filter(|w| !w.is_empty()).reduce(highest).unwrap_or_default();
            if t.col == Col::Net {
                // Traffic is a tiny part of the link most of the time, so its trend has its own scale.
                t.top = t.trend.iter().map(|p| p.max).filter(|v| !v.is_nan()).fold(12_500.0, f32::max) * 1.1;
            }
        }
    }
}

/// The busier of two devices at every moment.
fn highest(mut a: Vec<Point>, b: Vec<Point>) -> Vec<Point> {
    for (x, y) in a.iter_mut().zip(b) {
        // `max` prefers a number over a gap.
        (x.min, x.avg, x.max) = (x.min.max(y.min), x.avg.max(y.avg), x.max.max(y.max));
    }
    a
}

/// The connection that carried the most data. Unlike "the busiest now", it does not jump around.
fn main_net(s: &Snapshot) -> Option<&Net> {
    s.nets.iter().filter(|n| n.up).max_by_key(|n| n.rx_total + n.tx_total)
}

fn totals(s: &Snapshot) -> Vec<Total> {
    let total = |col, percent, detail| Total { col, percent, detail, trend: Vec::new(), top: 100.0 };
    let disk = s.disks.iter().max_by(|a, b| a.active.total_cmp(&b.active));
    let net = main_net(s);
    let gpu = s.gpus.iter().filter(|g| g.util.is_some()).max_by(|a, b| a.util.unwrap_or(0.0).total_cmp(&b.util.unwrap_or(0.0)));
    let none = || "Not reported by this system".to_owned();
    let link = |n: &Net| n.link_mbps.filter(|m| *m > 0).map(|m| (n.rx.max(n.tx) * 8.0 / (m as f32 * 1e6) * 100.0).min(100.0));
    vec![
        total(Col::Cpu, Some(s.cpu.usage), match s.cpu.mhz {
            Some(m) => format!("{} of the processor in use, at {}", f::pct(s.cpu.usage), f::ghz(m)),
            None => format!("{} of the processor in use", f::pct(s.cpu.usage)),
        }),
        total(
            Col::Mem,
            (s.mem.total > 0).then(|| s.mem.percent()),
            format!("{} of {} in use", f::bytes(s.mem.used), f::bytes(s.mem.total)),
        ),
        total(
            Col::Disk,
            disk.map(|d| d.active),
            disk.map_or_else(none, |d| format!("Disk {}: reading {}, writing {}", d.id, f::rate(d.read), f::rate(d.write))),
        ),
        total(
            Col::Net,
            net.and_then(link),
            net.map_or_else(|| "Not connected".into(), |n| {
                let of = n.link_mbps.map(|m| format!(" on a {m} Mbps link")).unwrap_or_default();
                format!("{}: receiving {}, sending {}{of}", n.kind, f::bits(n.rx), f::bits(n.tx))
            }),
        ),
        total(Col::Gpu, gpu.and_then(|g| g.util), match gpu {
            Some(g) => format!("{}: {}", g.name, f::opt(g.util, f::pct)),
            None if s.gpus.iter().any(|g| g.asleep) => "Asleep to save power".into(),
            None => none(),
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn percents(s: &Snapshot) -> Vec<Option<f32>> {
        totals(s).iter().map(|t| t.percent.map(f32::round)).collect()
    }

    #[test]
    fn missing_devices_have_no_number() {
        assert_eq!(percents(&Snapshot::default()), [Some(0.0), None, None, None, None]);
        let unknown_link = Net { up: true, rx: 1e6, ..Net::default() };
        let asleep = Gpu { asleep: true, ..Gpu::default() };
        let s = Snapshot { nets: vec![unknown_link], gpus: vec![asleep], ..Snapshot::default() };
        assert_eq!(percents(&s)[3..], [None, None]);
        assert_eq!(totals(&s)[4].detail, "Asleep to save power");
    }

    #[test]
    fn the_busiest_disk_and_gpu_and_the_main_connection_count() {
        let disk = |active| Disk { active, ..Disk::default() };
        let net = |up, rx_total, rx| Net { up, rx_total, rx, link_mbps: Some(100), ..Net::default() };
        let gpu = |util| Gpu { util, ..Gpu::default() };
        let s = Snapshot {
            cpu: Cpu { usage: 7.0, ..Cpu::default() },
            mem: Mem { total: 200, used: 122, ..Mem::default() },
            disks: vec![disk(3.0), disk(40.0)],
            nets: vec![net(true, 10, 9e6), net(true, 99, 2.5e6), net(false, 500, 0.0)],
            gpus: vec![gpu(None), gpu(Some(12.0))],
            ..Snapshot::default()
        };
        assert_eq!(percents(&s), [Some(7.0), Some(61.0), Some(40.0), Some(20.0), Some(12.0)]);
    }

    #[test]
    fn a_gap_in_one_device_does_not_hide_the_other() {
        let p = |v| Point { t: 0.0, min: v, avg: v, max: v };
        let m = highest(vec![p(f32::NAN), p(5.0), p(f32::NAN)], vec![p(2.0), p(9.0), p(f32::NAN)]);
        assert_eq!((m[0].avg, m[1].avg, m[2].avg.is_nan()), (2.0, 9.0, true));
    }
}
