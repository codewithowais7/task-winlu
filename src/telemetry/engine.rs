//! Background threads. The UI only ever reads finished snapshots.
//!
//! * `sampler`: processes, CPU, memory, disks, network; owns history writes
//! * `gpu`: vendor drivers can be slow, so they get their own thread
//! * `worker`: service and startup lists, inspector details
//! * one short-lived thread per action, since an authorization prompt can wait for minutes

use super::history::{History, Unit};
use super::model::*;
use super::persist;
use crate::platform::{self, Control, GpuFrame};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

const HIDDEN_INTERVAL: Duration = Duration::from_secs(5);
const AUTOSAVE: Duration = Duration::from_secs(600);

type Listing<T> = Option<Result<Arc<Vec<T>>, String>>;

pub struct Shared {
    snap: RwLock<Arc<Snapshot>>,
    pub history: RwLock<History>,
    services: Mutex<Listing<Service>>,
    startup: Mutex<Listing<StartupItem>>,
    gpu: Mutex<GpuFrame>,
    interval_ms: AtomicU64,
    visible: AtomicBool,
    persist: AtomicBool,
    ctx: Mutex<Option<eframe::egui::Context>>,
}

pub enum Job {
    Services,
    Startup,
    Inspect(ProcRef),
}

pub enum Event {
    Done { action: Action, result: Result<String, ActionError> },
    Details(ProcRef, Result<Details, ActionError>),
}

pub struct Engine {
    pub shared: Arc<Shared>,
    pub events: Receiver<Event>,
    events_tx: Sender<Event>,
    jobs: Sender<Job>,
    wake: Sender<()>,
    control: Arc<dyn Control>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snap.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
    pub fn services(&self) -> Listing<Service> {
        lock(&self.services).clone()
    }
    pub fn startup(&self) -> Listing<StartupItem> {
        lock(&self.startup).clone()
    }
    pub fn repaint(&self) {
        if let Some(c) = &*lock(&self.ctx) {
            c.request_repaint();
        }
    }
    fn interval(&self) -> Duration {
        let set = Duration::from_millis(self.interval_ms.load(Relaxed));
        if self.visible.load(Relaxed) { set } else { set.max(HIDDEN_INTERVAL) }
    }
}

pub fn unix_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Engine {
    pub fn start(interval_ms: u64, persist_history: bool) -> Self {
        let history =
            persist_history.then(persist::path).flatten().and_then(|p| persist::load(&p)).unwrap_or_default();
        let shared = Arc::new(Shared {
            snap: RwLock::default(),
            history: RwLock::new(history),
            services: Mutex::default(),
            startup: Mutex::default(),
            gpu: Mutex::default(),
            interval_ms: AtomicU64::new(interval_ms),
            visible: AtomicBool::new(true),
            persist: AtomicBool::new(persist_history),
            ctx: Mutex::default(),
        });
        let (jobs, jobs_rx) = unbounded();
        let (events_tx, events) = unbounded();
        let (wake, wake_rx) = bounded(1);
        let control: Arc<dyn Control> = platform::control().into();

        spawn("sampler", {
            let s = shared.clone();
            move || sampler(&s, &wake_rx)
        });
        spawn("gpu", {
            let s = shared.clone();
            move || {
                let mut probe = platform::gpu_probe();
                loop {
                    let frame = probe.poll();
                    *lock(&s.gpu) = frame;
                    std::thread::sleep(s.interval().max(Duration::from_secs(1)));
                }
            }
        });
        spawn("worker", {
            let (s, c, tx) = (shared.clone(), control.clone(), events_tx.clone());
            move || worker(&s, &*c, &jobs_rx, &tx)
        });
        Self { shared, events, events_tx, jobs, wake, control }
    }

    pub fn attach(&self, ctx: Option<eframe::egui::Context>) {
        self.shared.visible.store(ctx.is_some(), Relaxed);
        *lock(&self.shared.ctx) = ctx;
        self.wake.try_send(()).ok();
    }

    pub fn set_visible(&self, visible: bool) {
        if self.shared.visible.swap(visible, Relaxed) != visible && visible {
            self.wake.try_send(()).ok();
        }
    }

    pub fn set_interval(&self, ms: u64) {
        self.shared.interval_ms.store(ms, Relaxed);
        self.wake.try_send(()).ok();
    }

    pub fn set_persist(&self, on: bool) {
        self.shared.persist.store(on, Relaxed);
    }

    pub fn request(&self, job: Job) {
        self.jobs.send(job).ok();
    }

    pub fn act(&self, action: Action, elevated: bool) {
        let (c, tx, jobs, s) =
            (self.control.clone(), self.events_tx.clone(), self.jobs.clone(), self.shared.clone());
        spawn("action", move || {
            let result = if elevated { platform::run_elevated(&action) } else { c.run(&action) };
            match action {
                Action::Service { .. } => jobs.send(Job::Services).ok(),
                Action::Startup(..) => jobs.send(Job::Startup).ok(),
                _ => None,
            };
            tx.send(Event::Done { action, result }).ok();
            s.repaint();
        });
    }

    pub fn save_history(&self) {
        if self.shared.persist.load(Relaxed) {
            save(&self.shared);
        }
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).stack_size(512 * 1024).spawn(f) {
        eprintln!("taskdeck: cannot start {name} thread: {e}");
    }
}

