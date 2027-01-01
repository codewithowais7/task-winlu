//! Periodic sampling through NT system information, PDH and IP Helper.

use super::pdh::{Counter, Query, values};
use super::registry::Key;
use super::sensor;
use super::sockets::Sockets;
use super::{Handle, afterburner, from_ptr, is_admin, narrow, wide};
use crate::platform::{Collector, smbios};
use crate::telemetry::engine::unix_now;
use crate::telemetry::model::*;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::NetworkManagement::Ndis::*;
use windows_sys::Win32::Networking::WinSock::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SYSTEM_PROCESSES: i32 = 5;
const PROCESSOR_TIMES: i32 = 8;
const COMMAND_LINE: i32 = 60;
const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
/// 100 ns units between 1601 and 1970.
const EPOCH: i64 = 116_444_736_000_000_000;

/// `SYSTEM_PROCESS_INFORMATION` with the fields Microsoft leaves unnamed.
#[repr(C)]
struct RawProcess {
    next: u32,
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    thread_peak: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name: UNICODE_STRING,
    priority: i32,
    pid: usize,
    ppid: usize,
    handles: u32,
    session: u32,
    unique: usize,
    virtual_peak: usize,
    virtual_size: usize,
    page_faults: u32,
    working_set_peak: usize,
    working_set: usize,
    quotas: [usize; 4],
    pagefile: usize,
    pagefile_peak: usize,
    private_pages: usize,
    operations: [i64; 3],
    read: i64,
    written: i64,
    other: i64,
}

#[repr(C)]
struct RawThread {
    times: [i64; 3],
    wait: u32,
    start: usize,
    id: [usize; 2],
    priority: i32,
    base: i32,
    switches: u32,
    state: u32,
    reason: u32,
}

struct Known {
    start: u64,
    name: Str,
    exe: Str,
    cmd: Str,
    user: Str,
    ticks: i64,
    /// Bytes read and written, and how often.
    io: [i64; 4],
    cores: Option<Str>,
    seen: u64,
}

struct DiskInfo {
    model: String,
    kind: Option<&'static str>,
    size: u64,
}

pub struct Windows {
    admin: bool,
    round: u64,
    last: Option<Instant>,
    known: HashMap<u32, Known>,
    /// Executable path to the product name in its version resource.
    titles: HashMap<Str, Option<Str>>,
    sockets: Sockets,
    temp: sensor::Watch,
    watch_cores: bool,
    cores: Vec<(i64, i64)>,
    net_prev: HashMap<String, (u64, u64)>,
    disk_info: HashMap<String, DiskInfo>,
    cpu_fixed: Cpu,
    mem_fixed: Mem,
    host: String,
    os: String,
    query: Option<Query>,
    performance: Option<Counter>,
    paging: Option<Counter>,
    /// Memory that holds cached data and can be handed out at once.
    standby: [Option<Counter>; 3],
    disk: [Option<Counter>; 5],
    buf: Vec<u64>,
}

