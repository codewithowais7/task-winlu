//! Plain data shared between the platform layer, the engine and the UI.
//! `None` always means "the OS does not expose this here", never zero.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::path::PathBuf;

pub type Str = Arc<str>;

/// Identifies one process instance. `start` is the OS start stamp, so a recycled
/// PID never matches an old reference.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcRef {
    pub pid: u32,
    pub start: u64,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ProcState {
    Running,
    #[cfg(target_os = "linux")]
    Sleeping,
    #[cfg(target_os = "linux")]
    DiskWait,
    #[cfg(target_os = "linux")]
    Idle,
    Suspended,
    #[cfg(target_os = "linux")]
    Zombie,
}

impl ProcState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            #[cfg(target_os = "linux")]
            Self::Sleeping => "Sleeping",
            #[cfg(target_os = "linux")]
            Self::DiskWait => "Disk wait",
            #[cfg(target_os = "linux")]
            Self::Idle => "Idle",
            Self::Suspended => "Suspended",
            #[cfg(target_os = "linux")]
            Self::Zombie => "Zombie",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum ProcKind {
    App,
    Background,
    System,
}

#[derive(Clone, Debug, Serialize)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub start: u64,
    /// Start time in unix seconds.
    pub started: f64,
    pub name: Str,
    /// Application this process belongs to, when the OS can tell.
    pub app: Option<Str>,
    pub kind: ProcKind,
    pub exe: Str,
    /// Names the program's picture for [`crate::platform::icon`]. Empty when unknown.
    #[serde(skip)]
    pub icon: Str,
    pub cmd: Str,
    pub user: Str,
    pub state: ProcState,
    /// Percent of the whole machine (100 = every core busy).
    pub cpu: f32,
    /// Memory only this process uses.
    pub mem: u64,
    pub rss: u64,
    pub virt: u64,
    pub disk_read: Option<f32>,
    pub disk_write: Option<f32>,
    /// How often it read and wrote, per second.
    pub reads: Option<f32>,
    pub writes: Option<f32>,
    pub net: Option<f32>,
    pub gpu: Option<f32>,
    pub threads: u32,
    /// Kernel priority (`PRI` on Linux, base priority on Windows).
    pub priority: i32,
    pub nice: Option<i32>,
    /// The logical processors it may run on.
    pub cores: Option<Str>,
    /// Windows only, and so is the next.
    pub handles: Option<u32>,
    pub commit: Option<u64>,
}

/// Names the processors that are `true`, such as "0-3, 8".
pub fn core_names(on: impl IntoIterator<Item = bool>) -> String {
    let on: Vec<bool> = on.into_iter().collect();
    if on.iter().all(|c| *c) {
        return "All".into();
    }
    let mut at = 0;
    let runs = on.chunk_by(|a, b| a == b).filter_map(|run| {
        let (first, last) = (at, at + run.len() - 1);
        at += run.len();
        run[0].then(|| if first == last { first.to_string() } else { format!("{first}-{last}") })
    });
    runs.collect::<Vec<_>>().join(", ")
}

