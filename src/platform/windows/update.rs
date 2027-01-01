//! A new version takes the place of the file that runs. Windows lets a running program be renamed,
//! but not overwritten or deleted, so the old one steps aside until the next start.

use super::shortcut::{make_way, quiet, shortcut};
use super::*;
use std::path::Path;
use std::time::Duration;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

/// The end of the name of the file in a release.
pub const UPDATE_KIND: &str = "windows.exe";

fn beside(program: &Path, end: &str) -> PathBuf {
    let mut name = program.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// Where a new version is kept until it is installed: in the same folder, so that renaming is enough.
pub fn update_file() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|own| beside(&own, ".new"))
}

/// The name after an update. One with a number in it, as it was downloaded, would be wrong from then
/// on. The new name stays the same, for the sake of everything that points to it.
fn lasting(own: &Path) -> PathBuf {
    let numbered = own.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("taskwinlu_"));
    let plain = own.with_file_name("taskwinlu.exe");
    if numbered && !plain.exists() { plain } else { own.to_owned() }
}

/// Returns the program to start after it.
pub fn install_update(file: &Path) -> Result<String, ActionError> {
    let own = std::env::current_exe().map_err(|e| ActionError::Other(e.to_string()))?;
    let program = lasting(&own);
    // The helper runs from the same file. The new version starts its own.
    make_way();
    if let Err(e) = replace(&own, file, &program) {
        shortcut();
        return Err(ActionError::Other(e.to_string()));
    }
    Ok(program.to_string_lossy().into_owned())
}

fn replace(own: &Path, new: &Path, program: &Path) -> std::io::Result<()> {
    // Without the new one, the old one must stay where it is.
    std::fs::metadata(new)?;
    let old = beside(program, ".old");
    std::fs::rename(own, &old)?;
    std::fs::rename(new, program).inspect_err(|_| _ = std::fs::rename(&old, own))
}

/// Deletes what an update has left, as soon as the old program has ended, and a download that was
/// never installed.
pub fn forget_old() {
    let Ok(own) = std::env::current_exe() else { return };
    forget(beside(&own, ".old"));
    forget(beside(&own, ".new"));
}

fn forget(old: PathBuf) {
    if old.exists() {
        std::thread::spawn(move || {
            for _ in 0..40 {
                if std::fs::remove_file(&old).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }
}

pub fn start(program: &Path) -> std::io::Result<()> {
    // SAFETY: no preconditions.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let mut next = quiet(program).spawn()?;
    for _ in 0..100 {
        let mut pid = 0;
        // SAFETY: the number is a live local. Without a window in front it stays 0.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &raw mut pid) };
        if pid == next.id() || next.try_wait()?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Windows lets a program open its window in front only if the one that starts it is there. So a
/// window that nobody sees keeps this program in front while its own one closes.
pub fn stay_in_front() {
    let (class, look) = (wide("STATIC"), WS_POPUP | WS_VISIBLE);
    let none = std::ptr::null_mut();
    // SAFETY: the class belongs to Windows, and its name outlives the call. The window ends with this program.
    unsafe {
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), std::ptr::null(), look, 0, 0, 0, 0, none, none, none, std::ptr::null());
        SetForegroundWindow(window);
    }
}

pub fn sha256(data: &[u8]) -> Result<String, String> {
    let mut sum = [0u8; 32];
    let size = u32::try_from(data.len()).map_err(|e| e.to_string())?;
    // SAFETY: both buffers are passed with their own sizes, and there is no secret.
    let status = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), size, sum.as_mut_ptr(), 32)
    };
    if status != 0 {
        return Err(format!("Windows cannot make a checksum ({status:#x})"));
    }
    Ok(sum.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_running_program_is_replaced() {
        let dir = std::env::temp_dir().join(format!("taskwinlu-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (own, new) = (dir.join("taskwinlu_0.1.0_windows (1).exe"), dir.join("new"));
        let (program, old) = (dir.join("taskwinlu.exe"), dir.join("taskwinlu.exe.old"));
        std::fs::copy(r"C:\Windows\System32\ping.exe", &own).unwrap();
        let mut runs = quiet(&own).args(["-n", "60", "127.0.0.1"]).spawn().unwrap();
        assert_eq!(lasting(&own), program);

        // Without a new file, nothing changes.
        assert!(replace(&own, &new, &program).is_err());
        assert!(own.exists() && !old.exists());

        std::fs::write(&new, "new").unwrap();
        replace(&own, &new, &program).unwrap();
        assert_eq!(std::fs::read(&program).unwrap(), b"new");
        assert!(old.exists() && !own.exists() && !new.exists());
        // A name without a number stays, and so does one whose plain name has another use.
        assert_eq!(lasting(&program), program);
        assert_eq!(lasting(&own), own);

        // The old file goes once its program has ended.
        assert!(std::fs::remove_file(&old).is_err(), "it does not run, so this tests nothing");
        forget(old.clone());
        runs.kill().unwrap();
        runs.wait().unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while old.exists() {
            assert!(Instant::now() < end, "the old file is still there");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
