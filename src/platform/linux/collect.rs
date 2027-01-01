//! Periodic sampling from `/proc` and `/sys`.

use super::desktop::Apps;
use super::sockets::Sockets;
use super::{file_name, list, parse_stat, pids, read, read_num};
use crate::platform::Collector;
use crate::telemetry::engine::unix_now;
use crate::telemetry::model::*;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SECTOR: u64 = 512;
const SLOW: Duration = Duration::from_secs(15);

/// Facts that stay fixed for the life of a process image.
struct Known {
    start: u64,
    comm: String,
    name: Str,
    exe: Str,
    icon: Str,
    cmd: Str,
    user: Str,
    app: Option<Str>,
    kind: ProcKind,
    ticks: u64,
    io: Option<Io>,
    /// The desktop moves a new process into its app cgroup shortly after the fork.
    settling: u8,
    seen: u64,
}

/// Bytes read and written, and how often.
type Io = [u64; 4];

struct DiskInfo {
    model: String,
    kind: &'static str,
}

pub struct Linux {
    page: u64,
    tick: f64,
    boot: f64,
    apps: Apps,
    users: HashMap<u32, Str>,
    known: HashMap<u32, Known>,
    sockets: Sockets,
    round: u64,
    last: Option<Instant>,
    cores: Vec<(u64, u64)>,
    disk_prev: HashMap<String, [u64; 6]>,
    disk_info: HashMap<String, DiskInfo>,
    net_prev: HashMap<String, (u64, u64)>,
    cpu_fixed: Cpu,
    mem_fixed: Mem,
    temp: Option<PathBuf>,
    core_temps: Vec<(PathBuf, Vec<usize>)>,
    watch_cores: bool,
    host: String,
    os: String,
    slow_at: Option<Instant>,
    volumes: HashMap<String, Vec<Volume>>,
    sessions: Vec<Session>,
    buf: Vec<u8>,
}

impl Linux {
    pub fn new() -> Self {
        // SAFETY: sysconf has no memory preconditions.
        let (page, tick) = unsafe { (libc::sysconf(libc::_SC_PAGESIZE), libc::sysconf(libc::_SC_CLK_TCK)) };
        Self {
            page: page.max(1) as u64,
            tick: tick.max(1) as f64,
            boot: unix_now() - uptime().unwrap_or(0.0),
            apps: Apps::load(),
            users: HashMap::new(),
            known: HashMap::new(),
            sockets: Sockets::new(),
            round: 0,
            last: None,
            cores: Vec::new(),
            disk_prev: HashMap::new(),
            disk_info: HashMap::new(),
            net_prev: HashMap::new(),
            cpu_fixed: cpu_fixed(),
            mem_fixed: memory_modules(),
            temp: cpu_temp_path(),
            core_temps: core_sensors(Path::new("/sys/class/hwmon"), Path::new("/sys/devices/system/cpu")),
            watch_cores: false,
            host: read("/proc/sys/kernel/hostname").unwrap_or_default(),
            os: os_name(),
            slow_at: None,
            volumes: HashMap::new(),
            sessions: Vec::new(),
            buf: Vec::with_capacity(8192),
        }
    }

