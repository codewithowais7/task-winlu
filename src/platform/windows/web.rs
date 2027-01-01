//! The web, through Windows itself, which knows its certificates and its proxy.

use super::{ActionError, message, narrow, wide};
use std::ffi::c_void;
use std::net::{TcpStream, ToSocketAddrs};
use std::ptr::null;
use std::sync::mpsc::channel;
use std::time::Duration;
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
    let mut url = url.to_owned();
    for _ in 0..5 {
        match ask(&url, most)? {
            Answer::Here(data) => return Ok(data),
            Answer::There(next) if url.starts_with("https:") && !next.starts_with("https:") => {
                return Err("the server points to a page that is not safe".into());
            }
            Answer::There(next) => url = next,
        }
    }
    Err("the server points from one page to the next".into())
}

enum Answer {
    Here(Vec<u8>),
    There(String),
}

/// The address of `host` that answers first. WinHTTP tries one after the other, and its time is over
/// before it gives up the first one. So a single server that is out of reach would block everything,
/// each time again. `None` if there is no choice.
fn quickest(host: &str, port: u16) -> Option<String> {
    let all: Vec<_> = (host, port).to_socket_addrs().ok()?.collect();
    if all.len() < 2 {
        return None;
    }
    let (found, first) = channel();
    for address in all {
        let found = found.clone();
        std::thread::spawn(move || {
            if TcpStream::connect_timeout(&address, Duration::from_secs(10)).is_ok() {
                found.send(address.ip().to_string()).ok();
            }
        });
    }
    drop(found);
    first.recv().ok()
}

fn ask(url: &str, most: usize) -> Result<Answer, String> {
    const ODD: &str = "not a web address";
    let (scheme, rest) = url.split_once("://").ok_or(ODD)?;
    let (host, path) = rest.split_once('/').ok_or(ODD)?;
    let secure = scheme == "https";
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| ODD)?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let address = quickest(host, port).map(|a| wide(&a));
    let (agent, host, get, path) = (wide("taskwinlu"), wide(host), wide("GET"), wide(&format!("/{path}")));
    let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
    let (mut all, mut part) = (Vec::new(), [0u8; 8192]);
    // SAFETY: the strings and the buffers outlive the calls and are passed with their own sizes.
    // Every handle is checked by `own`, and the request is closed before what it belongs to.
    unsafe {
        let session = own(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        done(WinHttpSetTimeouts(session.0, 15_000, 60_000, 15_000, 30_000))?;
        let server = own(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let request =
            own(WinHttpOpenRequest(server.0, get.as_ptr(), path.as_ptr(), null(), null(), null(), flags))?;
        // `fetch` goes on to the next page itself, because that one is on other servers.
        let stay = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        done(WinHttpSetOption(request.0, WINHTTP_OPTION_REDIRECT_POLICY, (&raw const stay).cast(), 4))?;
        if let Some(a) = &address {
            // An older Windows does not know this. Then it takes longer, as the time above allows.
            WinHttpSetOption(request.0, WINHTTP_OPTION_RESOLUTION_HOSTNAME, a.as_ptr().cast(), a.len() as u32 - 1);
        }
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, std::ptr::null_mut()))?;
        let (mut status, mut size) = (0u32, 4);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        done(WinHttpQueryHeaders(request.0, what, null(), (&raw mut status).cast(), &raw mut size, std::ptr::null_mut()))?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let mut next = vec![0u16; 8192];
            let mut size = size_of_val(&*next) as u32;
            done(WinHttpQueryHeaders(request.0, WINHTTP_QUERY_LOCATION, null(), next.as_mut_ptr().cast(), &raw mut size, std::ptr::null_mut()))?;
            return Ok(Answer::There(narrow(&next)));
        }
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
    Ok(Answer::Here(all))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn it_goes_on_to_the_address_that_answers() {
        // `localhost` is also `::1`, where nobody listens.
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        let asked = std::thread::spawn(move || {
            let mut asked = Vec::new();
            let answers = [format!("302 Found\r\nLocation: http://localhost:{port}/b?x=1\r\nContent-Length: 0"), "200 OK\r\nContent-Length: 2".into()];
            for answer in &answers {
                // `quickest` only knocks.
                let text = loop {
                    let (mut call, _) = door.accept().unwrap();
                    let mut buf = [0u8; 4096];
                    let n = call.read(&mut buf).unwrap_or(0);
                    if n > 0 {
                        let body = if answer.starts_with("200") { "ok" } else { "" };
                        write!(call, "HTTP/1.1 {answer}\r\nConnection: close\r\n\r\n{body}").unwrap();
                        break String::from_utf8_lossy(&buf[..n]).into_owned();
                    }
                };
                asked.push(text);
            }
            asked
        });
        assert_eq!(fetch(&format!("http://localhost:{port}/a"), 10).as_deref(), Ok(&b"ok"[..]));
        let asked = asked.join().unwrap();
        assert!(asked[0].starts_with("GET /a ") && asked[1].starts_with("GET /b?x=1 "), "{asked:?}");
        assert!(asked[1].contains(&format!("Host: localhost:{port}")), "{asked:?}");
    }
}
