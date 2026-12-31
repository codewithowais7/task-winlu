//! Linux backend: `/proc`, `/sys`, netlink, systemd and freedesktop autostart.

mod collect;
mod control;
mod desktop;
mod gpu;
mod icon;
mod sockets;

pub use icon::{icon, icon_key};

use super::{Collector, Control, GpuProbe};
use crate::telemetry::model::{Action, ActionError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `(label, nice)` in menu order.
pub const PRIORITIES: &[(&str, i32)] = &[
    ("Realtime (nice -20)", -20),
    ("High (nice -10)", -10),
    ("Above normal (nice -5)", -5),
    ("Normal (nice 0)", 0),
    ("Below normal (nice 5)", 5),
    ("Low (nice 19)", 19),
];

pub fn collector() -> Box<dyn Collector> {
    Box::new(collect::Linux::new())
}
pub fn control() -> Box<dyn Control> {
    Box::new(control::LinuxControl)
}
pub fn gpu_probe() -> Box<dyn GpuProbe> {
    Box::new(gpu::Probe::default())
}

pub fn is_admin() -> bool {
    // SAFETY: no arguments, cannot fail.
    unsafe { libc::geteuid() == 0 }
}

/// Runs one action as root through polkit, which shows the desktop's password prompt.
pub fn run_elevated(action: &Action) -> Result<String, ActionError> {
    let other = |e: std::io::Error| ActionError::Other(e.to_string());
    let exe = std::env::current_exe().map_err(other)?;
    let json = serde_json::to_string(action).map_err(|e| ActionError::Other(e.to_string()))?;
    let out = Command::new("pkexec")
        .arg(exe)
        .arg("--helper")
        .arg(json)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ActionError::Other("pkexec is not installed (package pkexec)".into()),
            _ => other(e),
        })?;
    match out.status.code() {
        // pkexec: 126 = dialog dismissed, 127 = not authorized.
        Some(126 | 127) => Err(ActionError::Cancelled),
        code => super::helper_result(code.unwrap_or(-1), &String::from_utf8_lossy(&out.stderr)),
    }
}

/// Whether the desktop asks for dark windows. The portal knows it on GNOME, KDE and others.
pub fn prefers_dark() -> Option<bool> {
    let portal = ["org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings"];
    let mut c = Command::new("busctl");
    c.args(["--user", "--timeout=2", "call"]).args(portal);
    c.args(["Read", "ss", "org.freedesktop.appearance", "color-scheme"]).stdin(Stdio::null());
    says_dark(&String::from_utf8_lossy(&c.output().ok()?.stdout))
}

/// Reads an answer such as `v v u 1`. 1 stands for dark, 2 for light and 0 for no wish.
fn says_dark(answer: &str) -> Option<bool> {
    let wish: u32 = answer.trim().rsplit(' ').next()?.parse().ok()?;
    Some(wish == 1)
}

/// For what the included typeface does not cover. Best first.
pub fn system_fonts() -> Vec<PathBuf> {
    let t = Path::new("/usr/share/fonts/truetype");
    let ubuntu = ["ubuntu/UbuntuSans[wdth,wght].ttf", "ubuntu/Ubuntu[wdth,wght].ttf"].map(|f| t.join(f));
    ubuntu.into_iter().chain([t.join("noto/NotoSans-Regular.ttf")]).collect()
}

fn read(path: impl AsRef<Path>) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).trim().to_owned())
}

fn read_num<T: std::str::FromStr>(path: impl AsRef<Path>) -> Option<T> {
    read(path)?.parse().ok()
}

fn list(dir: impl AsRef<Path>) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The parts of `/proc/<pid>/stat` this app uses.
#[derive(Debug, PartialEq)]
struct Stat {
    comm: String,
    state: u8,
    ppid: u32,
    ticks: u64,
    priority: i32,
    nice: i32,
    threads: u32,
    start: u64,
    vsize: u64,
    rss_pages: u64,
}

fn parse_stat(s: &str) -> Option<Stat> {
    // The command name may itself contain spaces and parentheses.
    let (open, close) = (s.find('(')?, s.rfind(')')?);
    let f: Vec<&str> = s.get(close + 1..)?.split_ascii_whitespace().collect();
    let num = |i: usize| f.get(i)?.parse::<u64>().ok();
    let int = |i: usize| f.get(i)?.parse::<i32>().ok();
    Some(Stat {
        comm: s.get(open + 1..close)?.to_owned(),
        state: *f.first()?.as_bytes().first()?,
        ppid: num(1)? as u32,
        ticks: num(11)? + num(12)?,
        priority: int(15)?,
        nice: int(16)?,
        threads: num(17)? as u32,
        start: num(19)?,
        vsize: num(20)?,
        rss_pages: num(21)?,
    })
}

fn stat_of(pid: u32) -> Option<Stat> {
    parse_stat(&read(format!("/proc/{pid}/stat"))?)
}

fn pids() -> impl Iterator<Item = u32> {
    list("/proc").filter_map(|p| p.file_name()?.to_str()?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_wish_makes_windows_dark() {
        assert_eq!(["v v u 1\n", "v v u 0\n", "v u 2\n", ""].map(says_dark), [Some(true), Some(false), Some(false), None]);
    }

    #[test]
    fn stat_with_hostile_name() {
        let s = "42 (a) b (c)) S 7 42 42 0 -1 4194560 1 0 0 0 100 23 0 0 20 -5 3 0 9876 1000000 250 18446744073709551615";
        let p = parse_stat(s).unwrap();
        assert_eq!((p.comm.as_str(), p.state, p.ppid, p.ticks), ("a) b (c)", b'S', 7, 123));
        assert_eq!((p.priority, p.nice, p.threads, p.start, p.rss_pages), (20, -5, 3, 9876, 250));
        assert!(parse_stat("1 (x").is_none());
    }

    #[test]
    fn reads_own_process() {
        let me = std::process::id();
        assert!(pids().any(|p| p == me));
        assert!(stat_of(me).unwrap().threads >= 1);
    }
}