impl Windows {
    pub fn new() -> Self {
        let query = Query::new();
        let add = |p: &str| query.as_ref()?.add(p);
        let s = Self {
            admin: is_admin(),
            round: 0,
            last: None,
            known: HashMap::new(),
            titles: HashMap::new(),
            sockets: Sockets::default(),
            temp: sensor::Watch::start(),
            watch_cores: false,
            cores: Vec::new(),
            net_prev: HashMap::new(),
            disk_info: HashMap::new(),
            cpu_fixed: cpu_fixed(),
            mem_fixed: memory_modules(),
            host: std::env::var("COMPUTERNAME").unwrap_or_default(),
            os: os_name(),
            performance: add(r"\Processor Information(_Total)\% Processor Performance"),
            paging: add(r"\Paging File(_Total)\% Usage"),
            standby: [
                add(r"\Memory\Standby Cache Core Bytes"),
                add(r"\Memory\Standby Cache Normal Priority Bytes"),
                add(r"\Memory\Standby Cache Reserve Bytes"),
            ],
            disk: [
                add(r"\PhysicalDisk(*)\% Idle Time"),
                add(r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
                add(r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
                add(r"\PhysicalDisk(*)\Disk Transfers/sec"),
                add(r"\PhysicalDisk(*)\Avg. Disk sec/Transfer"),
            ],
            query,
            buf: vec![0; 64 * 1024],
        };
        if let Some(q) = &s.query {
            q.collect();
        }
        s
    }

    fn cpu(&mut self) -> Cpu {
        let mut c = self.cpu_fixed.clone();
        let mut raw = vec![[0i64; 6]; 1024]; // SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION
        let mut n = 0;
        // SAFETY: the buffer length is passed along.
        let ok = unsafe {
            NtQuerySystemInformation(PROCESSOR_TIMES, raw.as_mut_ptr().cast(), size_of_val(&*raw) as u32, &raw mut n)
        };
        raw.truncate(if ok >= 0 { n as usize / 48 } else { 0 });
        // Kernel time includes idle time.
        let now: Vec<(i64, i64)> = raw.iter().map(|r| (r[1] + r[2] - r[0], r[1] + r[2])).collect();
        if now.len() == self.cores.len() {
            let d: Vec<(u64, u64)> = now
                .iter()
                .zip(&self.cores)
                .map(|(n, p)| ((n.0 - p.0).max(0) as u64, (n.1 - p.1).max(0) as u64))
                .collect();
            c.cores = d.iter().map(|(b, t)| percent(*b, *t).min(100.0)).collect();
            c.usage = percent(d.iter().map(|x| x.0).sum(), d.iter().map(|x| x.1).sum()).min(100.0);
        } else {
            c.cores = vec![0.0; now.len()];
        }
        self.cores = now;
        c.logical = c.cores.len() as u32;
        c.mhz = self
            .performance
            .as_ref()
            .and_then(Counter::value)
            .zip(c.base_mhz)
            .filter(|(p, _)| *p > 0.0)
            .map(|(p, base)| base * p as f32 / 100.0);
        // The ACPI thermal zones of Windows are no way out where this is empty: they are not the
        // processor, and on many computers they never change.
        let temp = self.temp.latest();
        c.temp = temp.unwrap_or_default();
        c.temp_locked = temp.is_err();
        if self.watch_cores {
            c.temps = afterburner::core_temps(c.cores.len());
        }
        // SAFETY: no preconditions.
        c.uptime = unsafe { GetTickCount64() } as f64 / 1000.0;
        c
    }

    fn mem(&self, cpu: &mut Cpu) -> Mem {
        let mut s = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let mut p = PERFORMANCE_INFORMATION::default();
        // SAFETY: both structs carry their own size.
        unsafe {
            GlobalMemoryStatusEx(&raw mut s);
            if GetPerformanceInfo(&raw mut p, size_of_val(&p) as u32) != 0 {
                cpu.handles = Some(u64::from(p.HandleCount));
            }
        }
        let page = p.PageSize as u64;
        let limit = p.CommitLimit as u64 * page;
        let swap_total = limit.saturating_sub(s.ullTotalPhys);
        let paged = self.paging.as_ref().and_then(Counter::value).unwrap_or(0.0);
        // `SystemCache` of GetPerformanceInfo can be off by a gigabyte. It is only the fallback.
        let standby: Option<f64> = self.standby.iter().map(|c| c.as_ref()?.value()).sum();
        let cached = standby.map_or(p.SystemCache as u64 * page, |v| v as u64).min(s.ullAvailPhys);
        Mem {
            total: s.ullTotalPhys,
            available: s.ullAvailPhys,
            used: s.ullTotalPhys.saturating_sub(s.ullAvailPhys),
            free: s.ullAvailPhys - cached,
            cached,
            swap_total,
            swap_used: (swap_total as f64 * paged / 100.0) as u64,
            committed: p.CommitTotal as u64 * page,
            commit_limit: limit,
            ..self.mem_fixed.clone()
        }
    }

    fn disks(&mut self) -> Vec<Disk> {
        let [idle, read, write, ops, latency] = self.disk.each_ref().map(|c| values(c.as_ref()));
        let find = |v: &[(String, f64)], k: &str| v.iter().find(|e| e.0 == k).map_or(0.0, |e| e.1);
        idle.iter()
            .filter(|(name, _)| name != "_Total")
            .map(|(name, idle)| {
                // Instances look like "0 C: D:".
                let mut parts = name.split(' ');
                let number = parts.next().unwrap_or_default();
                let info = self.disk_info.entry(number.into()).or_insert_with(|| disk_info(number));
                let iops = find(&ops, name);
                Disk {
                    id: number.into(),
                    model: info.model.clone(),
                    kind: info.kind,
                    size: info.size,
                    active: (100.0 - idle).clamp(0.0, 100.0) as f32,
                    read: find(&read, name) as f32,
                    write: find(&write, name) as f32,
                    iops: iops as f32,
                    latency_ms: (iops > 0.0).then(|| (find(&latency, name) * 1000.0) as f32),
                    volumes: parts.filter_map(volume).collect(),
                }
            })
            .collect()
    }

    fn nets(&mut self, dt: f64) -> Vec<Net> {
        let addrs = interface_addresses();
        let mut out = Vec::new();
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        // SAFETY: on success the table holds NumEntries rows and stays valid until freed.
        unsafe {
            if GetIfTable2(&raw mut table) != 0 {
                return out;
            }
            for r in std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                let (hardware, filter) = (flags & 1 != 0, flags & 2 != 0);
                let up = r.OperStatus == IfOperStatusUp;
                let Some(kind) = adapter_kind(r.Type, hardware, filter, r.OperStatus) else { continue };
                let id = format!("{:08x}{:04x}", r.InterfaceGuid.data1, r.InterfaceGuid.data2);
                let now = (r.InOctets, r.OutOctets);
                let prev = self.net_prev.insert(id.clone(), now).unwrap_or(now);
                let (ipv4, ipv6) = addrs.get(&r.InterfaceIndex).cloned().unwrap_or_default();
                let mac = &r.PhysicalAddress[..(r.PhysicalAddressLength as usize).min(32)];
                out.push(Net {
                    id,
                    name: narrow(&r.Alias),
                    kind,
                    up,
                    rx: (now.0.saturating_sub(prev.0) as f64 / dt) as f32,
                    tx: (now.1.saturating_sub(prev.1) as f64 / dt) as f32,
                    rx_total: now.0,
                    tx_total: now.1,
                    link_mbps: Some(r.ReceiveLinkSpeed)
                        .filter(|s| up && *s != 0 && *s != u64::MAX)
                        .map(|s| (s / 1_000_000) as u32),
                    ipv4,
                    ipv6,
                    mac: (!mac.is_empty())
                        .then(|| mac.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")),
                });
            }
            FreeMibTable(table.cast());
        }
        out.sort_by(|a, b| (!a.up, &a.name).cmp(&(!b.up, &b.name)));
        out
    }

    fn procs(&mut self, dt: f64) -> Vec<Proc> {
        let mut n = 0;
        loop {
            let size = (self.buf.len() * 8) as u32;
            // SAFETY: the buffer length is passed along; u64 elements give enough alignment.
            let r = unsafe { NtQuerySystemInformation(SYSTEM_PROCESSES, self.buf.as_mut_ptr().cast(), size, &raw mut n) };
            if r == LENGTH_MISMATCH && self.buf.len() < 16 << 20 {
                self.buf.resize(n as usize / 8 + 16 * 1024, 0);
                continue;
            }
            if r < 0 {
                return Vec::new();
            }
            break;
        }
        let round = self.round;
        let traffic = self.admin.then(|| self.sockets.poll());
        let capacity = dt * 1e7 * f64::from(self.cpu_fixed.logical.max(1));
        let mut out = Vec::new();
        let buf = std::mem::take(&mut self.buf);
        let mut offset = 0;
        loop {
            // SAFETY: the kernel wrote a chain of these records into `buf`; `next` leads to
            // the following record, and `threads` thread records follow each one.
            let (p, threads, image) = unsafe {
                let p = &*buf.as_ptr().cast::<u8>().add(offset).cast::<RawProcess>();
                let threads = std::slice::from_raw_parts((&raw const *p).add(1).cast::<RawThread>(), p.threads as usize);
                let image = if p.name.Buffer.is_null() {
                    String::new()
                } else {
                    String::from_utf16_lossy(std::slice::from_raw_parts(p.name.Buffer, p.name.Length as usize / 2))
                };
                (p, threads, image)
            };
            let pid = p.pid as u32;
            if pid != 0 {
                let start = p.created as u64;
                let ticks = p.user + p.kernel;
                let io = [p.read, p.written, p.operations[0], p.operations[1]];
                let old = self.known.remove(&pid).filter(|k| k.start == start);
                let mut k = old.unwrap_or_else(|| {
                    let (exe, cmd, user) = describe(pid);
                    let name = if image.is_empty() { "System".into() } else { image.as_str().into() };
                    let fresh = round > 1;
                    let (ticks, io) = if fresh { (0, [0; 4]) } else { (ticks, io) };
                    Known { start, name, exe: exe.into(), cmd: cmd.into(), user: user.into(), ticks, io, cores: affinity(pid), seen: round }
                });
                // It rarely changes and needs a handle, so each process is asked every fifth time.
                if (round + u64::from(pid / 4)) % 5 == 0 {
                    k.cores = affinity(pid);
                }
                let [read, write, reads, writes] = [0, 1, 2, 3].map(|i| Some(((io[i] - k.io[i]).max(0) as f64 / dt) as f32));
                // State 5 is "waiting", wait reason 5 is "suspended".
                let suspended = !threads.is_empty() && threads.iter().all(|t| t.state == 5 && t.reason == 5);
                out.push(Proc {
                    pid,
                    ppid: p.ppid as u32,
                    start,
                    started: (p.created - EPOCH) as f64 / 1e7,
                    name: k.name.clone(),
                    app: None,
                    kind: base_kind(p.session, &k.name),
                    exe: k.exe.clone(),
                    icon: k.exe.clone(),
                    cmd: k.cmd.clone(),
                    user: k.user.clone(),
                    state: if suspended { ProcState::Suspended } else { ProcState::Running },
                    cpu: ((ticks - k.ticks).max(0) as f64 / capacity * 100.0).min(100.0) as f32,
                    mem: p.private_working_set as u64,
                    rss: p.working_set as u64,
                    virt: p.virtual_size as u64,
                    disk_read: read,
                    disk_write: write,
                    reads,
                    writes,
                    net: traffic.as_ref().map(|t| (t.get(&pid).copied().unwrap_or(0) as f64 / dt) as f32),
                    gpu: None,
                    threads: p.threads,
                    priority: p.priority,
                    nice: None,
                    cores: k.cores.clone(),
                    handles: Some(p.handles),
                    commit: Some(p.pagefile as u64),
                });
                (k.ticks, k.io, k.seen) = (ticks, io, round);
                self.known.insert(pid, k);
            }
            if p.next == 0 {
                break;
            }
            offset += p.next as usize;
        }
        self.buf = buf;
        self.known.retain(|_, k| k.seen == round);
        self.assign_apps(&mut out);
        out.sort_unstable_by_key(|p| p.pid);
        out
    }

    /// A program with a visible window is an app, together with its helper processes.
    fn assign_apps(&mut self, procs: &mut [Proc]) {
        let windows: HashSet<u32> = app_windows().into_iter().map(|w| w.1).collect();
        let with_window: HashSet<Str> =
            procs.iter().filter(|p| windows.contains(&p.pid) && !p.exe.is_empty()).map(|p| p.exe.clone()).collect();
        let begin = Instant::now();
        // Programs with a window first: their names may not wait.
        for in_front in [true, false] {
            for p in procs.iter_mut().filter(|p| !p.exe.is_empty() && with_window.contains(&p.exe) == in_front) {
                if !in_front && begin.elapsed() > NAMING && !self.titles.contains_key(&p.exe) {
                    continue;
                }
                let title = self.titles.entry(p.exe.clone()).or_insert_with(|| description(&p.exe).map(Into::into)).clone();
                if in_front {
                    p.app = Some(title.unwrap_or_else(|| p.name.clone()));
                    p.kind = ProcKind::App;
                } else {
                    p.app = title;
                }
            }
        }
    }
}

impl Collector for Windows {
    fn watch_cores(&mut self, on: bool) {
        self.watch_cores = on;
    }

    fn sample(&mut self) -> Snapshot {
        self.round += 1;
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(1.0, |l| (now - l).as_secs_f64()).max(0.01);
        if let Some(q) = &self.query {
            q.collect();
        }
        let mut cpu = self.cpu();
        self.cpu_fixed.logical = cpu.logical;
        let mem = self.mem(&mut cpu);
        let disks = self.disks();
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
            mem,
            disks,
            nets,
            gpus: Vec::new(),
            sessions: sessions(),
            procs,
        }
    }
}

/// What to call a network interface, or `None` for one that is not worth showing.
fn adapter_kind(kind: u32, hardware: bool, filter: bool, status: IF_OPER_STATUS) -> Option<&'static str> {
    // Windows remembers every USB adapter and phone that was ever plugged in as "not present".
    if filter || status == IfOperStatusNotPresent {
        return None;
    }
    match kind {
        IF_TYPE_IEEE80211 if hardware => Some("Wi-Fi"),
        IF_TYPE_ETHERNET_CSMACD if hardware => Some("Ethernet"),
        IF_TYPE_PPP | IF_TYPE_PROP_VIRTUAL if status == IfOperStatusUp => Some("VPN"),
        _ => None,
    }
}