    fn cpu(&mut self) -> Cpu {
        let mut c = self.cpu_fixed.clone();
        let stat = read("/proc/stat").unwrap_or_default();
        let now: Vec<(u64, u64)> = stat.lines().take_while(|l| l.starts_with("cpu")).filter_map(parse_cpu_line).collect();
        let pct = |(b0, t0): (u64, u64), (b1, t1): (u64, u64)| percent(b1.saturating_sub(b0), t1.saturating_sub(t0)).min(100.0);
        // Line 0 is the total. A core going offline changes the shape: skip one round.
        let mut usage = now.iter().zip(&self.cores).map(|(n, p)| pct(*p, *n));
        if now.len() == self.cores.len() {
            c.usage = usage.next().unwrap_or(0.0);
            c.cores = usage.collect();
        } else {
            c.cores = vec![0.0; now.len().saturating_sub(1)];
        }
        self.cores = now;
        c.logical = c.cores.len() as u32;
        let mhz: Vec<f32> = (0..c.logical)
            .filter_map(|i| read_num::<f32>(format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq")))
            .collect();
        if !mhz.is_empty() {
            c.mhz = Some(mhz.iter().sum::<f32>() / mhz.len() as f32 / 1000.0);
        }
        c.temp = self.temp.as_ref().and_then(read_num::<f32>).map(|t| t / 1000.0);
        if self.watch_cores && !self.core_temps.is_empty() {
            c.temps = vec![None; c.cores.len()];
        }
        for (sensor, cpus) in self.core_temps.iter().filter(|_| self.watch_cores) {
            let now = read_num::<f32>(sensor).map(|t| t / 1000.0);
            for i in cpus {
                if let Some(t) = c.temps.get_mut(*i) {
                    *t = now;
                }
            }
        }
        c.load = read("/proc/loadavg").and_then(|s| {
            let v: Vec<f32> = s.split(' ').take(3).filter_map(|x| x.parse().ok()).collect();
            v.try_into().ok()
        });
        c.handles = read("/proc/sys/fs/file-nr").and_then(|s| s.split_ascii_whitespace().next()?.parse().ok());
        c.uptime = uptime().unwrap_or(0.0);
        c
    }

    fn mem(&self) -> Mem {
        let text = read("/proc/meminfo").unwrap_or_default();
        let get = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.trim().strip_suffix(" kB")?.parse::<u64>().ok())
                .unwrap_or(0)
                * 1024
        };
        let (total, available) = (get("MemTotal"), get("MemAvailable"));
        Mem {
            total,
            available,
            used: total.saturating_sub(available),
            free: get("MemFree"),
            cached: get("Cached") + get("Buffers") + get("SReclaimable"),
            swap_total: get("SwapTotal"),
            swap_used: get("SwapTotal").saturating_sub(get("SwapFree")),
            committed: get("Committed_AS"),
            commit_limit: get("CommitLimit"),
            ..self.mem_fixed.clone()
        }
    }

    fn disks(&mut self, dt: f64) -> Vec<Disk> {
        let text = read("/proc/diskstats").unwrap_or_default();
        let mut out = Vec::new();
        for line in text.lines() {
            let f: Vec<&str> = line.split_ascii_whitespace().collect();
            let Some(name) = f.get(2) else { continue };
            let virt = ["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"];
            if virt.iter().any(|v| name.starts_with(v)) {
                continue;
            }
            let sys = Path::new("/sys/block").join(name);
            if !sys.exists() {
                continue; // a partition
            }
            let n = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            // reads, sectors read, writes, sectors written, busy ms, summed wait ms
            let now = [n(3), n(5), n(7), n(9), n(12), n(6) + n(10)];
            let prev = self.disk_prev.insert((*name).into(), now).unwrap_or(now);
            let d: [f64; 6] = std::array::from_fn(|i| now[i].saturating_sub(prev[i]) as f64);
            let info = self.disk_info.entry((*name).into()).or_insert_with(|| disk_info(&sys, name));
            let ios = d[0] + d[2];
            out.push(Disk {
                id: (*name).into(),
                model: info.model.clone(),
                kind: Some(info.kind),
                size: read_num::<u64>(sys.join("size")).unwrap_or(0) * SECTOR,
                active: (d[4] / (dt * 1000.0) * 100.0).min(100.0) as f32,
                read: (d[1] * SECTOR as f64 / dt) as f32,
                write: (d[3] * SECTOR as f64 / dt) as f32,
                iops: (ios / dt) as f32,
                latency_ms: (ios > 0.0).then(|| (d[5] / ios) as f32),
                volumes: self.volumes.get(*name).cloned().unwrap_or_default(),
            });
        }
        out
    }

