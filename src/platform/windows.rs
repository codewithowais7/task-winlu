//! Windows backend: NT system information, PDH, SCM, registry and IP Helper.

mod afterburner;
mod collect;
mod control;
mod end;
mod first;
mod fit;
mod gpu;
mod icon;
mod pdh;
mod pointer;
mod registry;
mod sensor;
mod shortcut;
mod sockets;
mod update;
mod web;

pub use end::watch_end;
pub use first::first_copy;
pub use fit::fit;
pub use icon::icon;
pub use pointer::event_loop;
pub use shortcut::{SHORTCUT, SHORTCUT_NOTE, WAIT, installed, set_shortcut, shortcut, wait_for_shortcut};
pub use update::{UPDATE_KIND, forget_old, install_update, sha256, start, stay_in_front, update_file};
pub use web::{fetch, open_page};

use super::{Collector, Control, GpuProbe, Wishes};
use crate::telemetry::model::{Action, ActionError};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, MB_ICONERROR, MB_SETFOREGROUND, MessageBoxW, SPI_GETCLIENTAREAANIMATION,
    SystemParametersInfoW,
};
use windows_sys::core::BOOL;

/// `(label, priority class)` in menu order.
pub const PRIORITIES: &[(&str, i32)] = &[
    ("Realtime", REALTIME_PRIORITY_CLASS as i32),
    ("High", HIGH_PRIORITY_CLASS as i32),
    ("Above normal", ABOVE_NORMAL_PRIORITY_CLASS as i32),
    ("Normal", NORMAL_PRIORITY_CLASS as i32),
    ("Below normal", BELOW_NORMAL_PRIORITY_CLASS as i32),
    ("Low", IDLE_PRIORITY_CLASS as i32),
];

pub fn collector() -> Box<dyn Collector> {
    Box::new(collect::Windows::new())
}
pub fn control() -> Box<dyn Control> {
    if is_admin() {
        enable_debug_privilege();
    }
    Box::new(control::WindowsControl)
}
pub fn gpu_probe() -> Box<dyn GpuProbe> {
    Box::new(gpu::Probe::new())
}

pub fn is_admin() -> bool {
    // SAFETY: this handle of the own process is always valid.
    unsafe { token_number(GetCurrentProcess(), TokenElevation) }.is_some_and(|on| on != 0)
}

/// One number about the rights of a program.
///
/// # Safety
/// `process` must be a live process handle.
unsafe fn token_number(process: HANDLE, what: TOKEN_INFORMATION_CLASS) -> Option<u32> {
    // SAFETY: the token handle is owned here, and the buffer has the size that is passed.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &raw mut token) == 0 {
            return None;
        }
        let token = Handle(token);
        let (mut number, mut n) = (0u32, 0);
        let size = size_of::<u32>() as u32;
        (GetTokenInformation(token.0, what, (&raw mut number).cast(), size, &raw mut n) != 0).then_some(number)
    }
}

/// Lets an elevated Task Winlu manage processes of other accounts, like Task Manager does.
fn enable_debug_privilege() {
    // SAFETY: the token handle is owned here and all pointers are to live locals.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) == 0 {
            return;
        }
        let token = Handle(token);
        let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        if LookupPrivilegeValueW(std::ptr::null(), wide("SeDebugPrivilege").as_ptr(), &raw mut tp.Privileges[0].Luid) != 0 {
            AdjustTokenPrivileges(token.0, 0, &raw const tp, 0, std::ptr::null_mut(), std::ptr::null_mut());
        }
    }
}

/// Runs one action in an elevated copy of this program, after the UAC prompt.
pub fn run_elevated(action: &Action) -> Result<String, ActionError> {
    let exe = std::env::current_exe().map_err(|e| ActionError::Other(e.to_string()))?;
    let json = serde_json::to_vec(action).map_err(|e| ActionError::Other(e.to_string()))?;
    let hex: String = json.iter().map(|b| format!("{b:02x}")).collect();
    let (verb, file, args) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&format!("--helper {hex}")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: args.as_ptr(),
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the returned process handle is owned here.
    unsafe {
        if ShellExecuteExW(&raw mut info) == 0 {
            return Err(match GetLastError() {
                ERROR_CANCELLED => ActionError::Cancelled,
                code => ActionError::Other(message(code)),
            });
        }
        let process = Handle(info.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(process.0, &raw mut code);
        super::helper_result(code as i32, "")
    }
}

/// For what the included typeface does not cover. Best first.
pub fn system_fonts() -> Vec<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
    vec![dir.join("segoeui.ttf")]
}

