//! The web, through Windows itself, which knows its certificates and its proxy.

use super::{ActionError, message, wide};
use std::ffi::c_void;
use std::ptr::null;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

/// Closes itself.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: `own` only lets handles through that WinHTTP has just opened.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn own(h: *mut c_void) -> Result<Handle, String> {
    if h.is_null() { Err(error()) } else { Ok(Handle(h)) }
}

fn done(r: i32) -> Result<(), String> {
    if r == 0 { Err(error()) } else { Ok(()) }
}

fn error() -> String {
    // SAFETY: no preconditions.
    let code = unsafe { GetLastError() };
    // Windows has no text for these in the place where `message` looks.
    match code {
        ERROR_WINHTTP_TIMEOUT => "the server did not answer in time".into(),
        ERROR_WINHTTP_NAME_NOT_RESOLVED | ERROR_WINHTTP_CANNOT_CONNECT => "there is no connection to the server".into(),
        ERROR_WINHTTP_CONNECTION_ERROR => "the connection broke off".into(),
        _ => message(code),
    }
}

/// What is at `url`, if it has no more than `most` bytes.
pub fn fetch(url: &str, most: usize) -> Result<Vec<u8>, String> {
    const ODD: &str = "not a web address";
    let (scheme, rest) = url.split_once("://").ok_or(ODD)?;
    let (host, path) = rest.split_once('/').ok_or(ODD)?;
    let secure = scheme == "https";
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| ODD)?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let (agent, host, get, path) = (wide("taskwinlu"), wide(host), wide("GET"), wide(&format!("/{path}")));
    let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
    let (mut all, mut part) = (Vec::new(), [0u8; 8192]);
    // SAFETY: the strings and the buffers outlive the calls and are passed with their own sizes.
    // Every handle is checked by `own`, and the request is closed before what it belongs to.
    unsafe {
        let session = own(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        done(WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000))?;
        let server = own(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let request =
            own(WinHttpOpenRequest(server.0, get.as_ptr(), path.as_ptr(), null(), null(), null(), flags))?;
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, std::ptr::null_mut()))?;
        let (mut status, mut size) = (0u32, 4);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        done(WinHttpQueryHeaders(request.0, what, null(), (&raw mut status).cast(), &raw mut size, std::ptr::null_mut()))?;
        if status != 200 {
            return Err(format!("the server answered {status}"));
        }
        loop {
            let mut n = 0;
            done(WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &raw mut n))?;
            if n == 0 {
                break;
            }
            all.extend_from_slice(&part[..n as usize]);
            if all.len() > most {
                return Err("the answer is too long".into());
            }
        }
    }
    Ok(all)
}

/// Shows `url` in the browser of the user. Explorer does it without the administrator rights that
/// this program may have.
pub fn open_page(url: &str) -> Result<(), ActionError> {
    std::process::Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(|e| ActionError::Other(e.to_string()))
}