    fn nets(&mut self, dt: f64) -> Vec<Net> {
        let mut addrs = interface_addresses();
        let mut out = Vec::new();
        for dir in list("/sys/class/net") {
            let id = file_name(&dir);
            let up = read(dir.join("operstate")).is_some_and(|s| s == "up" || s == "unknown");
            let kind = if id == "lo" {
                continue;
            } else if dir.join("wireless").exists() {
                "Wi-Fi"
            } else if dir.join("device").exists() {
                "Ethernet"
            } else if dir.join("tun_flags").exists() || read(dir.join("uevent")).is_some_and(|u| u.contains("wireguard")) {
                "VPN"
            } else {
                continue; // bridges and container links repeat traffic that is already counted
            };
            let count = |f: &str| read_num::<u64>(dir.join("statistics").join(f)).unwrap_or(0);
            let now = (count("rx_bytes"), count("tx_bytes"));
            let prev = self.net_prev.insert(id.clone(), now).unwrap_or(now);
            let (ipv4, ipv6) = addrs.remove(&id).unwrap_or_default();
            out.push(Net {
                name: id.clone(),
                kind,
                up,
                rx: (now.0.saturating_sub(prev.0) as f64 / dt) as f32,
                tx: (now.1.saturating_sub(prev.1) as f64 / dt) as f32,
                rx_total: now.0,
                tx_total: now.1,
                link_mbps: read_num::<i64>(dir.join("speed")).filter(|v| *v > 0).map(|v| v as u32),
                ipv4,
                ipv6,
                mac: read(dir.join("address")).filter(|m| !m.is_empty()),
                id,
            });
        }
        out.sort_by(|a, b| (!a.up, &a.id).cmp(&(!b.up, &b.id)));
        out
    }

    fn file(&mut self, path: &str) -> Option<&str> {
        self.buf.clear();
        std::fs::File::open(path).ok()?.read_to_end(&mut self.buf).ok()?;
        std::str::from_utf8(&self.buf).ok()
    }

    fn user(&mut self, uid: u32) -> Str {
        self.users.entry(uid).or_insert_with(|| user_name(uid)).clone()
    }

    fn describe(&mut self, pid: u32, uid: u32, ppid: u32, comm: &str) -> (Str, Str, Str, Str, Option<Str>, ProcKind) {
        let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
            .map(|p| p.to_string_lossy().trim_end_matches(" (deleted)").to_owned())
            .unwrap_or_default();
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let cmd = String::from_utf8_lossy(&raw).trim_end_matches('\0').replace('\0', " ");
        let first = String::from_utf8_lossy(raw.split(|b| *b == 0).next().unwrap_or_default()).into_owned();
        // The kernel cuts names at 15 bytes; recover the rest from the executable.
        let full = [&exe, &first].into_iter().find_map(|p| {
            let base = p.rsplit('/').next()?;
            (comm.len() == 15 && base.starts_with(comm) && !base.contains(' ')).then(|| base.to_owned())
        });
        let exe = if exe.is_empty() && first.starts_with('/') { first } else { exe };
        let app = read(format!("/proc/{pid}/cgroup")).and_then(|c| self.apps.find(&c, &exe));
        let kernel = pid == 2 || ppid == 2;
        let kind = match &app {
            Some(_) => ProcKind::App,
            None if kernel || uid < 1000 || uid == 65534 => ProcKind::System,
            None => ProcKind::Background,
        };
        let name: Str = full.as_deref().unwrap_or(comm).into();
        // Programs without a desktop entry often still have an icon under their own name.
        let icon = app.as_ref().map(|a| a.icon.clone()).filter(|i| !i.is_empty()).unwrap_or_else(|| name.clone());
        (name, exe.into(), icon, cmd.into(), app.map(|a| a.name), kind)
    }

