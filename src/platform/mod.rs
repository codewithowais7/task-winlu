//! Everything OS-specific sits behind these traits.

use crate::telemetry::model::*;
use eframe::egui;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

mod nvidia;
mod picture;
mod smbios;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

pub use os::{
    PRIORITIES, SHORTCUT, SHORTCUT_NOTE, collector, complain, control, event_loop, fetch, first_copy, gpu_probe, icon,
    installed, is_admin, open_page, run_elevated, set_shortcut, sha256, shortcut, start, system_fonts,
    UPDATE_KIND, update_file, wishes,
};
#[cfg(target_os = "windows")]
pub use os::{WAIT, forget_old, stay_in_front, wait_for_shortcut};
pub use picture::Picture;

/// Gives the title bar the look of the app: its colours on Windows, dark or light elsewhere.
pub fn title_bar(ctx: &egui::Context, window: &eframe::Frame, dark: bool, [back, text]: [egui::Color32; 2]) {
    #[cfg(target_os = "windows")]
    {
        let _ = (ctx, dark);
        let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
        os::title_bar(window, rgb(back), rgb(text));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, back, text);
        let theme = if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light };
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
    }
}

/// Puts a new window where all of it can be seen. Desktops other than Windows do that themselves.
pub fn fit(window: &eframe::CreationContext<'_>) {
    #[cfg(target_os = "windows")]
    os::fit(window);
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

static LAST: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

/// Keeps `last` for the end of the program: for `finish`, or for when the user signs out, shuts
/// down or stops it.
pub fn on_end(last: impl FnOnce() + Send + 'static) {
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(last));
    os::watch_end();
}

/// Does what was kept for the end. Whoever comes second waits until it is done.
pub fn finish() {
    if let Some(last) = LAST.lock().unwrap_or_else(PoisonError::into_inner).take() {
        last();
    }
}

/// What the user set for all programs. `None` where the system does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wishes {
    /// Dark windows. On Windows egui finds out by itself.
    pub dark: Option<bool>,
    /// Less motion.
    pub calm: Option<bool>,
    /// The colour that stands out: red, green and blue.
    pub accent: Option<[u8; 3]>,
}

/// What the keys do that open Task Winlu from anywhere.
#[derive(Clone, Debug, PartialEq)]
pub enum Shortcut {
    On,
    Off,
    /// Somebody else has the keys.
    Taken(String),
    /// It cannot be changed from here, and why.
    Unavailable(String),
}

/// Periodic telemetry. Rates cover the time since the previous call.
pub trait Collector: Send {
    fn sample(&mut self) -> Snapshot;
    /// Whether somebody looks at the single cores now. Asking a core for its temperature wakes it
    /// up, so this is left out as long as nobody wants to know.
    fn watch_cores(&mut self, _on: bool) {}
}

#[derive(Clone, Debug, Default)]
pub struct GpuFrame {
    pub gpus: Vec<Gpu>,
    /// `None` when the driver cannot tell processes apart.
    pub per_process: Option<HashMap<u32, f32>>,
}

pub trait GpuProbe: Send {
    fn poll(&mut self) -> GpuFrame;
}

/// Actions and on-demand queries.
pub trait Control: Send + Sync {
    /// Runs with the current rights. Returns `NeedsAdmin` when elevation could help.
    fn run(&self, action: &Action) -> Result<String, ActionError>;
    fn inspect(&self, p: &ProcRef) -> Result<Details, ActionError>;
    fn services(&self) -> Result<Vec<Service>, String>;
    fn startup_items(&self) -> Result<Vec<StartupItem>, String>;
}

/// Entry point of the elevated helper: performs exactly one action and exits. It tells what went
/// wrong on stdout, because Linux itself writes to stderr when a library is older than expected.
pub fn run_helper(json: &str) -> i32 {
    // Windows passes the request as hex, which needs no command line quoting.
    let bytes = if json.starts_with('{') { Some(json.as_bytes().to_vec()) } else { unhex(json) };
    let Some(action) = bytes.and_then(|b| serde_json::from_slice::<Action>(&b).ok()) else {
        println!("invalid helper request");
        return HELPER_FAILED;
    };
    // Opening a file manager or a browser as root would be a mistake, so it is never elevated. The
    // shortcut would be the one of the administrator, and an update asks for its rights itself.
    #[cfg(target_os = "windows")]
    if matches!(action, Action::SwitchTo(_)) {
        return HELPER_FAILED;
    }
    if matches!(action, Action::OpenLocation(_) | Action::GetUpdate | Action::InstallUpdate(_) | Action::SetShortcut(_)) {
        return HELPER_FAILED;
    }
    match control().run(&action) {
        Ok(_) => 0,
        Err(ActionError::Gone) => HELPER_GONE,
        Err(ActionError::NeedsAdmin) => HELPER_DENIED,
        Err(e) => {
            println!("{e}");
            HELPER_FAILED
        }
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = s.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    Some(digits.as_chunks::<2>().0.iter().map(|d| d[0] << 4 | d[1]).collect())
}

pub const HELPER_FAILED: i32 = 10;
pub const HELPER_GONE: i32 = 11;
pub const HELPER_DENIED: i32 = 12;

fn helper_result(code: i32, message: &str) -> Result<String, ActionError> {
    match code {
        0 => Ok(String::new()),
        HELPER_GONE => Err(ActionError::Gone),
        HELPER_DENIED => Err(ActionError::Other("the system refused, even with administrator rights".into())),
        _ if message.trim().is_empty() => Err(ActionError::Other(format!("the helper failed (code {code})"))),
        _ => Err(ActionError::Other(message.trim().into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    /// Answers one request with `answer`, and returns the address and what was asked.
    fn server(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest?x=1", door.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            // Not for ever, or a request that never comes would block the tests.
            door.set_nonblocking(true).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            let mut guest = loop {
                match door.accept() {
                    Ok((guest, _)) => break guest,
                    Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
                    Err(e) => panic!("nobody asked: {e}"),
                }
            };
            guest.set_nonblocking(false).unwrap();
            guest.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let (mut asked, mut part) = (String::new(), [0; 4096]);
            while !asked.contains("\r\n\r\n") {
                let n = guest.read(&mut part).unwrap();
                assert!(n > 0, "the request ended early: {asked}");
                asked += &String::from_utf8_lossy(&part[..n]);
            }
            guest.write_all(answer.as_bytes()).unwrap();
            asked
        });
        (url, asked)
    }

    #[test]
    fn fetches_a_page_and_says_nothing_about_the_user() {
        let (url, asked) = server("HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n{\"a\":\"\u{fc} 1.0\"}");
        assert_eq!(fetch(&url, 1000).as_deref(), Ok("{\"a\":\"\u{fc} 1.0\"}".as_bytes()));
        let asked = asked.join().unwrap();
        assert!(asked.starts_with("GET /latest?x=1 HTTP/1."), "{asked}");
        let known = ["host", "user-agent", "accept", "accept-encoding", "connection"];
        for line in asked.lines().skip(1).filter(|l| !l.is_empty()) {
            let (name, value) = line.split_once(": ").unwrap();
            assert!(known.contains(&name.to_lowercase().as_str()), "{line}");
            assert!(!name.eq_ignore_ascii_case("user-agent") || value == "taskwinlu", "{line}");
        }
    }

    #[test]
    fn a_page_that_is_not_there_is_an_error() {
        let (url, asked) = server("HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno");
        assert!(fetch(&url, 1000).is_err());
        asked.join().unwrap();
        // Nobody listens on port 1.
        assert!(fetch("https://127.0.0.1:1/", 1000).is_err());
    }
}
