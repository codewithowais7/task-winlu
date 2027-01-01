//! Win+Shift+Esc opens Task Winlu. Ctrl+Shift+Esc belongs to the task manager of Windows.
//!
//! Windows tells only a program that is running about a key. So a second copy of this one waits
//! for it, without a window and without measuring anything. It starts when the user signs in, as
//! an entry in their own list of startup apps, where they can see it and turn it off.

use super::super::Shortcut;
use super::registry::Key;
use super::*;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const SHORTCUT: &str = "Win+Shift+Esc";
pub const SHORTCUT_NOTE: &str = "From anywhere, also while Task Winlu is closed. A small helper waits for the keys and starts with Windows";
/// How this program is started to wait for the keys.
pub const WAIT: &str = "--wait-for-shortcut";

const KEYS: (HOT_KEY_MODIFIERS, VIRTUAL_KEY) = (MOD_WIN | MOD_SHIFT, VK_ESCAPE);
const ENTRY: &str = "Task Winlu shortcut";
/// An event that exists while the helper waits. Setting it ends the helper.
const HELPER: &str = r"Local\Task Winlu shortcut";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows keeps which entries of `RUN` are switched off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const PATIENCE: Duration = Duration::from_secs(3);

/// What the keys do now. When they should open Task Winlu but nobody waits for them, or an older
/// copy of the program does, this puts it right.
pub fn shortcut() -> Shortcut {
    if raised() {
        return Shortcut::Unavailable("Open Task Winlu without administrator rights to change this".into());
    }
    let taken = || Shortcut::Taken("Another program".into());
    match entry(ENTRY) {
        Some(command) => match own_command() {
            // A build of a developer leaves the installed one alone.
            Ok(own) if own != command && !cfg!(debug_assertions) => match enable() {
                Ok(()) => Shortcut::On,
                Err(_) => taken(),
            },
            _ if waits(HELPER) || start().is_ok() => Shortcut::On,
            _ => taken(),
        },
        None if waits(HELPER) || are_free(KEYS) => Shortcut::Off,
        None => taken(),
    }
}

pub fn set_shortcut(on: bool) -> Result<(), ActionError> {
    if raised() {
        return Err(ActionError::Other("open Task Winlu without administrator rights for this".into()));
    }
    if on { enable() } else { disable() }
}

/// There is no installer that could have asked the user.
pub fn installed() -> bool {
    false
}

fn enable() -> Result<(), ActionError> {
    stop(HELPER);
    if !are_free(KEYS) {
        return Err(ActionError::Other(format!("another program already has {SHORTCUT}")));
    }
    set_entry(ENTRY, Some(&own_command()?))?;
    start()
}

fn disable() -> Result<(), ActionError> {
    stop(HELPER);
    set_entry(ENTRY, None)
}

/// Ends the helper, which keeps the file of this program in use. `shortcut` starts it again.
pub fn make_way() {
    if !raised() {
        stop(HELPER);
    }
}

/// Whether the user let this copy of the program run as administrator. What it starts would be one
/// as well. Where Windows never asks, all programs are alike.
fn raised() -> bool {
    // SAFETY: this handle of the own process is always valid.
    let kind = unsafe { token_number(GetCurrentProcess(), TokenElevationType) };
    kind == Some(TokenElevationTypeFull as u32)
}

fn own_command() -> Result<String, ActionError> {
    let exe = std::env::current_exe().map_err(|e| ActionError::Other(e.to_string()))?;
    Ok(command(&exe))
}

fn command(exe: &Path) -> String {
    format!("\"{}\" {WAIT}", exe.display())
}

/// What starts with Windows under this name. `None` also when the user has switched it off.
fn entry(name: &str) -> Option<String> {
    let command = Key::open(HKEY_CURRENT_USER, RUN)?.string(name)?;
    let flag = Key::open(HKEY_CURRENT_USER, APPROVED).and_then(|k| k.bytes(name)?.first().copied());
    // An odd first byte means off.
    flag.is_none_or(|b| b & 1 == 0).then_some(command)
}

fn set_entry(name: &str, command: Option<&str>) -> Result<(), ActionError> {
    // Without a word there, an entry is switched on.
    Key::create(HKEY_CURRENT_USER, APPROVED).and_then(|k| k.remove(name)).map_err(error)?;
    let run = Key::create(HKEY_CURRENT_USER, RUN).map_err(error)?;
    match command {
        Some(c) => run.set_string(name, c),
        None => run.remove(name),
    }
    .map_err(error)
}

/// Starts the helper and waits until it hears the keys.
fn start() -> Result<(), ActionError> {
    let other = |e: std::io::Error| ActionError::Other(e.to_string());
    let mut helper = quiet(&std::env::current_exe().map_err(other)?).arg(WAIT).spawn().map_err(other)?;
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        if waits(HELPER) {
            return Ok(());
        }
        if helper.try_wait().map_err(other)?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(ActionError::Other(format!("the helper for {SHORTCUT} does not start")))
}

pub fn quiet(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its folder can then be renamed or removed while the program runs.
    if let Some(home) = std::env::var_os("USERPROFILE").filter(|h| Path::new(h).is_dir()) {
        c.current_dir(home);
    }
    c
}

