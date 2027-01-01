//! A new version comes as a package, and the package manager puts it in the place of the old one.

use super::*;
use std::io::Write;

/// The end of the name of the file in a release.
pub const UPDATE_KIND: &str = "amd64.deb";
const PROGRAM: &str = "/usr/bin/taskwinlu";

/// Where a new version is kept until it is installed. `None` if this one did not come as a package.
pub fn update_file() -> Option<PathBuf> {
    let own = own_file(std::env::current_exe().ok()?);
    let dirs = directories::ProjectDirs::from("", "", "taskwinlu")?;
    (own == Path::new(PROGRAM)).then(|| dirs.cache_dir().join("update.deb"))
}

/// Returns the program to start after it.
pub fn install_update(file: &Path) -> Result<String, ActionError> {
    let other = |e: std::io::Error| ActionError::Other(e.to_string());
    let out = Command::new("pkexec").args(["/usr/bin/apt-get", "install", "--yes"]).arg(file).stdin(Stdio::null()).output();
    let out = out.map_err(other)?;
    match out.status.code() {
        Some(0) => {
            std::fs::remove_file(file).ok();
            Ok(PROGRAM.into())
        }
        // pkexec: 126 = dialog dismissed, 127 = not authorized.
        Some(126 | 127) => Err(ActionError::Cancelled),
        _ => {
            let text = String::from_utf8_lossy(&out.stderr);
            let why = text.lines().find(|l| l.starts_with("E:")).unwrap_or("the package manager refused");
            Err(ActionError::Other(why.into()))
        }
    }
}

pub fn start(program: &Path) -> std::io::Result<()> {
    Command::new(program).stdin(Stdio::null()).spawn().map(drop)
}

pub fn sha256(data: &[u8]) -> Result<String, String> {
    let sum = || -> std::io::Result<String> {
        let mut tool = Command::new("sha256sum").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        // It prints only after it has read everything, and the pipe closes here.
        tool.stdin.take().map_or(Ok(()), |mut pipe| pipe.write_all(data))?;
        Ok(String::from_utf8_lossy(&tool.wait_with_output()?.stdout).into_owned())
    };
    sum().map_err(|e| e.to_string())?.split(' ').next().map(str::to_owned).ok_or_else(|| "no checksum".into())
}