    fn procs(&mut self, dt: f64) -> Vec<Proc> {
        let round = self.round;
        let traffic = self.sockets.poll();
        // SAFETY: no arguments, cannot fail.
        let me = unsafe { libc::geteuid() };
        let capacity = self.tick * dt * f64::from(self.cpu_fixed.logical.max(1));
        let mut out = Vec::with_capacity(self.known.len() + 16);
        for pid in pids() {
            let Ok(uid) = std::fs::metadata(format!("/proc/{pid}")).map(|m| m.uid()) else { continue };
            let Some(st) = self.file(&format!("/proc/{pid}/stat")).and_then(parse_stat) else { continue };
            let shared = self
                .file(&format!("/proc/{pid}/statm"))
                .and_then(|s| s.split(' ').nth(2)?.parse::<u64>().ok())
                .unwrap_or(0);
            let io = if me == 0 || uid == me { self.file(&format!("/proc/{pid}/io")).and_then(parse_io) } else { None };

            let old = self.known.remove(&pid).filter(|k| k.start == st.start);
            let mut k = match old {
                Some(k) if k.comm == st.comm && k.settling == 0 => k,
                old => {
                    let (name, exe, icon, cmd, app, kind) = self.describe(pid, uid, st.ppid, &st.comm);
                    let user = self.user(uid);
                    let settling = old.as_ref().map_or(4, |k| k.settling).saturating_sub(1);
                    let (ticks, io) = match &old {
                        Some(k) => (k.ticks, k.io),
                        // Started since the last round: everything it used is new.
                        None if round > 1 => (0, Some([0; 4])),
                        None => (st.ticks, io),
                    };
                    let comm = st.comm;
                    Known { start: st.start, comm, name, exe, icon, cmd, user, app, kind, ticks, io, settling, seen: round }
                }
            };
            let rate = |now: u64, then: u64| (now.saturating_sub(then) as f64 / dt) as f32;
            let [read, write, reads, writes] = [0, 1, 2, 3].map(|i| Some(rate(io?[i], k.io?[i])));
            out.push(Proc {
                pid,
                ppid: st.ppid,
                start: st.start,
                started: self.boot + st.start as f64 / self.tick,
                name: k.name.clone(),
                app: k.app.clone(),
                kind: k.kind,
                exe: k.exe.clone(),
                icon: k.icon.clone(),
                cmd: k.cmd.clone(),
                user: k.user.clone(),
                state: match st.state {
                    b'R' => ProcState::Running,
                    b'D' => ProcState::DiskWait,
                    b'T' | b't' => ProcState::Suspended,
                    b'Z' | b'X' => ProcState::Zombie,
                    b'I' => ProcState::Idle,
                    _ => ProcState::Sleeping,
                },
                cpu: (st.ticks.saturating_sub(k.ticks) as f64 / capacity * 100.0).min(100.0) as f32,
                mem: st.rss_pages.saturating_sub(shared) * self.page,
                rss: st.rss_pages * self.page,
                virt: st.vsize,
                disk_read: read,
                disk_write: write,
                reads,
                writes,
                net: traffic
                    .as_ref()
                    .filter(|_| me == 0 || uid == me)
                    .map(|t| (t.get(&pid).copied().unwrap_or(0) as f64 / dt) as f32),
                gpu: None,
                threads: st.threads,
                priority: st.priority,
                nice: Some(st.nice),
                cores: affinity(pid, self.cpu_fixed.logical as usize).map(|c| core_names(c).into()),
                handles: None,
                commit: None,
            });
            (k.ticks, k.io, k.seen) = (st.ticks, io, round);
            self.known.insert(pid, k);
        }
        self.known.retain(|_, k| k.seen == round);
        out.sort_unstable_by_key(|p| p.pid);
        out
    }
}

impl Collector for Linux {
    fn watch_cores(&mut self, on: bool) {
        self.watch_cores = on;
    }

    fn sample(&mut self) -> Snapshot {
        self.round += 1;
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(1.0, |l| (now - l).as_secs_f64()).max(0.01);
        if self.slow_at.is_none_or(|t| t.elapsed() > SLOW) {
            self.slow_at = Some(now);
            self.volumes = volumes();
            self.sessions = sessions();
        }
        let mut cpu = self.cpu();
        self.cpu_fixed.logical = cpu.logical;
        self.boot = uptime().map_or(self.boot, |up| boot_time(self.boot, unix_now(), up));
        let disks = self.disks(dt);
        let nets = self.nets(dt);
        let procs = self.procs(dt);
        cpu.processes = procs.len() as u32;
        cpu.threads = procs.iter().map(|p| p.threads).sum();
        Snapshot {
            seq: 0,
            time: unix_now(),
            dt,
            host: self.host.clone(),
            os: self.os.clone(),
            cpu,
            mem: self.mem(),
            disks,
            nets,
            gpus: Vec::new(),
            sessions: self.sessions.clone(),
            procs,
        }
    }
}

/// `(busy, total)` ticks. Guest time is already part of user time.
fn parse_cpu_line(l: &str) -> Option<(u64, u64)> {
    let v: Vec<u64> = l.split_ascii_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
    let total: u64 = v.iter().sum();
    Some((total - v.get(3)? - v.get(4)?, total))
}

fn parse_io(s: &str) -> Option<Io> {
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.trim().parse().ok());
    Some([get("read_bytes:")?, get("write_bytes:")?, get("syscr:")?, get("syscw:")?])
}

