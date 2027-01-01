//! Linux backend: `/proc`, `/sys`, netlink, systemd and freedesktop autostart.

mod collect;
mod control;
mod desktop;
mod end;
mod first;
mod gpu;
mod icon;
mod shortcut;
mod sockets;
mod update;
mod web;

pub use end::watch_end;
pub use first::first_copy;
pub use icon::icon;
pub use shortcut::{SHORTCUT, SHORTCUT_NOTE, installed, set_shortcut, shortcut};
pub use update::{UPDATE_KIND, install_update, sha256, start, update_file};
pub use web::{fetch, open_page};

use super::{Collector, Control, GpuProbe, Wishes};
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

/// Where the program is. Once an update has put a new file there, Linux adds " (deleted)" to the
/// name of the one that still runs.
fn own_file(exe: PathBuf) -> PathBuf {
    match exe.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
        Some(p) if !exe.exists() => p.into(),
        _ => exe,
    }
}

/// Runs one action as root through polkit, which shows the desktop's password prompt.
pub fn run_elevated(action: &Action) -> Result<String, ActionError> {
    let other = |e: std::io::Error| ActionError::Other(e.to_string());
    let exe = own_file(std::env::current_exe().map_err(other)?);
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
        code => super::helper_result(code.unwrap_or(-1), &String::from_utf8_lossy(&out.stdout)),
    }
}

/// For when there is no window. The terminal shows it, or the log of the session keeps it.
pub fn complain(text: &str) {
    eprintln!("taskwinlu: {text}");
}

/// The one of winit does all that it has to, here.
pub fn event_loop() -> Option<eframe::EventLoopBuilderHook> {
    None
}

/// What the user set for all programs. The portal knows it on GNOME, KDE and others.
pub fn wishes() -> Wishes {
    let portal = ["org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings"];
    let mut c = Command::new("busctl");
    c.args(["--user", "--timeout=2", "--json=short", "call"]).args(portal);
    c.args(["ReadAll", "as", "2", "org.freedesktop.appearance", "org.gnome.desktop.interface"]).stdin(Stdio::null());
    c.output().map(|o| read_wishes(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

fn read_wishes(answer: &str) -> Wishes {
    let all: serde_json::Value = serde_json::from_str(answer).unwrap_or_default();
    let get = |group: &str, key: &str| &all["data"][0][group][key]["data"];
    // 1 is a wish for dark windows or less motion, 0 is no wish and 2 one for light windows.
    let wish = |key: &str| get("org.freedesktop.appearance", key).as_u64().map(|v| v == 1);
    // GNOME has two settings against motion, and one does not change the other.
    let still = get("org.gnome.desktop.interface", "enable-animations").as_bool().map(|on| !on);
    // Three parts from 0 to 1. Anything beyond means that the user chose no colour.
    let part = |i: usize| get("org.freedesktop.appearance", "accent-color")[i].as_f64().filter(|v| (0.0..=1.0).contains(v));
    let accent = (|| Some([part(0)?, part(1)?, part(2)?].map(|v| (v * 255.0).round() as u8)))();
    Wishes { dark: wish("color-scheme"), calm: [wish("reduced-motion"), still].into_iter().flatten().reduce(|a, b| a || b), accent }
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
    fn an_update_keeps_the_place_of_the_program() {
        assert_eq!(own_file("/usr/bin/taskwinlu (deleted)".into()), Path::new("/usr/bin/taskwinlu"));
        assert_eq!(own_file("/usr/bin/taskwinlu".into()), Path::new("/usr/bin/taskwinlu"));
        // Someone may really call it that.
        let odd = std::env::temp_dir().join(format!("taskwinlu-{} (deleted)", std::process::id()));
        std::fs::write(&odd, "").unwrap();
        let found = own_file(odd.clone());
        std::fs::remove_file(&odd).unwrap();
        assert_eq!(found, odd);
    }

    #[test]
    fn wishes_of_the_desktop() {
        let answer = |look: &str, gnome: &str| {
            let groups = format!(r#"{{"org.freedesktop.appearance":{{{look}}},"org.gnome.desktop.interface":{{{gnome}}}}}"#);
            read_wishes(&format!(r#"{{"type":"a{{sa{{sv}}}}","data":[{groups}]}}"#))
        };
        let wishes = |dark, calm| Wishes { dark, calm, accent: None };
        let (dark, light) = (r#""color-scheme":{"type":"u","data":1}"#, r#""color-scheme":{"type":"u","data":2}"#);
        let (moves, still) = (r#""reduced-motion":{"type":"u","data":0}"#, r#""reduced-motion":{"type":"u","data":1}"#);
        let (on, off) = (r#""enable-animations":{"type":"b","data":true}"#, r#""enable-animations":{"type":"b","data":false}"#);
        assert_eq!(answer(&format!("{dark},{moves}"), on), wishes(Some(true), Some(false)));
        assert_eq!(answer(&format!("{light},{still}"), on), wishes(Some(false), Some(true)));
        // GNOME has two settings against movement. One does not change the other.
        assert_eq!(answer(&format!("{dark},{moves}"), off), wishes(Some(true), Some(true)));
        // Before GNOME 50 there was only the second one, and other desktops may have none.
        assert_eq!(answer(dark, off), wishes(Some(true), Some(true)));
        assert_eq!(answer(r#""color-scheme":{"type":"u","data":0}"#, ""), wishes(Some(false), None));
        let accent = |c: &str| answer(&format!(r#""accent-color":{{"type":"(ddd)","data":[{c}]}}"#), "").accent;
        assert_eq!(accent("0.9137,0.3294,0.1255"), Some([233, 84, 32]));
        assert_eq!([accent("-1.0,-1.0,-1.0"), accent("")], [None; 2]);
        assert_eq!(["", "Call failed", "{}", r#"{"data":[]}"#].map(read_wishes), [Wishes::default(); 4]);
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
