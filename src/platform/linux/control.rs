//! Process control, systemd services and autostart entries.

use super::desktop::parse_entry;
use super::icon::icon_key;
use super::{file_name, list, pids, read, stat_of};
use crate::platform::Control;
use crate::telemetry::model::*;
use crate::telemetry::update;
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub struct LinuxControl;

const SYSTEM_AUTOSTART: &str = "/etc/xdg/autostart";

impl Control for LinuxControl {
    fn run(&self, action: &Action) -> Result<String, ActionError> {
        match action {
            Action::EndTask(p) => {
                let h = Handle::open(p)?;
                h.signal(libc::SIGTERM)?;
                // A suspended process only sees SIGTERM once it continues.
                if stat_of(p.pid).is_some_and(|s| s.state == b'T') {
                    h.signal(libc::SIGCONT)?;
                }
            }
            Action::ForceKill(p) => Handle::open(p)?.signal(libc::SIGKILL)?,
            Action::KillTree(p) => return kill_tree(p),
            Action::Suspend(p) => Handle::open(p)?.signal(libc::SIGSTOP)?,
            Action::Resume(p) => Handle::open(p)?.signal(libc::SIGCONT)?,
            Action::SetPriority(p, nice) => {
                let _h = Handle::open(p)?;
                each_thread(p.pid, |tid| {
                    // SAFETY: plain integers.
                    unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, *nice) == 0 }
                })?;
            }
            Action::SetAffinity(p, cores) => {
                let _h = Handle::open(p)?;
                // SAFETY: an all-zero cpu_set_t is the empty set; CPU_SET bounds-checks.
                let set = unsafe {
                    let mut set: libc::cpu_set_t = std::mem::zeroed();
                    cores.iter().enumerate().filter(|c| *c.1).for_each(|(i, _)| libc::CPU_SET(i, &mut set));
                    set
                };
                each_thread(p.pid, |tid| {
                    // SAFETY: `set` is valid for its full size.
                    unsafe { libc::sched_setaffinity(tid as i32, size_of_val(&set), &raw const set) == 0 }
                })?;
            }
            Action::OpenLocation(path) => open_location(path)?,
            Action::GetUpdate => return update::get(),
            Action::InstallUpdate(file) => return super::install_update(file),
            Action::SetShortcut(on) => super::set_shortcut(*on)?,
            Action::Startup(item, on) => set_startup(item, *on)?,
            Action::Service { id, user, op } => systemctl(*user, *op, id)?,
        }
        Ok(String::new())
    }

    fn inspect(&self, p: &ProcRef) -> Result<Details, ActionError> {
        stat_of(p.pid).filter(|s| s.start == p.start).ok_or(ActionError::Gone)?;
        let dir = PathBuf::from(format!("/proc/{}", p.pid));
        let mut d = Details { files_label: "Open files", ..Details::default() };
        let status = read(dir.join("status")).unwrap_or_default();
        let field = |k: &str| {
            status.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).map(|v| v.trim().to_owned())
        };
        let kb = |v: String| v.trim_end_matches(" kB").trim().parse::<u64>().ok().map(|v| v * 1024);
        if let Ok(cwd) = std::fs::read_link(dir.join("cwd")) {
            d.facts.push(("Working directory", cwd.to_string_lossy().into_owned()));
        }
        if let Some(n) = field("NoNewPrivs").zip(field("Seccomp")) {
            let on = |v: &str| if v == "0" { "off" } else { "on" };
            d.facts.push(("Sandboxing", format!("seccomp {}, no new privileges {}", on(&n.1), on(&n.0))));
        }
        if let Some(c) = read(dir.join("cgroup")).and_then(|c| Some(c.rsplit('/').next()?.to_owned())) {
            d.facts.push(("systemd unit", c));
        }
        if let (Some(v), Some(n)) = (field("voluntary_ctxt_switches"), field("nonvoluntary_ctxt_switches")) {
            d.facts.push(("Context switches", format!("{v} voluntary, {n} forced")));
        }
        for (label, key) in [
            ("Resident", "VmRSS"),
            ("Private (anonymous)", "RssAnon"),
            ("Mapped files", "RssFile"),
            ("Shared memory", "RssShmem"),
            ("Swapped out", "VmSwap"),
            ("Peak resident", "VmHWM"),
        ] {
            if let Some(v) = field(key).and_then(kb) {
                d.memory.push((label, v));
            }
        }
        match std::fs::read(dir.join("environ")) {
            Ok(raw) => {
                d.env = raw
                    .split(|b| *b == 0)
                    .filter(|e| !e.is_empty())
                    .map(|e| String::from_utf8_lossy(e).into_owned())
                    .collect();
                d.env.sort();
            }
            Err(_) => d.env_note = Some("Only the owner or root can read the environment.".into()),
        }
        d.files = list(dir.join("fd"))
            .filter_map(|f| Some(format!("{}  {}", file_name(&f), std::fs::read_link(f).ok()?.to_string_lossy())))
            .collect();
        d.files.sort_by_key(|f| f.split(' ').next().and_then(|n| n.parse::<u32>().ok()));
        let logical = std::thread::available_parallelism().map_or(1, usize::from).max(online_cpus());
        d.affinity = super::collect::affinity(p.pid, logical).unwrap_or_default();
        // SAFETY: no memory preconditions.
        let tick = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
        let mut threads: Vec<(u32, String)> = list(dir.join("task"))
            .filter_map(|t| {
                let (id, s) = (file_name(&t).parse().ok()?, super::parse_stat(&read(t.join("stat"))?)?);
                let state = super::collect::state(s.state).label();
                Some((id, format!("{id}  {}  {state}, {:.1} s of CPU time", s.comm, s.ticks as f64 / tick)))
            })
            .collect();
        threads.sort_unstable();
        d.threads = threads.into_iter().map(|t| t.1).collect();
        Ok(d)
    }

    fn services(&self) -> Result<Vec<Service>, String> {
        let mut all = services(false)?;
        // A root shell or a minimal system may have no user manager; that is fine.
        all.extend(services(true).unwrap_or_default());
        all.sort_by_key(|s| s.id.to_lowercase());
        Ok(all)
    }

    fn startup_items(&self) -> Result<Vec<StartupItem>, String> {
        let mut items = autostart(&user_autostart().ok_or("no home directory")?, Path::new(SYSTEM_AUTOSTART));
        let mut units = unit_files(true).unwrap_or_default();
        units.retain(|(id, state)| matches!(state.as_str(), "enabled" | "disabled") && !id.contains('@'));
        if !units.is_empty() {
            let ids: Vec<&str> = units.iter().map(|u| u.0.as_str()).collect();
            let text = systemctl_out(true, &[&["show", "-p", "Id,Description"], &ids[..]].concat()).unwrap_or_default();
            let names = unit_names(&text);
            for (id, state) in &units {
                items.push(StartupItem {
                    icon: String::new(),
                    name: names.get(id.as_str()).copied().unwrap_or(id.trim_end_matches(".service")).into(),
                    command: id.clone(),
                    source: StartupSource::UserUnit,
                    enabled: state == "enabled",
                    id: id.clone(),
                });
            }
        }
        items.sort_by_key(|i| i.name.to_lowercase());
        Ok(items)
    }
}