/// Session 0 holds the services. Windows also runs a few of its own processes in every
/// user's session, and ending one of those signs the user out or worse.
fn base_kind(session: u32, name: &str) -> ProcKind {
    let own = ["csrss.exe", "winlogon.exe", "dwm.exe", "fontdrvhost.exe", "LogonUI.exe"];
    if session == 0 || own.iter().any(|n| n.eq_ignore_ascii_case(name)) { ProcKind::System } else { ProcKind::Background }
}

/// The processors a process may run on, as far as the current rights allow.
fn affinity(pid: u32) -> Option<Str> {
    let (mut mask, mut system) = (0usize, 0usize);
    // SAFETY: the handle is owned here, and both outputs are live locals.
    let ok = unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        !h.0.is_null() && GetProcessAffinityMask(h.0, &raw mut mask, &raw mut system) != 0
    };
    // A process in several processor groups has no mask.
    (ok && mask != 0).then(|| core_names((0..usize::BITS - system.leading_zeros()).map(|i| mask >> i & 1 == 1)).into())
}

/// Executable, command line and account, as far as the current rights allow.
fn describe(pid: u32) -> (String, String, String) {
    // SAFETY: the handle is owned here and every buffer is passed with its own length.
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if h.0.is_null() {
            return Default::default();
        }
        let mut path = vec![0u16; 32768];
        let mut n = path.len() as u32;
        let ok = QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, path.as_mut_ptr(), &raw mut n);
        let exe = if ok != 0 { String::from_utf16_lossy(&path[..n as usize]) } else { String::new() };

        let mut buf = vec![0u64; 8200];
        let size = (buf.len() * 8) as u32;
        let ok = NtQueryInformationProcess(h.0, COMMAND_LINE, buf.as_mut_ptr().cast(), size, &raw mut n);
        let s = &*buf.as_ptr().cast::<UNICODE_STRING>();
        let cmd = if ok >= 0 && !s.Buffer.is_null() {
            String::from_utf16_lossy(std::slice::from_raw_parts(s.Buffer, s.Length as usize / 2))
        } else {
            String::new()
        };
        (exe, cmd, account(h.0).map(|a| a.1).unwrap_or_default())
    }
}