/// Which of the `logical` processors a process may run on.
pub fn affinity(pid: u32, logical: usize) -> Option<Vec<bool>> {
    // SAFETY: the kernel fills at most the size it is given; CPU_ISSET bounds-checks.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        let ok = libc::sched_getaffinity(pid as i32, size_of_val(&set), &raw mut set) == 0;
        ok.then(|| (0..logical).map(|i| libc::CPU_ISSET(i, &set)).collect())
    }
}

/// When the computer was started. The clock can be set while Task Winlu runs, but a few hundredths
/// of a second of noise must not move the start times of all programs.
fn boot_time(before: f64, now: f64, uptime: f64) -> f64 {
    let boot = now - uptime;
    if (boot - before).abs() > 1.0 { boot } else { before }
}

fn uptime() -> Option<f64> {
    read("/proc/uptime")?.split(' ').next()?.parse().ok()
}

fn os_name() -> String {
    let rel = read("/etc/os-release").unwrap_or_default();
    let name = rel.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or("Linux").trim_matches('"').to_owned();
    format!("{name}, kernel {}", read("/proc/sys/kernel/osrelease").unwrap_or_default())
}

fn cpu_fixed() -> Cpu {
    let info = read("/proc/cpuinfo").unwrap_or_default();
    let field = |k: &str| info.lines().find(|l| l.starts_with(k)).and_then(|l| Some(l.split_once(':')?.1.trim().to_owned()));
    let cpu0 = Path::new("/sys/devices/system/cpu/cpu0");
    let mut sockets = HashSet::new();
    let mut cores = HashSet::new();
    let mut caches: HashMap<(u32, String), u64> = HashMap::new();
    let mut logical = 0;
    for cpu in list("/sys/devices/system/cpu") {
        if file_name(&cpu).strip_prefix("cpu").and_then(|n| n.parse::<u32>().ok()).is_none() {
            continue;
        }
        logical += 1;
        let topo = |f: &str| read(cpu.join("topology").join(f));
        if let (Some(p), Some(c)) = (topo("physical_package_id"), topo("core_id")) {
            sockets.insert(p.clone());
            cores.insert((p, c));
        }
        for idx in list(cpu.join("cache")) {
            let (Some(level), Some(size)) = (read_num::<u32>(idx.join("level")), read(idx.join("size"))) else { continue };
            let kb = size.trim_end_matches('K').parse::<u64>().unwrap_or(0);
            let key = [read(idx.join("shared_cpu_list")), read(idx.join("type"))].map(Option::unwrap_or_default).concat();
            caches.insert((level, key), kb * 1024);
        }
    }
    let cache = |l: u32| Some(caches.iter().filter(|(k, _)| k.0 == l).map(|(_, v)| v).sum::<u64>()).filter(|v| *v > 0);
    let count = |n: usize| Some(n as u32).filter(|n| *n > 0);
    Cpu {
        model: field("model name").or_else(|| field("Model")).unwrap_or_else(|| "Processor".into()),
        base_mhz: read_num::<f32>(cpu0.join("cpufreq/base_frequency")).map(|k| k / 1000.0),
        physical: count(cores.len()),
        logical,
        sockets: count(sockets.len()),
        l1: cache(1),
        l2: cache(2),
        l3: cache(3),
        ..Cpu::default()
    }
}

/// Module facts that systemd reads from firmware as root and publishes through udev.
fn memory_modules() -> Mem {
    modules(&read("/run/udev/data/+dmi:id").unwrap_or_default())
}

fn modules(text: &str) -> Mem {
    // What systemd writes when the firmware does not know, as in many virtual machines.
    let known = |v: &String| !matches!(v.as_str(), "Unknown" | "Other" | "<OUT OF SPEC>");
    let mut m = Mem::default();
    let (mut used, mut slots) = (0, 0);
    for i in 0..64 {
        let get = |k: &str| {
            text.lines().find_map(|l| l.strip_prefix(&format!("E:MEMORY_DEVICE_{i}_{k}="))).map(str::to_owned)
        };
        if get("LOCATOR").is_none() && get("SIZE").is_none() {
            break;
        }
        slots += 1;
        if get("SIZE").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) == 0 {
            continue;
        }
        used += 1;
        m.speed_mts = m.speed_mts.or(get("CONFIGURED_SPEED_MTS").or(get("SPEED_MTS")).and_then(|s| s.parse().ok()));
        m.form = m.form.take().or(get("FORM_FACTOR").filter(known));
        m.kind = m.kind.take().or(get("TYPE").filter(known));
    }
    m.slots = (slots > 0).then_some((used, slots));
    m
}