fn online_cpus() -> usize {
    // SAFETY: sysconf has no memory preconditions.
    unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as usize
}

/// A pidfd whose identity has been verified, so a recycled PID can never be signalled.
struct Handle(OwnedFd);

impl Handle {
    fn open(p: &ProcRef) -> Result<Self, ActionError> {
        // SAFETY: plain integers; a non-negative result is a descriptor we own.
        let fd = unsafe {
            let fd = libc::syscall(libc::SYS_pidfd_open, p.pid, 0);
            if fd < 0 {
                return Err(errno());
            }
            OwnedFd::from_raw_fd(fd as i32)
        };
        match stat_of(p.pid) {
            Some(s) if s.start == p.start => Ok(Self(fd)),
            _ => Err(ActionError::Gone),
        }
    }

    fn signal(&self, sig: i32) -> Result<(), ActionError> {
        let none = std::ptr::null::<libc::siginfo_t>();
        // SAFETY: valid descriptor; a null siginfo is allowed.
        let r = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.0.as_raw_fd(), sig, none, 0) };
        if r == 0 { Ok(()) } else { Err(errno()) }
    }
}

fn errno() -> ActionError {
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EPERM | libc::EACCES) => ActionError::NeedsAdmin,
        Some(libc::ESRCH) => ActionError::Gone,
        _ => ActionError::Other(e.to_string()),
    }
}

