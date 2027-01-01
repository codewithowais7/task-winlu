//! Multi-resolution history in fixed-size rings.
//!
//! Buckets are addressed by absolute time, so a machine that slept or a restart
//! leaves an honest gap instead of a line drawn across it.

use super::model::{Proc, Str};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Seconds per bucket and number of buckets for every tier.
pub const TIERS: [(u32, usize); 6] = [(1, 300), (2, 450), (5, 720), (30, 720), (60, 720), (120, 720)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Window {
    S60,
    M5,
    M15,
    H1,
    H6,
    H12,
    H24,
}

impl Window {
    pub const ALL: [Self; 7] = [Self::S60, Self::M5, Self::M15, Self::H1, Self::H6, Self::H12, Self::H24];

    pub fn label(self) -> &'static str {
        ["60s", "5m", "15m", "1h", "6h", "12h", "24h"][self as usize]
    }
    fn tier(self) -> usize {
        [0, 0, 1, 2, 3, 4, 5][self as usize]
    }
    pub fn points(self) -> usize {
        if self == Self::S60 { 60 } else { TIERS[self.tier()].1 }
    }
    pub fn resolution(self) -> f64 {
        f64::from(TIERS[self.tier()].0)
    }
    pub fn seconds(self) -> f64 {
        self.resolution() * self.points() as f64
    }
}

/// One bucket. `avg` is NaN where nothing was recorded.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Point {
    pub t: f64,
    pub min: f32,
    pub avg: f32,
    pub max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// 0..=100, stored in 16 bits with a precision of 1/600 percent.
    Percent,
    /// Any non-negative quantity.
    Value,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Store {
    Percent(Box<[[u16; 3]]>),
    Value(Box<[[f32; 3]]>),
}

const GAP: u16 = u16::MAX;
const SCALE: f32 = 600.0;