/// The sensors of single cores, each with the logical processors that run on its core. Only
/// Intel's have them.
fn core_sensors(sensors: &Path, cpus: &Path) -> Vec<(PathBuf, Vec<usize>)> {
    let mut out = Vec::new();
    for chip in list(sensors).filter(|p| read(p.join("name")).as_deref() == Some("coretemp")) {
        let labels: Vec<(String, PathBuf)> = list(&chip)
            .filter_map(|p| Some((read(&p).filter(|_| file_name(&p).ends_with("_label"))?, p)))
            .collect();
        let Some(package) = labels.iter().find_map(|l| l.0.strip_prefix("Package id ")) else { continue };
        for (label, path) in &labels {
            let Some(core) = label.strip_prefix("Core ") else { continue };
            let runs_there = |i: &usize| {
                let is = |file: &str, v: &str| read(cpus.join(format!("cpu{i}/topology/{file}"))).as_deref() == Some(v);
                is("core_id", core) && is("physical_package_id", package)
            };
            let on: Vec<usize> = (0..).take_while(|i| cpus.join(format!("cpu{i}")).exists()).filter(runs_there).collect();
            if !on.is_empty() {
                out.push((chip.join(file_name(path).replace("_label", "_input")), on));
            }
        }
    }
    out
}

fn cpu_temp_path() -> Option<PathBuf> {
    let chips: Vec<(String, PathBuf)> =
        list("/sys/class/hwmon").filter_map(|p| Some((read(p.join("name"))?, p))).collect();
    let find = |name: &str| chips.iter().find(|c| c.0 == name).map(|c| c.1.clone());
    let dir = ["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"].iter().find_map(|n| find(n))?;
    let labelled = (1..=8).find(|i| {
        read(dir.join(format!("temp{i}_label"))).is_some_and(|l| l.starts_with("Package") || l == "Tctl" || l == "Tdie")
    });
    Some(dir.join(format!("temp{}_input", labelled.unwrap_or(1)))).filter(|p| p.exists())
}

fn disk_info(sys: &Path, name: &str) -> DiskInfo {
    let model = read(sys.join("device/model")).filter(|m| !m.is_empty()).unwrap_or_else(|| name.to_owned());
    let kind = match (name.starts_with("nvme"), read(sys.join("queue/rotational")).as_deref()) {
        (true, _) => "NVMe SSD",
        _ if read(sys.join("removable")).as_deref() == Some("1") => "Removable",
        (_, Some("0")) => "SSD",
        _ => "HDD",
    };
    DiskInfo { model, kind }
}

/// Whole-disk name behind a block device such as `nvme0n1p6` or `dm-0`.
fn parent_disk(dev: &str) -> Option<String> {
    let mut path = std::fs::canonicalize(Path::new("/sys/class/block").join(dev)).ok()?;
    for _ in 0..4 {
        if path.join("partition").exists() {
            path.pop();
        }
        match list(path.join("slaves")).next().and_then(|s| std::fs::canonicalize(s).ok()) {
            Some(below) => path = below,
            None => break,
        }
    }
    Some(file_name(&path))
}

fn volumes() -> HashMap<String, Vec<Volume>> {
    let mut out: HashMap<String, Vec<Volume>> = HashMap::new();
    let mut seen = HashSet::new();
    for line in read("/proc/self/mounts").unwrap_or_default().lines() {
        let mut f = line.split(' ');
        let (Some(dev), Some(mount)) = (f.next(), f.next()) else { continue };
        // Local block devices only: asking a dead network mount for its size would hang.
        if !dev.starts_with("/dev/") || dev.starts_with("/dev/loop") || !seen.insert(dev.to_owned()) {
            continue;
        }
        let Ok(real) = std::fs::canonicalize(dev) else { continue };
        let Some(disk) = parent_disk(&file_name(&real)) else { continue };
        let mount = mount.replace("\\040", " ");
        let Ok(c) = CString::new(mount.as_str()) else { continue };
        // SAFETY: `c` is NUL-terminated and `s` is a writable, zeroed struct.
        let s = unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &raw mut s) != 0 {
                continue;
            }
            s
        };
        let unit = s.f_frsize;
        out.entry(disk).or_default().push(Volume {
            mount,
            total: s.f_blocks * unit,
            used: s.f_blocks.saturating_sub(s.f_bfree) * unit,
        });
    }
    out
}