/// Windows 10 does not know these settings and keeps its own colours.
pub fn title_bar(window: &impl HasWindowHandle, back: [u8; 3], text: [u8; 3]) {
    let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) else { return };
    for (what, [r, g, b]) in [(DWMWA_CAPTION_COLOR, back), (DWMWA_TEXT_COLOR, text)] {
        let color = u32::from_le_bytes([r, g, b, 0]);
        // SAFETY: the window is open as long as it is borrowed, and the value has the size that is passed.
        unsafe { DwmSetWindowAttribute(h.hwnd.get() as HWND, what as u32, (&raw const color).cast(), size_of::<u32>() as u32) };
    }
}

/// Shows a message for when there is no window, and waits until the user has read it. Windows does
/// not show anywhere what a program writes to stderr.
pub fn complain(text: &str) {
    complain_as("Task Winlu", text);
}

fn complain_as(title: &str, text: &str) {
    let (title, text) = (wide(title), wide(text));
    let show = move || {
        // SAFETY: both strings outlive the call.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR | MB_SETFOREGROUND) };
    };
    // On this thread, the broken window would get messages while the box is open.
    std::thread::spawn(show).join().ok();
}

pub fn wishes() -> Wishes {
    let mut on: BOOL = 1;
    // SAFETY: this setting is one BOOL, and the pointer is to a live local.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    let accent = registry::Key::open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM").and_then(|k| k.number("AccentColor"));
    // Red is in the lowest byte.
    Wishes { dark: None, calm: Some(on == 0), accent: accent.map(|c| [c as u8, (c >> 8) as u8, (c >> 16) as u8]) }
}

/// Kernel handle that closes itself.
struct Handle(HANDLE);

// SAFETY: a kernel handle belongs to the process, and any of its threads may use it.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: this type is only built around handles it owns.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Text up to the first NUL.
fn narrow(s: &[u16]) -> String {
    String::from_utf16_lossy(s.split(|c| *c == 0).next().unwrap_or_default())
}

/// # Safety
/// `p` must be null or point to a NUL-terminated string.
unsafe fn from_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: the caller guarantees a terminator.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

/// Windows' own text for an error code.
fn message(code: u32) -> String {
    std::io::Error::from_raw_os_error(code as i32).to_string()
}

fn last_error() -> ActionError {
    // SAFETY: no preconditions.
    error(unsafe { GetLastError() })
}

fn error(code: u32) -> ActionError {
    match code {
        ERROR_ACCESS_DENIED | ERROR_PRIVILEGE_NOT_HELD | ERROR_ELEVATION_REQUIRED => ActionError::NeedsAdmin,
        c => ActionError::Other(message(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn a_complaint_stays_until_the_user_has_read_it() {
        let title = format!("Task Winlu test {}", std::process::id());
        let box_title = wide(&title);
        let reader = std::thread::spawn(move || complain_as(&title, "no OpenGL \u{2013} sorry"));
        let start = Instant::now();
        // SAFETY: only strings and windows of this test are used, and the buffer has the size that is passed.
        unsafe {
            let shown = loop {
                let w = FindWindowW(std::ptr::null(), box_title.as_ptr());
                let text = FindWindowExW(w, std::ptr::null_mut(), wide("Static").as_ptr(), wide("no OpenGL \u{2013} sorry").as_ptr());
                if !w.is_null() && !text.is_null() {
                    break w;
                }
                assert!(start.elapsed() < Duration::from_secs(10), "nothing was shown");
                std::thread::sleep(Duration::from_millis(20));
            };
            assert!(!reader.is_finished());
            PostMessageW(shown, WM_CLOSE, 0, 0);
        }
        reader.join().unwrap();
    }
}