/// The domain or computer, and the name there.
///
/// # Safety
/// `process` must be a live process handle.
pub unsafe fn account(process: HANDLE) -> Option<(String, String)> {
    // SAFETY: the token is owned here; the SID points into `buf`, which outlives its use.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &raw mut token) == 0 {
            return None;
        }
        let token = Handle(token);
        let mut buf = [0u64; 64];
        let mut n = 0;
        if GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), 512, &raw mut n) == 0 {
            return None;
        }
        let sid = (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let (mut name, mut domain) = ([0u16; 257], [0u16; 257]);
        let (mut a, mut b, mut kind) = (257, 257, 0);
        let ok = LookupAccountSidW(
            std::ptr::null(),
            sid,
            name.as_mut_ptr(),
            &raw mut a,
            domain.as_mut_ptr(),
            &raw mut b,
            &raw mut kind,
        );
        (ok != 0).then(|| (narrow(&domain), narrow(&name)))
    }
}

/// Whether the user would call this top-level window an open program.
fn is_app_window(w: HWND) -> bool {
    // SAFETY: every call accepts any window handle, even a stale one.
    unsafe {
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
        // The shell window is the desktop, which has the title "Program Manager".
        w != GetShellWindow()
            && IsWindowVisible(w) != 0
            && cloaked == 0
            && GetWindow(w, GW_OWNER).is_null()
            && GetWindowTextLengthW(w) > 0
    }
}