fn save(s: &Shared) {
    let Some(path) = persist::path() else { return };
    let bytes = persist::encode(&s.history.read().unwrap_or_else(PoisonError::into_inner));
    if let Err(e) = persist::write_atomic(&path, &bytes) {
        eprintln!("taskdeck: cannot save history: {e}");
    }
}

fn worker(s: &Shared, c: &dyn Control, jobs: &Receiver<Job>, tx: &Sender<Event>) {
    for job in jobs {
        match job {
            Job::Services => {
                let r = c.services().map(Arc::new);
                *lock(&s.services) = Some(r);
            }
            Job::Startup => {
                let r = c.startup_items().map(Arc::new);
                *lock(&s.startup) = Some(r);
            }
            Job::Inspect(p) => {
                let d = c.inspect(&p);
                tx.send(Event::Details(p, d)).ok();
            }
        }
        s.repaint();
    }
}

fn sampler(s: &Shared, wake: &Receiver<()>) {
    let mut collector = platform::collector();
    let mut seq = 0;
    let mut last_save = Instant::now();
    collector.sample();
    // Rates need two samples; a short first interval fills the window quickly.
    let mut next = Instant::now() + Duration::from_millis(250);
    loop {
        match wake.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(()) => {
                // Settings changed. Re-plan, but never sample over a uselessly short interval.
                next = next.min(Instant::now() + s.interval()).max(Instant::now() + Duration::from_millis(200));
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let began = Instant::now();
        let mut snap = collector.sample();
        seq += 1;
        snap.seq = seq;
        {
            let g = lock(&s.gpu);
            snap.gpus.clone_from(&g.gpus);
            if let Some(map) = &g.per_process {
                for p in &mut snap.procs {
                    p.gpu = Some(map.get(&p.pid).copied().unwrap_or(0.0));
                }
            }
        }
        record(&mut s.history.write().unwrap_or_else(PoisonError::into_inner), &snap);
        *s.snap.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(snap);
        if s.visible.load(Relaxed) {
            s.repaint();
        }
        if last_save.elapsed() > AUTOSAVE {
            last_save = Instant::now();
            if s.persist.load(Relaxed) {
                save(s);
            }
        }
        next = (next + s.interval()).max(began + Duration::from_millis(100));
    }
}

fn record(h: &mut History, s: &Snapshot) {
    use Unit::{Percent, Value};
    let (t, dt) = (s.time, s.dt);
    h.push("cpu", Percent, t, dt, s.cpu.usage);
    for (i, c) in s.cpu.cores.iter().enumerate() {
        h.push(&format!("cpu/{i}"), Percent, t, dt, *c);
    }
    if let Some(v) = s.cpu.temp {
        h.push("cpu/temp", Value, t, dt, v);
    }
    h.push("mem", Percent, t, dt, s.mem.percent());
    if s.mem.swap_total > 0 {
        h.push("swap", Percent, t, dt, percent(s.mem.swap_used, s.mem.swap_total));
    }
    for d in &s.disks {
        h.push(&format!("disk/{}/active", d.id), Percent, t, dt, d.active);
        h.push(&format!("disk/{}/read", d.id), Value, t, dt, d.read);
        h.push(&format!("disk/{}/write", d.id), Value, t, dt, d.write);
    }
    for n in &s.nets {
        h.push(&format!("net/{}/rx", n.id), Value, t, dt, n.rx);
        h.push(&format!("net/{}/tx", n.id), Value, t, dt, n.tx);
    }
    for g in &s.gpus {
        let mut put = |k: &str, u, v: Option<f32>| {
            if let Some(v) = v {
                h.push(&format!("gpu/{}/{k}", g.id), u, t, dt, v);
            }
        };
        put("util", Percent, g.util);
        put("temp", Value, g.temp);
        put("power", Value, g.power_w);
        if let (Some(u), Some(total)) = (g.vram_used, g.vram_total) {
            put("vram", Percent, Some(percent(u, total)));
        }
    }
    h.culprits.record(t, &s.procs);
}