/// The helper itself. It runs until it is told to stop, or ends at once when the keys have another use.
pub fn wait_for_shortcut() -> bool {
    hear(HELPER, KEYS, || {
        // Windows lets only the program that got the key put a window in front. This passes it on.
        // SAFETY: no preconditions.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        if let Ok(exe) = std::env::current_exe() {
            quiet(&exe).spawn().ok();
        }
    })
}

/// Calls `pressed` for each time the keys are pressed, until `stop`. `false` if they are not free.
fn hear(name: &str, (held, key): (HOT_KEY_MODIFIERS, VIRTUAL_KEY), mut pressed: impl FnMut()) -> bool {
    // SAFETY: the names outlive the calls, the event is owned here, and the message is a live local.
    unsafe {
        if RegisterHotKey(std::ptr::null_mut(), 1, held | MOD_NOREPEAT, u32::from(key)) == 0 {
            return false;
        }
        let stop = Handle(CreateEventW(std::ptr::null(), 1, 0, wide(name).as_ptr()));
        let mut m = MSG::default();
        while !stop.0.is_null() && MsgWaitForMultipleObjects(1, &raw const stop.0, 0, INFINITE, QS_ALLINPUT) == WAIT_OBJECT_0 + 1 {
            while PeekMessageW(&raw mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if m.message == WM_HOTKEY {
                    pressed();
                }
            }
        }
        UnregisterHotKey(std::ptr::null_mut(), 1);
        !stop.0.is_null()
    }
}

fn are_free((held, key): (HOT_KEY_MODIFIERS, VIRTUAL_KEY)) -> bool {
    // SAFETY: plain values. What is registered here is given back at once, on the same thread.
    unsafe {
        let free = RegisterHotKey(std::ptr::null_mut(), 2, held, u32::from(key)) != 0;
        if free {
            UnregisterHotKey(std::ptr::null_mut(), 2);
        }
        free
    }
}

fn open_event(name: &str) -> Option<Handle> {
    // SAFETY: the name outlives the call, and the handle is owned here.
    let event = Handle(unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()) });
    (!event.0.is_null()).then_some(event)
}

/// Whether somebody hears the keys.
fn waits(name: &str) -> bool {
    open_event(name).is_some()
}

/// Ends the one that waits, if there is one, and comes back when it is gone.
fn stop(name: &str) {
    let Some(event) = open_event(name) else { return };
    // SAFETY: the handle is open.
    unsafe { SetEvent(event.0) };
    drop(event);
    let end = Instant::now() + PATIENCE;
    while waits(name) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;

    fn name(what: &str) -> String {
        format!("Task Winlu test {what} {}", std::process::id())
    }

    #[test]
    fn the_keys_are_heard_until_the_end() {
        // Keys that no keyboard has.
        let keys = (MOD_WIN | MOD_SHIFT | MOD_CONTROL | MOD_ALT, VK_F24);
        let event = format!(r"Local\{}", name("keys"));
        assert!(!waits(&event) && are_free(keys));
        let (tx, heard) = channel();
        let (id, thread) = channel();
        let helper = std::thread::spawn({
            let event = event.clone();
            move || {
                // SAFETY: no preconditions.
                id.send(unsafe { GetCurrentThreadId() }).unwrap();
                hear(&event, keys, move || tx.send(()).unwrap())
            }
        });
        let thread = thread.recv().unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !waits(&event) {
            assert!(Instant::now() < end, "it does not wait");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!are_free(keys));
        for _ in 0..3 {
            // SAFETY: plain values. This is what Windows does when the keys are pressed.
            assert_ne!(unsafe { PostThreadMessageW(thread, WM_HOTKEY, 1, 0) }, 0);
            heard.recv_timeout(Duration::from_secs(10)).expect("the keys were not heard");
        }
        // A second one ends at once, and the first one stays.
        assert!(!hear(&event, keys, || ()));
        assert!(waits(&event));
        stop(&event);
        assert!(helper.join().unwrap());
        assert!(!waits(&event) && are_free(keys));
    }

    #[test]
    fn the_entry_in_the_list_of_startup_apps() {
        let name = name("entry");
        assert_eq!(entry(&name), None);
        let own = command(Path::new(r"C:\Some folder\taskwinlu.exe"));
        assert_eq!(own, r#""C:\Some folder\taskwinlu.exe" --wait-for-shortcut"#);
        set_entry(&name, Some(&own)).unwrap();
        assert_eq!(entry(&name).as_deref(), Some(&*own));
        // Somebody switches it off in the list, and on again here.
        Key::create(HKEY_CURRENT_USER, APPROVED).unwrap().set_binary(&name, &[3, 0, 0, 0]).unwrap();
        assert_eq!(entry(&name), None);
        set_entry(&name, Some(&own)).unwrap();
        assert_eq!(entry(&name).as_deref(), Some(&*own));
        set_entry(&name, None).unwrap();
        assert_eq!(entry(&name), None);
        for list in [RUN, APPROVED] {
            assert_eq!(Key::open(HKEY_CURRENT_USER, list).and_then(|k| k.bytes(&name)), None, "{list}");
        }
        // Nothing there is not a mistake.
        set_entry(&name, None).unwrap();
    }
}