/// The windows of open programs, the one in front first, and the processes behind them.
pub fn app_windows() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn each(w: HWND, out: LPARAM) -> i32 {
        // SAFETY: `out` is the list passed below, and EnumWindows returns before it is dropped.
        unsafe {
            if is_app_window(w) {
                let mut pid = 0;
                GetWindowThreadProcessId(w, &raw mut pid);
                (*(out as *mut Vec<(HWND, u32)>)).push((w, pid));
            }
        }
        1
    }
    let mut all = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), (&raw mut all) as LPARAM) };
    all
}

/// Reading names from many files at once takes a while on a slow disk. After this much time the
/// rest waits for the next round.
const NAMING: Duration = Duration::from_millis(60);

/// `FileDescription` from an executable's version resource, e.g. "Google Chrome".
fn description(exe: &str) -> Option<String> {
    let path = wide(exe);
    // SAFETY: the resource block outlives the pointers that VerQueryValueW returns into it.
    unsafe {
        let n = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        if n == 0 {
            return None;
        }
        let mut data = vec![0u8; n as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, n, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut p = std::ptr::null_mut();
        let mut len = 0;
        let query = |key: &str, p: *mut *mut core::ffi::c_void, len: *mut u32| {
            VerQueryValueW(data.as_ptr().cast(), wide(key).as_ptr(), p, len) != 0
        };
        if !query(r"\VarFileInfo\Translation", &raw mut p, &raw mut len) || len < 4 {
            return None;
        }
        let [lang, page] = p.cast::<[u16; 2]>().read_unaligned();
        let key = format!(r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription");
        if !query(&key, &raw mut p, &raw mut len) || len == 0 {
            return None;
        }
        let text = narrow(std::slice::from_raw_parts(p.cast::<u16>(), len as usize));
        Some(text.trim().to_owned()).filter(|t| !t.is_empty())
    }
}

fn sessions() -> Vec<Session> {
    let mut out = Vec::new();
    let mut list: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut n = 0;
    // SAFETY: on success `list` holds `n` entries until it is freed; so does each string.
    unsafe {
        if WTSEnumerateSessionsW(std::ptr::null_mut(), 0, 1, &raw mut list, &raw mut n) == 0 {
            return out;
        }
        for s in std::slice::from_raw_parts(list, n as usize) {
            let mut name = std::ptr::null_mut();
            let mut len = 0;
            if WTSQuerySessionInformationW(std::ptr::null_mut(), s.SessionId, WTSUserName, &raw mut name, &raw mut len) == 0 {
                continue;
            }
            let user = from_ptr(name);
            WTSFreeMemory(name.cast());
            if user.is_empty() {
                continue;
            }
            let station = from_ptr(s.pWinStationName);
            out.push(Session {
                user,
                id: s.SessionId.to_string(),
                state: [(WTSActive, "Active"), (WTSDisconnected, "Disconnected"), (WTSIdle, "Idle")]
                    .iter()
                    .find(|x| x.0 == s.State)
                    .map_or("Connected", |x| x.1)
                    .into(),
                kind: if station.starts_with("RDP") { "Remote desktop".into() } else { "Local".into() },
            });
        }
        WTSFreeMemory(list.cast());
    }
    out
}

fn volume(letter: &str) -> Option<Volume> {
    let (mut free, mut total, mut all_free) = (0, 0, 0);
    let root = wide(&format!("{letter}\\"));
    // SAFETY: the string outlives the call and all outputs are live locals.
    let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &raw mut free, &raw mut total, &raw mut all_free) };
    (ok != 0).then(|| Volume { mount: letter.into(), total, used: total.saturating_sub(all_free) })
}

