//! Windows backend: NT system information, PDH, SCM, registry and IP Helper.

mod collect;
mod control;
mod gpu;
mod icon;
mod pdh;
mod registry;
mod sockets;

pub use icon::{icon, icon_key};

use super::{Collector, Control, Fonts, GpuProbe};
use crate::telemetry::model::{Action, ActionError};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;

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
    // SAFETY: the token handle is owned here and the buffer matches the requested class.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return false;
        }
        let token = Handle(token);
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        GetTokenInformation(token.0, TokenElevation, (&raw mut e).cast(), size, &raw mut n) != 0
            && e.TokenIsElevated != 0
    }
}

/// Lets an elevated Taskdeck manage processes of other accounts, like Task Manager does.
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

pub fn system_fonts() -> Fonts {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
    Fonts {
        text: vec![dir.join("segoeui.ttf")],
        strong: vec![dir.join("seguisb.ttf"), dir.join("segoeuib.ttf")],
        mono: vec![dir.join("consola.ttf")],
    }
}

/// Kernel handle that closes itself.
struct Handle(HANDLE);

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
