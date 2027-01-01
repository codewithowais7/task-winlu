//! The web, through programs that a desktop has. They know its certificates and its proxy.

use super::{ActionError, Command, Stdio};

/// What is at `url`, if it has no more than `most` bytes.
pub fn fetch(url: &str, most: usize) -> Result<Vec<u8>, String> {
    let mut curl = Command::new("curl");
    // The files with the user's own settings could change what is sent, and where to.
    curl.args(["--disable", "--silent", "--show-error", "--fail", "--location", "--proto-redir", "=https"]);
    // It may take long, but not stand still.
    curl.args(["--connect-timeout", "15", "--speed-time", "15", "--speed-limit", "100"]);
    curl.args(["--max-filesize", &most.to_string(), "--user-agent", "taskwinlu", url]);
    let mut wget = Command::new("wget");
    wget.args(["--no-config", "--no-hsts", "--no-verbose", "--tries=1", "--timeout=15"]);
    wget.args(["--user-agent=taskwinlu", "--output-document=-", url]);
    for tool in [&mut curl, &mut wget] {
        match tool.stdin(Stdio::null()).output() {
            Ok(out) if out.status.success() => return Ok(out.stdout),
            Ok(out) => return Err(String::from_utf8_lossy(&out.stderr).trim().into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("neither curl nor wget is installed".into())
}

/// Shows `url` in the browser of the user.
pub fn open_page(url: &str) -> Result<(), ActionError> {
    let mut c = Command::new("xdg-open");
    match c.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err(ActionError::Other("no web browser is available".into())),
    }
}