/// Nice values and affinity belong to threads on Linux, so every thread is changed.
fn each_thread(pid: u32, f: impl Fn(u32) -> bool) -> Result<(), ActionError> {
    let mut done = 0;
    for tid in list(format!("/proc/{pid}/task")).filter_map(|t| file_name(&t).parse().ok()) {
        if f(tid) {
            done += 1;
            continue;
        }
        match errno() {
            ActionError::Gone => {} // the thread just finished
            e => return Err(e),
        }
    }
    if done == 0 { Err(ActionError::Gone) } else { Ok(()) }
}

fn kill_tree(p: &ProcRef) -> Result<String, ActionError> {
    let root = Handle::open(p)?;
    let rows: Vec<(u32, u32, u64)> = pids().filter_map(|i| stat_of(i).map(|s| (i, s.ppid, s.start))).collect();
    let me = std::process::id();
    let mut handles = vec![root];
    for (pid, start) in descendants(p.pid, &rows) {
        if pid != me {
            handles.extend(Handle::open(&ProcRef { pid, start, name: String::new() }));
        }
    }
    let total = handles.len();
    let mut denied = None;
    let mut send = |handles: &mut Vec<Handle>, sig| {
        handles.retain(|h| match h.signal(sig) {
            Ok(()) => true,
            Err(ActionError::Gone) => false,
            Err(e) => {
                denied = Some(e);
                false
            }
        });
    };
    send(&mut handles, libc::SIGTERM);
    send(&mut handles, libc::SIGCONT);
    for _ in 0..20 {
        if handles.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        handles.retain(|h| h.signal(0).is_ok());
    }
    send(&mut handles, libc::SIGKILL);
    match denied {
        Some(e) => Err(e),
        None => Ok(format!("{total} processes")),
    }
}