impl Proc {
    pub fn to_ref(&self) -> ProcRef {
        ProcRef { pid: self.pid, start: self.start, name: self.name.to_string() }
    }
    pub fn disk(&self) -> Option<f32> {
        match (self.disk_read, self.disk_write) {
            (None, None) => None,
            (r, w) => Some(r.unwrap_or(0.0) + w.unwrap_or(0.0)),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Cpu {
    pub model: String,
    pub usage: f32,
    pub cores: Vec<f32>,
    pub mhz: Option<f32>,
    pub base_mhz: Option<f32>,
    pub physical: Option<u32>,
    pub logical: u32,
    pub sockets: Option<u32>,
    pub l1: Option<u64>,
    pub l2: Option<u64>,
    pub l3: Option<u64>,
    pub temp: Option<f32>,
    /// There is a temperature, but only administrators may read it.
    #[cfg(target_os = "windows")]
    pub temp_locked: bool,
    /// Of the physical core behind each entry of `cores`. Empty where they have no sensors of their own.
    pub temps: Vec<Option<f32>>,
    pub load: Option<[f32; 3]>,
    pub processes: u32,
    pub threads: u32,
    pub handles: Option<u64>,
    pub uptime: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Mem {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub cached: u64,
    pub free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub committed: u64,
    pub commit_limit: u64,
    pub speed_mts: Option<u32>,
    pub form: Option<String>,
    pub kind: Option<String>,
    pub slots: Option<(u32, u32)>,
}

impl Mem {
    pub fn percent(&self) -> f32 {
        percent(self.used, self.total)
    }
}

pub fn percent(part: u64, whole: u64) -> f32 {
    if whole == 0 { 0.0 } else { (part as f64 / whole as f64 * 100.0) as f32 }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Volume {
    pub mount: String,
    pub total: u64,
    pub used: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Disk {
    pub id: String,
    pub model: String,
    pub kind: Option<&'static str>,
    pub size: u64,
    pub active: f32,
    pub read: f32,
    pub write: f32,
    pub iops: f32,
    /// Average milliseconds per transfer; `None` when nothing was transferred.
    pub latency_ms: Option<f32>,
    pub volumes: Vec<Volume>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Net {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub up: bool,
    /// Bytes per second.
    pub rx: f32,
    pub tx: f32,
    pub rx_total: u64,
    pub tx_total: u64,
    pub link_mbps: Option<u32>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub mac: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Gpu {
    pub id: String,
    pub name: String,
    pub driver: Option<String>,
    pub util: Option<f32>,
    /// What its parts are doing, in percent.
    pub engines: Vec<(&'static str, f32)>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    /// Memory of the computer that it uses, and may use.
    pub shared_used: Option<u64>,
    pub shared_total: Option<u64>,
    pub temp: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub fan: Option<f32>,
    pub core_mhz: Option<u32>,
    pub mem_mhz: Option<u32>,
    /// What never changes, such as where it is plugged in.
    pub facts: Vec<(&'static str, String)>,
    /// Powered down by the OS. Task Winlu leaves it that way.
    pub asleep: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Session {
    pub user: String,
    pub id: String,
    pub state: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    pub seq: u64,
    /// Unix seconds.
    pub time: f64,
    /// Seconds the rates were measured over.
    pub dt: f64,
    pub host: String,
    pub os: String,
    pub cpu: Cpu,
    pub mem: Mem,
    pub disks: Vec<Disk>,
    pub nets: Vec<Net>,
    pub gpus: Vec<Gpu>,
    pub sessions: Vec<Session>,
    pub procs: Vec<Proc>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServiceOp {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

impl ServiceOp {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Enable => "enable",
            Self::Disable => "disable",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Service {
    pub id: String,
    pub description: String,
    pub running: bool,
    pub state: String,
    pub startup: String,
    pub pid: Option<u32>,
    /// Per-user service, controllable without admin rights.
    pub user: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupItem {
    /// Backend key: file path, registry location or unit name.
    pub id: String,
    pub name: String,
    pub command: String,
    /// What `platform::icon` finds its picture by. Empty for a service.
    pub icon: String,
    pub source: StartupSource,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupSource {
    UserAutostart,
    SystemAutostart,
    UserUnit,
    UserRun,
    MachineRun,
    MachineRun32,
    UserFolder,
    CommonFolder,
}

impl StartupSource {
    pub fn scope(self) -> &'static str {
        match self {
            Self::UserAutostart | Self::UserUnit | Self::UserRun | Self::UserFolder => "User",
            _ => "System",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::UserAutostart | Self::SystemAutostart => "Autostart entry",
            Self::UserUnit => "Service",
            Self::UserRun | Self::MachineRun => "Registry",
            Self::MachineRun32 => "Registry (32-bit)",
            Self::UserFolder | Self::CommonFolder => "Startup folder",
        }
    }
}

/// On-demand facts for the inspector drawer.
#[derive(Clone, Debug, Default)]
pub struct Details {
    pub facts: Vec<(&'static str, String)>,
    pub memory: Vec<(&'static str, u64)>,
    pub env: Vec<String>,
    pub env_note: Option<String>,
    /// Heading for `files`: open descriptors on Linux, loaded modules on Windows.
    pub files_label: &'static str,
    pub files: Vec<String>,
    pub affinity: Vec<bool>,
    /// One line for each: number, name, and what it has done.
    pub threads: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    EndTask(ProcRef),
    ForceKill(ProcRef),
    KillTree(ProcRef),
    Suspend(ProcRef),
    Resume(ProcRef),
    /// `nice` on Linux, priority class value on Windows.
    SetPriority(ProcRef, i32),
    SetAffinity(ProcRef, Vec<bool>),
    OpenLocation(String),
    /// Brings the window of one of these processes to the front.
    #[cfg(target_os = "windows")]
    SwitchTo(Vec<u32>),
    /// Downloads the newest version.
    GetUpdate,
    /// Puts the downloaded file in the place of this program.
    InstallUpdate(PathBuf),
    /// Whether everybody at the computer may read the temperature of the processor.
    #[cfg(target_os = "windows")]
    ShareTemperature(bool),
    /// Whether the keys in `platform::SHORTCUT` open Task Winlu.
    SetShortcut(bool),
    Startup(StartupItem, bool),
    Service { id: String, user: bool, op: ServiceOp },
}

impl Action {
    pub fn describe(&self) -> String {
        let p = |r: &ProcRef| format!("{} ({})", r.name, r.pid);
        match self {
            Self::EndTask(r) => format!("End {}", p(r)),
            Self::ForceKill(r) => format!("Force kill {}", p(r)),
            Self::KillTree(r) => format!("End process tree of {}", p(r)),
            Self::Suspend(r) => format!("Suspend {}", p(r)),
            Self::Resume(r) => format!("Resume {}", p(r)),
            Self::SetPriority(r, _) => format!("Set priority of {}", p(r)),
            Self::SetAffinity(r, _) => format!("Set CPU affinity of {}", p(r)),
            Self::OpenLocation(_) => "Open file location".into(),
            #[cfg(target_os = "windows")]
            Self::SwitchTo(_) => "Switch to the program".into(),
            Self::GetUpdate => "Download the new version".into(),
            Self::InstallUpdate(_) => "Install the new version".into(),
            #[cfg(target_os = "windows")]
            Self::ShareTemperature(true) => "Show the CPU temperature".into(),
            #[cfg(target_os = "windows")]
            Self::ShareTemperature(false) => "Hide the CPU temperature".into(),
            Self::SetShortcut(_) => "Change the shortcut".into(),
            Self::Startup(i, true) => format!("Enable {}", i.name),
            Self::Startup(i, false) => format!("Disable {}", i.name),
            Self::Service { id, op, .. } => format!("{} {id}", capital(op.verb())),
        }
    }
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActionError {
    /// Retry with elevation could work.
    NeedsAdmin,
    /// The process ended (or its PID now belongs to something else).
    Gone,
    Cancelled,
    Other(String),
}

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsAdmin => f.write_str("administrator rights are required"),
            Self::Gone => f.write_str("the process has already ended"),
            Self::Cancelled => f.write_str("authorization was cancelled"),
            Self::Other(s) => f.write_str(s),
        }
    }
}

/// `(pid, ppid, start)` rows in, every descendant of `root` out, deepest last.
/// A child older than its supposed parent is ignored: that parent PID was recycled.
pub fn descendants(root: u32, rows: &[(u32, u32, u64)]) -> Vec<(u32, u64)> {
    let mut out: Vec<(u32, u64)> = Vec::new();
    let Some(&(_, _, start)) = rows.iter().find(|r| r.0 == root) else { return out };
    let mut queue = vec![(root, start)];
    while let Some((pid, start)) = queue.pop() {
        for &(child, ppid, cstart) in rows {
            if ppid == pid
                && child != pid
                && child != root
                && cstart >= start
                && !out.iter().any(|o| o.0 == child)
            {
                out.push((child, cstart));
                queue.push((child, cstart));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_follow_children_and_reject_recycled_parents() {
        let rows = [(1, 0, 0), (10, 1, 5), (11, 10, 6), (12, 11, 7), (13, 10, 2), (20, 1, 9)];
        let mut got: Vec<u32> = descendants(10, &rows).into_iter().map(|p| p.0).collect();
        got.sort_unstable();
        assert_eq!(got, [11, 12]);
        assert!(descendants(99, &rows).is_empty());
    }

    #[test]
    fn descendants_survive_cycles() {
        let rows = [(1, 2, 5), (2, 1, 5)];
        assert_eq!(descendants(1, &rows), [(2, 5)]);
    }

    #[test]
    fn processors_are_named_in_runs() {
        let names = |s: &str| core_names(s.chars().map(|c| c == '1'));
        assert_eq!(["1111", "1000", "11110000", "011001", "1101"].map(names), ["All", "0", "0-3", "1-2, 5", "0-1, 3"]);
    }

    #[test]
    fn helper_actions_round_trip() {
        let a = Action::SetAffinity(ProcRef { pid: 7, start: 9, name: "a \"b\"".into() }, vec![true, false]);
        let s = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Action>(&s).unwrap(), a);
    }
}
