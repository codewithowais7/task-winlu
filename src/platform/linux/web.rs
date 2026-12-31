//! The web, through programs that a desktop has. They know its certificates and its proxy.

use super::{ActionError, Command, Stdio};

/// The text at `url`.
pub fn fetch(url: &str) -> Result<String, String> {
    let mut curl = Command::new("curl");
    // The files with the user's own settings could change what is sent, and where to.
    curl.args(["--disable", "--silent", "--show-error", "--fail", "--location", "--proto-redir", "=https"]);
    curl.args(["--max-time", "15", "--max-filesize", "1000000", "--user-agent", "taskwinlu", url]);
    let mut wget = Command::new("wget");
    wget.args(["--no-config", "--no-hsts", "--no-verbose", "--tries=1", "--timeout=15"]);
    wget.args(["--user-agent=taskwinlu", "--output-document=-", url]);
    for tool in [&mut curl, &mut wget] {
        match tool.stdin(Stdio::null()).output() {
            Ok(out) if out.status.success() => return String::from_utf8(out.stdout).map_err(|e| e.to_string()),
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