impl Store {
    fn new(unit: Unit, n: usize) -> Self {
        match unit {
            Unit::Percent => Self::Percent(vec![[GAP; 3]; n].into()),
            Unit::Value => Self::Value(vec![[f32::NAN; 3]; n].into()),
        }
    }
    fn set(&mut self, i: usize, v: [f32; 3]) {
        match self {
            Self::Percent(d) => {
                d[i] = v.map(|x| if x.is_nan() { GAP } else { (x.clamp(0.0, 100.0) * SCALE).round() as u16 });
            }
            Self::Value(d) => d[i] = v,
        }
    }
    fn get(&self, i: usize) -> [f32; 3] {
        match self {
            Self::Percent(d) => d[i].map(|x| if x == GAP { f32::NAN } else { f32::from(x) / SCALE }),
            Self::Value(d) => d[i],
        }
    }
    fn bytes(&self) -> usize {
        match self {
            Self::Percent(d) => size_of_val(&**d),
            Self::Value(d) => size_of_val(&**d),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Acc {
    min: f32,
    max: f32,
    sum: f64,
    weight: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tier {
    res: u32,
    /// Newest absolute bucket number; `None` before the first sample.
    pub(super) head: Option<u64>,
    pub(super) store: Store,
    acc: Acc,
}

impl Tier {
    fn len(&self) -> usize {
        match &self.store {
            Store::Percent(d) => d.len(),
            Store::Value(d) => d.len(),
        }
    }

    /// The clock was set back to `t`. What is stored for later has a wrong time, and it
    /// would hide the new samples.
    fn rewind(&mut self, t: f64) {
        let n = self.len() as u64;
        // The bucket that ends with `t` or contains it.
        let now = ((t / f64::from(self.res)).ceil() as u64).saturating_sub(1);
        let Some(h) = self.head.filter(|h| *h > now) else { return };
        for late in (now + 1).max((h + 1).saturating_sub(n))..=h {
            self.store.set((late % n) as usize, [f32::NAN; 3]);
        }
        self.head = Some(now);
        self.acc = Acc::default();
    }

    fn push(&mut self, t: f64, dt: f64, v: f32) {
        let res = f64::from(self.res);
        let n = self.len() as u64;
        let last = (t / res).floor() as u64;
        // The value is the average over the last `dt` seconds, so it belongs to
        // every bucket that interval touches, weighted by the overlap.
        let first = (((t - dt) / res).floor().max(0.0) as u64).max(last.saturating_sub(n - 1));
        for b in first..=last {
            let start = b as f64 * res;
            let weight = t.min(start + res) - (t - dt).max(start);
            if weight <= 1e-6 {
                continue;
            }
            match self.head {
                Some(h) if b < h => continue,
                Some(h) if b == h => {
                    // After a restart, or when the clock was set back, a bucket goes on from its old value.
                    let [min, avg, max] = self.store.get((b % n) as usize);
                    let before = t - dt - start;
                    if self.acc.weight == 0.0 && !avg.is_nan() && before > 0.0 {
                        self.acc = Acc { min, max, sum: f64::from(avg) * before, weight: before };
                    }
                }
                head => {
                    let from = head.map_or(b, |h| (h + 1).max((b + 1).saturating_sub(n)));
                    for gap in from..b {
                        self.store.set((gap % n) as usize, [f32::NAN; 3]);
                    }
                    self.head = Some(b);
                    self.acc = Acc::default();
                }
            }
            let a = &mut self.acc;
            if a.weight == 0.0 {
                (a.min, a.max) = (v, v);
            }
            a.min = a.min.min(v);
            a.max = a.max.max(v);
            a.sum += f64::from(v) * weight;
            a.weight += weight;
            self.store.set((b % n) as usize, [a.min, (a.sum / a.weight) as f32, a.max]);
        }
    }

    fn at(&self, bucket: u64) -> [f32; 3] {
        let n = self.len() as u64;
        match self.head {
            Some(h) if bucket <= h && h - bucket < n => self.store.get((bucket % n) as usize),
            _ => [f32::NAN; 3],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub(super) tiers: Vec<Tier>,
}

impl Series {
    pub fn new(unit: Unit) -> Self {
        let tier = |&(res, n): &(u32, usize)| Tier { res, head: None, store: Store::new(unit, n), acc: Acc::default() };
        Self { tiers: TIERS.iter().map(tier).collect() }
    }

    /// Record `v`, the average over the `dt` seconds that end at unix time `t`.
    pub fn push(&mut self, t: f64, dt: f64, v: f32) {
        if !v.is_finite() || t <= 0.0 {
            return;
        }
        for tier in &mut self.tiers {
            tier.rewind(t);
            tier.push(t, dt.max(1e-3), v);
        }
    }

    pub fn window(&self, w: Window, now: f64) -> Vec<Point> {
        let tier = &self.tiers[w.tier()];
        let res = w.resolution();
        let last = (now / res).floor() as u64;
        let n = w.points() as u64;
        (last.saturating_sub(n - 1)..=last)
            .map(|b| {
                let [min, avg, max] = tier.at(b);
                Point { t: b as f64 * res, min, avg, max }
            })
            .collect()
    }

    fn newest(&self) -> f64 {
        self.tiers[0].head.unwrap_or(0) as f64
    }

    pub fn bytes(&self) -> usize {
        size_of::<Self>() + self.tiers.iter().map(|t| size_of::<Tier>() + t.store.bytes()).sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    Cpu,
    Mem,
    Disk,
}

/// Who was busiest, for "what caused that spike?".
/// Per 10 second bucket, the moment with the highest load is kept.
pub struct Culprits {
    pub(super) slots: Box<[Slot]>,
    pub(super) names: Vec<Str>,
    lookup: HashMap<Str, u16>,
    newest: u32,
}

pub const CULPRIT_RES: f64 = 10.0;
const CULPRIT_SLOTS: usize = 8640;
const TOP: usize = 3;
const MAX_NAMES: usize = 4096;

/// `(name index + 1, amount)`; name 0 is empty.
pub(super) type Top = [(u16, u16); TOP];

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Slot {
    pub(super) bucket: u32,
    pub(super) top: [Top; 3],
}

impl Default for Culprits {
    fn default() -> Self {
        Self { slots: vec![Slot::default(); CULPRIT_SLOTS].into(), names: Vec::new(), lookup: HashMap::new(), newest: 0 }
    }
}

fn load(top: &Top) -> u32 {
    top.iter().map(|e| u32::from(e.1)).sum()
}

impl Culprits {
    /// Stored unit: 0.01 % CPU, 4 MiB of memory, 0.1 MB/s of disk.
    fn unit(metric: Metric) -> f32 {
        match metric {
            Metric::Cpu => 0.01,
            Metric::Mem => 4.0 * 1024.0 * 1024.0,
            Metric::Disk => 100_000.0,
        }
    }

    fn intern(&mut self, name: &Str) -> u16 {
        if let Some(&i) = self.lookup.get(name) {
            return i;
        }
        self.names.push(name.clone());
        let i = self.names.len() as u16;
        self.lookup.insert(name.clone(), i);
        i
    }

    /// Drops the names that no slot uses any more. If too many are left, the oldest slots lose theirs.
    fn make_room(&mut self) {
        let old = std::mem::take(&mut self.names);
        self.lookup.clear();
        let mut slots = std::mem::take(&mut self.slots);
        let mut latest: Vec<&mut Slot> = slots.iter_mut().collect();
        latest.sort_unstable_by_key(|s| std::cmp::Reverse(s.bucket));
        for entry in latest.into_iter().flat_map(|s| s.top.iter_mut().flatten()) {
            let name = (entry.0 as usize).checked_sub(1).and_then(|i| old.get(i));
            let fits = |n: &&Str| self.names.len() < MAX_NAMES * 3 / 4 || self.lookup.contains_key(*n);
            entry.0 = name.filter(fits).map_or(0, |n| self.intern(n));
        }
        self.slots = slots;
    }

    pub(super) fn restore(&mut self, names: Vec<Str>, slots: Box<[Slot]>) {
        self.lookup = names.iter().enumerate().map(|(i, n)| (n.clone(), i as u16 + 1)).collect();
        self.newest = slots.iter().map(|s| s.bucket).max().unwrap_or(0);
        self.names = names;
        self.slots = slots;
    }

    pub fn record(&mut self, t: f64, procs: &[Proc]) {
        let mut sums: HashMap<&Str, [f32; 3]> = HashMap::new();
        for p in procs {
            let s = sums.entry(p.app.as_ref().unwrap_or(&p.name)).or_default();
            s[0] += p.cpu;
            s[1] += p.mem as f32;
            s[2] += p.disk().unwrap_or(0.0);
        }
        if self.names.len() + 3 * TOP > MAX_NAMES {
            self.make_room();
        }
        let bucket = (t / CULPRIT_RES) as u32;
        if bucket < self.newest {
            // The clock was set back, so the later ones have a wrong time.
            self.slots.iter_mut().filter(|s| s.bucket > bucket).for_each(|s| *s = Slot::default());
        }
        self.newest = bucket;
        let i = bucket as usize % CULPRIT_SLOTS;
        if self.slots[i].bucket != bucket {
            self.slots[i] = Slot { bucket, ..Slot::default() };
        }
        for (m, metric) in [Metric::Cpu, Metric::Mem, Metric::Disk].into_iter().enumerate() {
            let mut all: Vec<(&Str, f32)> = sums.iter().map(|(n, s)| (*n, s[m])).filter(|e| e.1 > 0.0).collect();
            all.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
            let mut top = Top::default();
            for (slot, (name, v)) in top.iter_mut().zip(all) {
                *slot = (self.intern(name), (v / Self::unit(metric)).round().min(65535.0) as u16);
            }
            if load(&top) > load(&self.slots[i].top[m]) {
                self.slots[i].top[m] = top;
            }
        }
    }

    /// Busiest programs in `[t, t + span)`, largest first, in natural units.
    pub fn during(&self, metric: Metric, t: f64, span: f64) -> Vec<(Str, f32)> {
        let from = (t / CULPRIT_RES) as u32;
        let to = ((t + span - 1e-3) / CULPRIT_RES) as u32;
        let best = (from..=to)
            .filter_map(|b| {
                let s = &self.slots[b as usize % CULPRIT_SLOTS];
                (s.bucket == b).then_some(&s.top[metric as usize])
            })
            .max_by_key(|top| load(top));
        best.into_iter()
            .flatten()
            .filter(|e| e.0 != 0 && e.1 != 0)
            .filter_map(|e| Some((self.names.get(e.0 as usize - 1)?.clone(), f32::from(e.1) * Self::unit(metric))))
            .collect()
    }

    pub fn bytes(&self) -> usize {
        size_of_val(&*self.slots) + self.names.iter().map(|n| n.len() * 2 + 64).sum::<usize>()
    }
}

#[derive(Default)]
pub struct History {
    pub(super) series: BTreeMap<Arc<str>, Series>,
    pub culprits: Culprits,
}

/// Upper bound on tracked series, so hot-plugged devices cannot grow memory forever.
const MAX_SERIES: usize = 512;

impl History {
    pub fn push(&mut self, key: &str, unit: Unit, t: f64, dt: f64, v: f32) {
        if let Some(s) = self.series.get_mut(key) {
            return s.push(t, dt, v);
        }
        if self.series.len() >= MAX_SERIES {
            let day_ago = t - Window::H24.seconds();
            self.series.retain(|_, s| s.newest() > day_ago);
            if self.series.len() >= MAX_SERIES {
                return;
            }
        }
        let mut s = Series::new(unit);
        s.push(t, dt, v);
        self.series.insert(key.into(), s);
    }

    pub fn window(&self, key: &str, w: Window, now: f64) -> Vec<Point> {
        self.series.get(key).map(|s| s.window(w, now)).unwrap_or_default()
    }

    /// The time of the latest value, to the second.
    pub fn newest(&self) -> f64 {
        self.series.values().map(Series::newest).fold(0.0, f64::max)
    }

    pub fn bytes(&self) -> usize {
        self.series.values().map(Series::bytes).sum::<usize>() + self.culprits.bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::model::{ProcKind, ProcState};

    const T0: f64 = 1_800_000_000.0;

    fn filled(p: &[Point]) -> Vec<Point> {
        p.iter().copied().filter(|p| !p.avg.is_nan()).collect()
    }

    #[test]
    fn windows_match_the_advertised_shape() {
        let shape: Vec<_> = Window::ALL.iter().map(|w| (w.resolution(), w.points(), w.seconds())).collect();
        assert_eq!(
            shape,
            [
                (1.0, 60, 60.0),
                (1.0, 300, 300.0),
                (2.0, 450, 900.0),
                (5.0, 720, 3600.0),
                (30.0, 720, 21600.0),
                (60.0, 720, 43200.0),
                (120.0, 720, 86400.0)
            ]
        );
    }

    #[test]
    fn downsampling_keeps_min_avg_max() {
        let mut s = Series::new(Unit::Value);
        for i in 1..=120 {
            s.push(T0 + f64::from(i), 1.0, i as f32);
        }
        let p = s.window(Window::H6, T0 + 119.0);
        let first = filled(&p)[0];
        assert_eq!((first.t, first.min, first.max), (T0, 1.0, 30.0));
        assert!((first.avg - 15.5).abs() < 1e-3);
        let day = filled(&s.window(Window::H24, T0 + 119.0))[0];
        assert_eq!((day.min, day.max), (1.0, 120.0));
        assert!((day.avg - 60.5).abs() < 1e-3);
    }

    #[test]
    fn a_short_spike_survives_the_24h_rollup() {
        let mut s = Series::new(Unit::Percent);
        for i in 1..=600 {
            s.push(T0 + f64::from(i), 1.0, if i == 300 { 100.0 } else { 2.0 });
        }
        let max = filled(&s.window(Window::H24, T0 + 600.0)).iter().map(|p| p.max).fold(0.0, f32::max);
        assert_eq!(max, 100.0);
    }

    #[test]
    fn slow_and_fast_refresh_leave_no_holes() {
        for dt in [0.5, 1.0, 2.0] {
            let mut s = Series::new(Unit::Percent);
            let mut t = T0 + 0.37;
            while t < T0 + 100.0 {
                s.push(t, dt, 50.0);
                t += dt;
            }
            let p = s.window(Window::S60, T0 + 97.0);
            assert_eq!(p.len(), 60);
            assert!(p.iter().all(|p| (p.avg - 50.0).abs() < 0.01), "hole at dt={dt}");
        }
    }

    #[test]
    fn sleep_shows_as_a_gap() {
        let mut s = Series::new(Unit::Percent);
        s.push(T0 + 1.0, 1.0, 10.0);
        s.push(T0 + 31.0, 1.0, 20.0);
        let p = s.window(Window::S60, T0 + 30.0);
        assert_eq!(filled(&p).len(), 2);
        assert!(p[p.len() - 10].avg.is_nan());
    }

    #[test]
    fn old_data_is_evicted_and_clock_changes_recover() {
        let mut s = Series::new(Unit::Percent);
        s.push(T0, 1.0, 10.0);
        s.push(T0 + 200_000.0, 1.0, 20.0);
        assert!(filled(&s.window(Window::H24, T0 + 200_000.0)).iter().all(|p| p.max >= 20.0));
        s.push(T0 + 50.0, 1.0, 30.0);
        assert_eq!(filled(&s.window(Window::S60, T0 + 50.0)).len(), 1);
    }

    /// One sample per minute for a whole day, all at 10 %, ending at `T0 + DAY`.
    fn day() -> History {
        let mut h = History::default();
        for i in 1..=1440 {
            h.push("cpu", Unit::Percent, T0 + f64::from(i) * 60.0, 60.0, 10.0);
        }
        h
    }
    const DAY: f64 = 86_400.0;

    #[test]
    fn setting_the_clock_back_keeps_what_was_before() {
        for back in [3.0, 90.0, 3600.0] {
            let mut h = day();
            let t = T0 + DAY - back + 0.4;
            h.push("cpu", Unit::Percent, t, 1.0, 70.0);
            for w in [Window::H1, Window::H6, Window::H12, Window::H24] {
                let p = h.window("cpu", w, t);
                // The oldest points were pushed out before the clock went back.
                let lost = (back / w.resolution()).ceil() as usize + 1;
                assert!(filled(&p).len() >= w.points() - lost.min(w.points() - 1), "{} s back, {}: {}", back, w.label(), filled(&p).len());
                assert_eq!(p[p.len() - 1].max, 70.0, "{} s back, {}", back, w.label());
            }
        }
    }

    #[test]
    fn setting_the_clock_back_hides_the_wrong_future() {
        let mut h = day();
        let t = T0 + DAY - 3600.0 + 0.4;
        h.push("cpu", Unit::Percent, t, 1.0, 70.0);
        // Almost an hour later the clock reaches the old values again. They are not from then.
        let p = h.window("cpu", Window::H1, T0 + DAY - 30.0);
        assert_eq!(filled(&p).len(), 1, "{:?}", filled(&p));
    }

    #[test]
    fn a_small_step_back_keeps_the_spike_of_these_two_minutes() {
        let mut h = History::default();
        for i in 1..=119 {
            h.push("cpu", Unit::Percent, T0 + f64::from(i), 1.0, if i == 60 { 100.0 } else { 2.0 });
        }
        h.push("cpu", Unit::Percent, T0 + 121.0, 1.0, 2.0);
        h.push("cpu", Unit::Percent, T0 + 118.0, 1.0, 2.0);
        let p = h.window("cpu", Window::H24, T0 + 118.0);
        assert_eq!(p[p.len() - 1].max, 100.0);
        assert!(p[p.len() - 1].avg < 5.0, "{}", p[p.len() - 1].avg);
    }

    #[test]
    fn culprits_forget_the_wrong_future_too() {
        let mut c = Culprits::default();
        c.record(T0 + 1000.0, &[proc("before", 50.0)]);
        c.record(T0 + 5000.0, &[proc("wrong time", 90.0)]);
        c.record(T0 + 2000.0, &[proc("after", 20.0)]);
        c.record(T0 + 5000.0, &[proc("later", 30.0)]);
        let who = |t: f64| c.during(Metric::Cpu, T0 + t, 1.0).iter().map(|x| x.0.to_string()).collect::<Vec<_>>();
        assert_eq!([who(1000.0), who(2000.0), who(5000.0)], [["before"], ["after"], ["later"]]);
    }

    #[test]
    fn new_programs_still_get_a_name_after_many_others() {
        let mut c = Culprits::default();
        for i in 0..20_000 {
            c.record(T0 + f64::from(i) * 10.0, &[proc(&format!("program {i}"), 50.0)]);
        }
        let who = |i: i32| c.during(Metric::Cpu, T0 + f64::from(i) * 10.0, 1.0).first().map(|x| x.0.to_string());
        assert_eq!(who(19_999).as_deref(), Some("program 19999"));
        // Within the last hours nothing is forgotten either, and memory stays small.
        for i in 17_500..20_000 {
            assert_eq!(who(i), Some(format!("program {i}")));
        }
        assert!(c.names.len() <= MAX_NAMES, "{}", c.names.len());
    }

    #[test]
    fn a_full_table_keeps_the_names_that_are_in_use() {
        let mut c = Culprits::default();
        // The first one is in every slot, the others come and go within one of them.
        for i in 0..30_000 {
            c.record(T0 + f64::from(i), &[proc("always", 90.0), proc(&format!("short {i}"), 1.0 + (i % 10) as f32)]);
        }
        for i in [21_360, 25_000, 29_990] {
            let top = c.during(Metric::Cpu, T0 + f64::from(i), 1.0);
            assert_eq!(top.iter().map(|x| &*x.0).collect::<Vec<_>>(), ["always", &format!("short {}", i / 10 * 10 + 9)]);
        }
    }

    fn proc(name: &str, cpu: f32) -> Proc {
        Proc {
            pid: 1,
            ppid: 0,
            start: 0,
            started: 0.0,
            name: name.into(),
            app: None,
            kind: ProcKind::App,
            exe: "".into(),
            icon: "".into(),
            cmd: "".into(),
            user: "".into(),
            state: ProcState::Running,
            cpu,
            mem: 64 << 20,
            rss: 0,
            virt: 0,
            disk_read: None,
            disk_write: None,
            reads: None,
            writes: None,
            net: None,
            gpu: None,
            threads: 1,
            priority: 0,
            nice: None,
            cores: None,
            handles: None,
            commit: None,
        }
    }

    #[test]
    fn culprits_name_the_peak() {
        let mut c = Culprits::default();
        c.record(T0 + 1.0, &[proc("idle", 1.0)]);
        c.record(T0 + 2.0, &[proc("rustc", 40.0), proc("rustc", 30.0), proc("idle", 1.0)]);
        c.record(T0 + 3.0, &[proc("idle", 1.0)]);
        let top = c.during(Metric::Cpu, T0, 1.0);
        assert_eq!(&*top[0].0, "rustc");
        assert!((top[0].1 - 70.0).abs() < 0.02);
        assert!(c.during(Metric::Cpu, T0 + 500.0, 1.0).is_empty());
    }

    /// 32 threads, 3 disks, 3 interfaces, 2 GPUs: a full day stays under 2 MB.
    #[test]
    fn a_full_day_fits_in_two_megabytes() {
        let mut h = History::default();
        let mut keys: Vec<(String, Unit)> = (0..32).map(|i| (format!("cpu/{i}"), Unit::Percent)).collect();
        keys.extend(["cpu", "mem", "swap", "d0", "d1", "d2", "g0", "g1"].map(|k| (k.into(), Unit::Percent)));
        keys.extend((0..14).map(|i| (format!("v{i}"), Unit::Value)));
        for (k, u) in &keys {
            h.push(k, *u, T0, 1.0, 1.0);
        }
        let before = h.bytes();
        for i in 1..=(86_400 / 5) {
            for (k, u) in &keys {
                h.push(k, *u, T0 + f64::from(i) * 5.0, 5.0, 42.0);
            }
        }
        assert_eq!(before, h.bytes(), "rings must not grow");
        assert!(h.bytes() < 2 * 1024 * 1024, "{} bytes", h.bytes());
        assert_eq!(filled(&h.window("cpu", Window::H24, T0 + 86_399.0)).len(), 720);
    }
}