fn sessions() -> Vec<Session> {
    let ask = |args: &[&str]| {
        let out = Command::new("loginctl").args(args).stdin(Stdio::null()).output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    // Its tables differ from one Ubuntu to the next, and only the newest prints JSON. The first
    // column and `show-session` are the same everywhere.
    let table = ask(&["list-sessions", "--no-legend"]);
    let ids: Vec<&str> = table.lines().filter_map(|l| l.split_ascii_whitespace().next()).collect();
    // Without an ID it would describe itself.
    if ids.is_empty() { Vec::new() } else { read_sessions(&ask(&[&["show-session"], &ids[..]].concat())) }
}

fn read_sessions(text: &str) -> Vec<Session> {
    text.split("\n\n")
        .filter_map(|block| {
            let f: HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once('=')).collect();
            let get = |k: &str| f.get(k).copied().unwrap_or_default();
            // The others belong to the login screen and to systemd itself.
            get("Class").starts_with("user").then(|| Session {
                user: get("Name").into(),
                id: get("Id").into(),
                state: if get("IdleHint") == "yes" { "Idle".into() } else { capital(get("State")) },
                kind: match (get("Seat"), get("TTY")) {
                    ("", "") => "Service manager".into(),
                    ("", tty) => format!("Remote ({tty})"),
                    _ => "Local".into(),
                },
            })
        })
        .collect()
}

fn user_name(uid: u32) -> Str {
    let mut buf = vec![0 as libc::c_char; 4096];
    // SAFETY: all pointers are valid for the call and `buf` outlives the returned strings.
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut res = std::ptr::null_mut();
        if libc::getpwuid_r(uid, &raw mut pw, buf.as_mut_ptr(), buf.len(), &raw mut res) == 0 && !res.is_null() {
            return CStr::from_ptr(pw.pw_name).to_string_lossy().as_ref().into();
        }
    }
    uid.to_string().into()
}

type Addresses = (Vec<String>, Vec<String>);