fn disk_info(number: &str) -> DiskInfo {
    const GEOMETRY: u32 = 0x0007_00A0; // IOCTL_DISK_GET_DRIVE_GEOMETRY_EX
    const PROPERTY: u32 = 0x002D_1400; // IOCTL_STORAGE_QUERY_PROPERTY
    let mut info = DiskInfo { model: format!("Disk {number}"), kind: None, size: 0 };
    let path = wide(&format!(r"\\.\PhysicalDrive{number}"));
    // SAFETY: opened without data access, which needs no admin rights; the handle is owned.
    let h = unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        Handle(CreateFileW(path.as_ptr(), 0, share, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()))
    };
    if h.0 == INVALID_HANDLE_VALUE {
        return info;
    }
    let ask = |code: u32, input: &[u32]| -> Vec<u8> {
        let mut out = vec![0u8; 1024];
        let mut n = 0;
        // SAFETY: both buffers are passed with their own lengths.
        let ok = unsafe {
            let (i, len) = (input.as_ptr().cast(), size_of_val(input) as u32);
            DeviceIoControl(h.0, code, i, len, out.as_mut_ptr().cast(), 1024, &raw mut n, std::ptr::null_mut())
        };
        out.truncate(if ok != 0 { n as usize } else { 0 });
        out
    };
    if let Some(b) = ask(GEOMETRY, &[]).get(24..32) {
        info.size = u64::from_le_bytes(b.try_into().unwrap_or_default());
    }
    // STORAGE_PROPERTY_QUERY { property, type, padding }: 0 = device, 7 = seek penalty
    let d = ask(PROPERTY, &[0, 0, 0]);
    let word = |o: usize| d.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let model: Vec<u8> =
        d.iter().skip(word(16) as usize).take_while(|c| **c != 0).copied().collect();
    if word(16) != 0 && !model.is_empty() {
        info.model = String::from_utf8_lossy(&model).trim().to_owned();
    }
    let seek = ask(PROPERTY, &[7, 0, 0]).get(8).copied();
    info.kind = match (word(28), seek) {
        (17, _) => Some("NVMe SSD"),
        (7, _) => Some("USB"),
        (_, Some(0)) => Some("SSD"),
        (_, Some(_)) => Some("HDD"),
        _ => None,
    };
    info
}