fn open_location(path: &str) -> Result<(), ActionError> {
    let path = Path::new(path);
    let dir = path.parent().filter(|_| path.is_absolute());
    let dir = dir.ok_or_else(|| ActionError::Other("the file location is not available".into()))?;
    let uri: String = path
        .to_string_lossy()
        .bytes()
        .map(|b| match b {
            b'/' | b'.' | b'-' | b'_' | b'~' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let selected = quiet("gdbus")
        .args(["call", "--session", "--dest", "org.freedesktop.FileManager1"])
        .args(["--object-path", "/org/freedesktop/FileManager1"])
        .args(["--method", "org.freedesktop.FileManager1.ShowItems"])
        .args([format!("['file://{uri}']").as_str(), ""])
        .status();
    if selected.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    match quiet("xdg-open").arg(dir).status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err(ActionError::Other("no file manager is available".into())),
    }
}

fn quiet(cmd: &str) -> Command {
    let mut c = Command::new(cmd);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

// ---- systemd -------------------------------------------------------------------------

fn systemctl_out(user: bool, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("systemctl");
    if user {
        c.arg("--user");
    }
    let out = c.args(args).arg("--no-pager").env("LC_ALL", "C").stdin(Stdio::null()).output();
    let out = out.map_err(|e| format!("systemctl is not available: {e}"))?;
    if out.stdout.is_empty() && !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// polkit shows the desktop password prompt by itself when a system unit needs it.
fn systemctl(user: bool, op: ServiceOp, id: &str) -> Result<(), ActionError> {
    let mut c = Command::new("systemctl");
    if user {
        c.arg("--user");
    }
    let out = c.args([op.verb(), "--", id]).env("LC_ALL", "C").stdin(Stdio::null()).output();
    let out = out.map_err(|e| ActionError::Other(e.to_string()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(if err.to_lowercase().contains("interactive authentication required") {
        ActionError::NeedsAdmin
    } else {
        ActionError::Other(err)
    })
}

fn unit_files(user: bool) -> Result<Vec<(String, String)>, String> {
    let text = systemctl_out(user, &["list-unit-files", "--type=service", "--no-legend", "--plain"])?;
    Ok(text
        .lines()
        .filter_map(|l| {
            let mut f = l.split_ascii_whitespace();
            Some((f.next()?.to_owned(), f.next()?.to_owned()))
        })
        .collect())
}

fn services(user: bool) -> Result<Vec<Service>, String> {
    let props = "Id,Description,ActiveState,SubState,MainPID,UnitFileState";
    let text = systemctl_out(user, &["show", "*.service", "--all", "-p", props])?;
    let mut out = parse_units(&text, user);
    let known: std::collections::HashSet<String> = out.iter().map(|s| s.id.clone()).collect();
    for (id, state) in unit_files(user)? {
        if !known.contains(&id) && !id.contains('@') && state != "alias" {
            out.push(Service {
                id,
                description: String::new(),
                running: false,
                state: "Not loaded".into(),
                startup: capital(&state),
                pid: None,
                user,
            });
        }
    }
    Ok(out)
}

fn parse_units(text: &str, user: bool) -> Vec<Service> {
    text.split("\n\n")
        .filter_map(|block| {
            let f: HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once('=')).collect();
            let get = |k: &str| f.get(k).copied().unwrap_or_default();
            let id = f.get("Id")?;
            let (active, sub) = (get("ActiveState"), get("SubState"));
            Some(Service {
                id: (*id).into(),
                description: get("Description").into(),
                running: matches!(active, "active" | "activating" | "reloading"),
                state: match (active, sub) {
                    ("active", "running") => "Running".into(),
                    ("inactive", "dead") => "Stopped".into(),
                    ("failed", _) => "Failed".into(),
                    (a, s) => format!("{} ({s})", capital(a)),
                },
                startup: Some(get("UnitFileState")).filter(|s| !s.is_empty()).map_or_else(|| "None".into(), capital),
                pid: get("MainPID").parse().ok().filter(|p| *p != 0),
                user,
            })
        })
        .collect()
}

/// What units call themselves, by their IDs.
fn unit_names(text: &str) -> HashMap<&str, &str> {
    text.split("\n\n")
        .filter_map(|block| {
            let f: HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once('=')).collect();
            let (id, name) = (*f.get("Id")?, f.get("Description")?.trim());
            let name = name.strip_prefix("Service for snap application ").unwrap_or(name);
            (!name.is_empty() && name != id).then_some((id, name))
        })
        .collect()
}

// ---- autostart -----------------------------------------------------------------------

fn user_autostart() -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.config_dir().join("autostart"))
}

fn is_enabled(text: &str) -> bool {
    let e = parse_entry(text);
    e.get("Hidden") != Some(&"true") && e.get("X-GNOME-Autostart-enabled") != Some(&"false")
}

fn shown_here(e: &HashMap<&str, &str>) -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let matches = |list: &str| list.split(';').any(|d| !d.is_empty() && desktop.split(':').any(|c| c == d));
    e.get("OnlyShowIn").is_none_or(|l| matches(l)) && !e.get("NotShowIn").is_some_and(|l| matches(l))
}

fn autostart(user: &Path, system: &Path) -> Vec<StartupItem> {
    let mut found: HashMap<String, StartupItem> = HashMap::new();
    for (dir, source) in [(system, StartupSource::SystemAutostart), (user, StartupSource::UserAutostart)] {
        for path in list(dir).filter(|p| p.extension().is_some_and(|e| e == "desktop")) {
            let Some(text) = read(&path) else { continue };
            let e = parse_entry(&text);
            let key = file_name(&path);
            let enabled = is_enabled(&text);
            // A user file with a system file's name overrides it.
            if source == StartupSource::UserAutostart
                && let Some(sys) = found.get_mut(&key)
            {
                sys.enabled = enabled;
                continue;
            }
            if !shown_here(&e) {
                continue;
            }
            let command = e.get("Exec").copied().unwrap_or_default();
            let item = StartupItem {
                icon: e.get("Icon").map_or_else(|| icon_key(command), |i| (*i).into()),
                id: path.to_string_lossy().into_owned(),
                name: e.get("Name").map_or_else(|| key.trim_end_matches(".desktop").into(), |n| (*n).into()),
                command: command.into(),
                source,
                enabled,
            };
            found.insert(key, item);
        }
    }
    found.into_values().collect()
}