fn interface_addresses() -> HashMap<String, Addresses> {
    let mut out: HashMap<String, Addresses> = HashMap::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills a linked list that stays valid until freeifaddrs; each
    // address is only cast after checking its family.
    unsafe {
        if libc::getifaddrs(&raw mut head) != 0 {
            return out;
        }
        let mut cur = head;
        while let Some(i) = cur.as_ref() {
            cur = i.ifa_next;
            let Some(sa) = i.ifa_addr.as_ref() else { continue };
            let e = out.entry(CStr::from_ptr(i.ifa_name).to_string_lossy().into_owned()).or_default();
            match i32::from(sa.sa_family) {
                libc::AF_INET => {
                    let a = &*i.ifa_addr.cast::<libc::sockaddr_in>();
                    e.0.push(std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr)).to_string());
                }
                libc::AF_INET6 => {
                    let a = &*i.ifa_addr.cast::<libc::sockaddr_in6>();
                    e.1.push(std::net::Ipv6Addr::from(a.sin6_addr.s6_addr).to_string());
                }
                _ => {}
            }
        }
        libc::freeifaddrs(head);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_times_follow_a_new_clock_but_not_its_noise() {
        assert_eq!(boot_time(1000.0, 1500.02, 500.0), 1000.0);
        assert_eq!(boot_time(1000.0, 1499.98, 500.0), 1000.0);
        assert_eq!(boot_time(20_800.0, 1500.0, 500.0), 1000.0);
        assert_eq!(boot_time(1000.0, 21_300.0, 500.0), 20_800.0);
    }

    #[test]
    fn cpu_line_counts_iowait_as_idle() {
        assert_eq!(parse_cpu_line("cpu0 10 0 5 80 5 0 0 0 3 0"), Some((15, 100)));
        assert_eq!(parse_cpu_line("cpu0 1"), None);
    }

    #[test]
    fn each_logical_processor_finds_the_sensor_of_its_own_core() {
        let root = std::env::temp_dir().join(format!("taskwinlu-sensors-{}", std::process::id()));
        let put = |p: &str, text: &str| {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        };
        // Two sockets. Core numbers have gaps, and both sockets count from 0.
        for (chip, package) in [("hwmon3", 0), ("hwmon7", 1)] {
            put(&format!("hwmon/{chip}/name"), "coretemp\n");
            put(&format!("hwmon/{chip}/temp1_label"), &format!("Package id {package}\n"));
            for (i, core) in [(2, 0), (6, 4)] {
                put(&format!("hwmon/{chip}/temp{i}_label"), &format!("Core {core}\n"));
            }
        }
        put("hwmon/hwmon1/name", "nvme\n");
        for (cpu, core, package) in [(0, 0, 0), (1, 0, 0), (2, 4, 0), (3, 4, 1), (4, 9, 0)] {
            put(&format!("cpu/cpu{cpu}/topology/core_id"), &format!("{core}\n"));
            put(&format!("cpu/cpu{cpu}/topology/physical_package_id"), &format!("{package}\n"));
        }
        let mut found = core_sensors(&root.join("hwmon"), &root.join("cpu"));
        found.sort();
        let want = [("hwmon3/temp2_input", vec![0, 1]), ("hwmon3/temp6_input", vec![2]), ("hwmon7/temp6_input", vec![3])];
        assert_eq!(found, want.map(|(p, cpus)| (root.join("hwmon").join(p), cpus)));
        assert!(core_sensors(&root.join("none"), &root.join("cpu")).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_people_count_as_signed_in() {
        let block = |id: &str, rest: &str| format!("Id={id}\nUser=1000\nName=ada\nRemote=no\n{rest}\n");
        let text = [
            block("2", "Seat=seat0\nTTY=tty2\nClass=user\nState=active\nIdleHint=no"),
            block("3", "Seat=\nTTY=\nClass=manager\nState=active\nIdleHint=no"),
            block("c1", "Seat=seat0\nTTY=tty1\nClass=greeter\nState=online\nIdleHint=no"),
            block("7", "TTY=pts/3\nClass=user\nState=active\nIdleHint=yes"),
            block("8", "Seat=seat0\nTTY=tty4\nClass=user\nState=online\nIdleHint=no"),
        ];
        let all: Vec<_> = read_sessions(&text.join("\n")).into_iter().map(|s| format!("{} {} {}, {}", s.id, s.user, s.state, s.kind)).collect();
        assert_eq!(all, ["2 ada Active, Local", "7 ada Idle, Remote (pts/3)", "8 ada Online, Local"]);
        assert!(read_sessions("").is_empty());
    }

    #[test]
    fn memory_facts_that_the_firmware_does_not_know_stay_empty() {
        let facts = |kind: &str, form: &str| {
            let of = |k: &str, v: &str| format!("E:MEMORY_DEVICE_0_{k}={v}\n");
            let m = modules(&(of("LOCATOR", "DIMM 0") + &of("SIZE", "8589934592") + &of("TYPE", kind) + &of("FORM_FACTOR", form)));
            (m.kind, m.form, m.slots)
        };
        assert_eq!(facts("DDR5", "SODIMM"), (Some("DDR5".into()), Some("SODIMM".into()), Some((1, 1))));
        assert_eq!(facts("Unknown", "Other"), (None, None, Some((1, 1))));
    }

    /// Runs against the real machine: a spinning thread must show up as load.
    #[test]
    fn live_sample_is_plausible() {
        let mut c = Linux::new();
        c.sample();
        let end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
        let s = c.sample();
        let me = s.procs.iter().find(|p| p.pid == std::process::id()).unwrap();
        let one_core = 100.0 / s.cpu.logical as f32;
        assert!(me.cpu > one_core * 0.6, "{} of {one_core}", me.cpu);
        assert!(me.mem > 0 && me.disk_read.is_some());
        assert!(s.cpu.usage > 0.0 && s.cpu.cores.len() == s.cpu.logical as usize);
        assert!(s.mem.total > s.mem.used && s.mem.used > 0);
        assert!(s.procs.iter().any(|p| p.pid == 1));

        assert!(s.cpu.temps.is_empty(), "nobody looks at the cores");
        c.watch_cores(true);
        let temps = c.sample().cpu.temps;
        // A virtual machine and most processors of AMD have no sensors for single cores.
        assert_eq!(temps.len(), if c.core_temps.is_empty() { 0 } else { s.cpu.cores.len() });
        assert!(temps.iter().flatten().all(|t| (1.0..130.0).contains(t)), "{temps:?}");
    }
}