type Addresses = (Vec<String>, Vec<String>);

fn interface_addresses() -> HashMap<u32, Addresses> {
    let mut out: HashMap<u32, Addresses> = HashMap::new();
    let mut size = 32 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    // SAFETY: the list lives inside `buf`; each address is cast only after its family check.
    unsafe {
        for _ in 0..3 {
            buf.resize(size as usize / 8 + 1, 0);
            let r = GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, std::ptr::null(), buf.as_mut_ptr().cast(), &raw mut size);
            match r {
                ERROR_SUCCESS => break,
                ERROR_BUFFER_OVERFLOW => continue,
                _ => return out,
            }
        }
        let mut a = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while let Some(adapter) = a.as_ref() {
            let index = match adapter.Anonymous1.Anonymous.IfIndex {
                0 => adapter.Ipv6IfIndex,
                i => i,
            };
            let e = out.entry(index).or_default();
            let mut u = adapter.FirstUnicastAddress;
            while let Some(addr) = u.as_ref() {
                let sa = addr.Address.lpSockaddr;
                match (*sa).sa_family {
                    AF_INET => {
                        let v = (*sa.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr;
                        e.0.push(std::net::Ipv4Addr::from(u32::from_be(v)).to_string());
                    }
                    AF_INET6 => {
                        let v = (*sa.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte;
                        e.1.push(std::net::Ipv6Addr::from(v).to_string());
                    }
                    _ => {}
                }
                u = addr.Next;
            }
            a = adapter.Next;
        }
    }
    out
}

fn cpu_fixed() -> Cpu {
    let key = Key::open(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let mut c = Cpu {
        model: key.as_ref().and_then(|k| k.string("ProcessorNameString")).map_or("Processor".into(), |s| s.trim().into()),
        base_mhz: nominal_mhz().map(|m| m as f32),
        ..Cpu::default()
    };
    let mut size = 0;
    // SAFETY: the first call reports the size, the second fills a buffer of that size.
    let data: Vec<u8> = unsafe {
        GetLogicalProcessorInformationEx(RelationAll, std::ptr::null_mut(), &raw mut size);
        let mut b = vec![0u64; size as usize / 8 + 1];
        if GetLogicalProcessorInformationEx(RelationAll, b.as_mut_ptr().cast(), &raw mut size) == 0 {
            return c;
        }
        b.iter().flat_map(|v| v.to_ne_bytes()).take(size as usize).collect()
    };
    let (mut cores, mut sockets, mut cache) = (0, 0, [0u64; 4]);
    let word = |r: &[u8], o: usize| r.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut rest = &data[..];
    while rest.len() >= 8 {
        let len = word(rest, 4) as usize;
        if len < 8 || len > rest.len() {
            break;
        }
        let kind = word(rest, 0) as i32;
        if kind == RelationProcessorCore {
            cores += 1;
        } else if kind == RelationProcessorPackage {
            sockets += 1;
        } else if kind == RelationCache && rest.get(8).is_some_and(|l| (1..=3).contains(l)) {
            // CACHE_RELATIONSHIP { level: u8, associativity: u8, line: u16, size: u32, .. }
            cache[rest[8] as usize] += u64::from(word(rest, 12));
        }
        rest = &rest[len..];
    }
    let some = |v: u64| Some(v).filter(|v| *v > 0);
    c.physical = some(cores).map(|v| v as u32);
    c.sockets = some(sockets).map(|v| v as u32);
    [c.l1, c.l2, c.l3] = [some(cache[1]), some(cache[2]), some(cache[3])];
    c
}

/// The clock that Windows' performance percentage refers to. The registry's `~MHz` is the
/// speed of the time stamp counter instead, which differs on newer processors.
fn nominal_mhz() -> Option<u32> {
    // PROCESSOR_POWER_INFORMATION { number, max MHz, current MHz, limit, idle states }
    let mut info = vec![[0u32; 6]; 1024];
    // SAFETY: the buffer is passed with its own length; there is no input.
    let r = unsafe {
        CallNtPowerInformation(ProcessorInformation, std::ptr::null(), 0, info.as_mut_ptr().cast(), size_of_val(&*info) as u32)
    };
    info.iter().map(|i| i[1]).max().filter(|m| r == 0 && *m > 0)
}

fn memory_modules() -> Mem {
    let provider = u32::from_be_bytes(*b"RSMB");
    // SAFETY: the first call reports the size, the second fills a buffer of that size.
    let raw = unsafe {
        let n = GetSystemFirmwareTable(provider, 0, std::ptr::null_mut(), 0);
        let mut b = vec![0u8; n as usize];
        GetSystemFirmwareTable(provider, 0, b.as_mut_ptr(), n);
        b
    };
    let m = smbios::memory(raw.get(8..).unwrap_or_default());
    Mem {
        speed_mts: m.speed,
        form: m.form,
        kind: m.kind,
        slots: (m.slots > 0).then_some((m.used, m.slots)),
        ..Mem::default()
    }
}

fn os_name() -> String {
    let Some(k) = Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else {
        return "Windows".into();
    };
    let build = k.string("CurrentBuild").unwrap_or_default();
    let mut name = k.string("ProductName").unwrap_or_else(|| "Windows".into());
    // Windows 11 still calls itself 10 in this value.
    if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
        name = name.replace("Windows 10", "Windows 11");
    }
    format!("{name} {}, build {build}", k.string("DisplayVersion").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_layouts_match_windows() {
        assert_eq!((size_of::<RawProcess>(), size_of::<RawThread>()), (256, 80));
    }

    #[test]
    fn live_sample_is_plausible() {
        let mut c = Windows::new();
        c.sample();
        let end = Instant::now() + std::time::Duration::from_millis(500);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
        let s = c.sample();
        let me = s.procs.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.cpu > 0.0 && !me.exe.is_empty() && !me.cmd.is_empty() && !me.user.is_empty());
        assert!(me.handles > Some(0) && me.commit > Some(0) && me.cores.is_some());
        assert!(s.mem.total > s.mem.used && s.cpu.logical > 0);
        assert!(s.mem.cached > 0 && s.mem.cached + s.mem.free == s.mem.available);
        assert!(s.cpu.temp.is_none_or(|t| (1.0..125.0).contains(&t)), "{:?}", s.cpu.temp);
    }

    #[test]
    fn unplugged_adapters_are_not_listed() {
        let kind = |k, hardware, status| adapter_kind(k, hardware, false, status);
        assert_eq!(kind(IF_TYPE_IEEE80211, true, IfOperStatusUp), Some("Wi-Fi"));
        assert_eq!(kind(IF_TYPE_ETHERNET_CSMACD, true, IfOperStatusDown), Some("Ethernet"));
        // A phone that once shared its connection over USB stays in the table for ever.
        assert_eq!(kind(IF_TYPE_ETHERNET_CSMACD, true, IfOperStatusNotPresent), None);
        assert_eq!(kind(IF_TYPE_ETHERNET_CSMACD, false, IfOperStatusUp), None);
        assert_eq!(kind(IF_TYPE_PPP, false, IfOperStatusUp), Some("VPN"));
        assert_eq!(adapter_kind(IF_TYPE_IEEE80211, true, true, IfOperStatusUp), None);
    }

    #[test]
    fn windows_own_session_processes_count_as_system() {
        assert_eq!(base_kind(0, "svchost.exe"), ProcKind::System);
        assert_eq!(base_kind(1, "winlogon.exe"), ProcKind::System);
        assert_eq!(base_kind(1, "CSRSS.EXE"), ProcKind::System);
        assert_eq!(base_kind(1, "notepad.exe"), ProcKind::Background);
    }

    #[test]
    fn the_desktop_is_not_an_app_window() {
        // SAFETY: no preconditions; null when no shell runs, e.g. on a build server.
        let shell = unsafe { GetShellWindow() };
        assert!(shell.is_null() || !is_app_window(shell));
    }
}