/// `text` with the entry switched on or off, everything else untouched.
fn toggled(text: &str, on: bool) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == "[Desktop Entry]";
        }
        let key = t.split('=').next().unwrap_or_default().trim();
        if inside && matches!(key, "Hidden" | "X-GNOME-Autostart-enabled") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if t == "[Desktop Entry]" && !on {
            out.push_str("Hidden=true\n");
        }
    }
    out
}

fn toggle_autostart(item: &StartupItem, on: bool, user_dir: &Path) -> io::Result<()> {
    let original = Path::new(&item.id);
    let own = user_dir.join(file_name(original));
    let system = (item.source == StartupSource::SystemAutostart).then(|| std::fs::read_to_string(original)).transpose()?;
    let current = match std::fs::read_to_string(&own) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => system.clone().ok_or(e)?,
        Err(e) => return Err(e),
    };
    let new = toggled(&current, on);
    // Re-enabling an unmodified copy: remove it so future package updates apply again.
    if on && system.as_deref().is_some_and(|s| toggled(s, true) == new && is_enabled(s)) {
        return match std::fs::remove_file(&own) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(user_dir)?;
    std::fs::write(own, new)
}

fn set_startup(item: &StartupItem, on: bool) -> Result<(), ActionError> {
    if item.source == StartupSource::UserUnit {
        return systemctl(true, if on { ServiceOp::Enable } else { ServiceOp::Disable }, &item.id);
    }
    let dir = user_autostart().ok_or_else(|| ActionError::Other("no home directory".into()))?;
    toggle_autostart(item, on, &dir).map_err(|e| ActionError::Other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(cmd: &str) -> (std::process::Child, ProcRef) {
        let c = Command::new("sh").args(["-c", cmd]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(150));
        let pid = c.id();
        let start = stat_of(pid).unwrap().start;
        (c, ProcRef { pid, start, name: "sh".into() })
    }

    #[test]
    fn suspend_resume_and_end() {
        let (mut c, p) = child("exec sleep 30");
        let state = || stat_of(p.pid).unwrap().state;
        LinuxControl.run(&Action::Suspend(p.clone())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(state(), b'T');
        LinuxControl.run(&Action::Resume(p.clone())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(state(), b'S');
        LinuxControl.run(&Action::Suspend(p.clone())).unwrap();
        LinuxControl.run(&Action::EndTask(p.clone())).unwrap();
        c.wait().unwrap();
        assert_eq!(LinuxControl.run(&Action::ForceKill(p)), Err(ActionError::Gone));
    }

    #[test]
    fn a_recycled_pid_is_refused() {
        let (mut c, mut p) = child("exec sleep 30");
        p.start += 1;
        assert_eq!(LinuxControl.run(&Action::ForceKill(p.clone())), Err(ActionError::Gone));
        assert!(c.try_wait().unwrap().is_none(), "the process must still run");
        p.start -= 1;
        LinuxControl.run(&Action::ForceKill(p)).unwrap();
        c.wait().unwrap();
    }

    #[test]
    fn tree_kill_takes_stubborn_children() {
        let (mut c, p) = child("(trap '' TERM; sleep 31 & sleep 31) & sleep 31");
        let rows: Vec<_> = pids().filter_map(|i| stat_of(i).map(|s| (i, s.ppid, s.start))).collect();
        let kids = descendants(p.pid, &rows);
        assert!(kids.len() >= 3, "{kids:?}");
        let reaper = std::thread::spawn(move || c.wait());
        LinuxControl.run(&Action::KillTree(p)).unwrap();
        reaper.join().unwrap().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        for (pid, start) in kids {
            assert!(stat_of(pid).is_none_or(|s| s.start != start || s.state == b'Z'), "{pid} survived");
        }
    }

    #[test]
    fn priority_and_affinity_reach_every_thread() {
        let (mut c, p) = child("exec sleep 30");
        LinuxControl.run(&Action::SetPriority(p.clone(), 7)).unwrap();
        assert_eq!(stat_of(p.pid).unwrap().nice, 7);
        let mut cores = LinuxControl.inspect(&p).unwrap().affinity;
        let first = cores.iter().position(|c| *c).unwrap();
        cores.fill(false);
        cores[first] = true;
        LinuxControl.run(&Action::SetAffinity(p.clone(), cores.clone())).unwrap();
        let d = LinuxControl.inspect(&p).unwrap();
        assert_eq!(d.affinity, cores);
        assert!(!d.env.is_empty() && !d.memory.is_empty());
        assert!(matches!(&d.threads[..], [one] if one.starts_with(&p.pid.to_string()) && one.contains("Sleeping")), "{:?}", d.threads);
        LinuxControl.run(&Action::ForceKill(p)).unwrap();
        c.wait().unwrap();
    }

    #[test]
    fn other_users_need_admin() {
        if super::super::is_admin() {
            return;
        }
        let init = ProcRef { pid: 1, start: stat_of(1).unwrap().start, name: "init".into() };
        assert_eq!(LinuxControl.run(&Action::Resume(init)), Err(ActionError::NeedsAdmin));
    }

    #[test]
    fn a_service_goes_by_its_description() {
        let block = |id: &str, text: &str| format!("Id={id}.service\nDescription={text}\n");
        let text = [
            block("pipewire", "PipeWire Multimedia Service"),
            block("snap.a.b", "Service for snap application a.b"),
            block("bare", "bare.service"),
            block("quiet", ""),
        ];
        let text = text.join("\n");
        let names = unit_names(&text);
        let of = |id: &str| names.get(id).copied();
        assert_eq!(of("pipewire.service"), Some("PipeWire Multimedia Service"));
        assert_eq!(of("snap.a.b.service"), Some("a.b"), "all snaps start with the same words");
        assert_eq!((of("bare.service"), of("quiet.service"), of("none.service")), (None, None, None));
    }

    #[test]
    fn system_autostart_is_overridden_not_edited() {
        let base = std::env::temp_dir().join(format!("taskwinlu-test-{}", std::process::id()));
        let (sys, user) = (base.join("sys"), base.join("user"));
        std::fs::create_dir_all(&sys).unwrap();
        let text = "[Desktop Entry]\nName=Agent\nExec=agent\n[Desktop Action a]\nName=x\n";
        std::fs::write(sys.join("agent.desktop"), text).unwrap();
        let get = || autostart(&user, &sys).remove(0);
        assert!(get().enabled);
        toggle_autostart(&get(), false, &user).unwrap();
        assert!(!get().enabled);
        assert_eq!(std::fs::read_to_string(sys.join("agent.desktop")).unwrap(), text);
        toggle_autostart(&get(), true, &user).unwrap();
        assert!(get().enabled && !user.join("agent.desktop").exists());

        std::fs::write(user.join("mine.desktop"), text.replace("Agent", "Mine")).unwrap();
        let mine = || autostart(&user, &sys).into_iter().find(|i| i.name == "Mine").unwrap();
        toggle_autostart(&mine(), false, &user).unwrap();
        assert!(!mine().enabled);
        toggle_autostart(&mine(), true, &user).unwrap();
        assert!(mine().enabled);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn units() {
        let t = "Id=a.service\nDescription=A = B\nActiveState=active\nSubState=running\nUnitFileState=enabled\nMainPID=12\n\nId=b.service\nActiveState=inactive\nSubState=dead\nUnitFileState=\nMainPID=0\n";
        let u = parse_units(t, false);
        assert_eq!((u[0].description.as_str(), u[0].pid, u[0].running), ("A = B", Some(12), true));
        assert_eq!((u[1].state.as_str(), u[1].startup.as_str(), u[1].pid), ("Stopped", "None", None));
    }
}
