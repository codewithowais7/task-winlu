//! The end of the session. Windows tells only windows when the user signs out or shuts down, so
//! this adds a hidden one, which is also there while Task Winlu is in the tray.

use super::super::finish;
use super::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn watch_end() {
    hidden_window();
}

/// `None` if there cannot be one.
fn hidden_window() -> Option<isize> {
    let (ready, window) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let class = wide("TaskWinluSession");
        let none = std::ptr::null_mut();
        // SAFETY: the names outlive the calls, and the window lives on this thread.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class.as_ptr(), ..Default::default() };
            RegisterClassW(&raw const wc);
            let w = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, none, none, instance, std::ptr::null());
            if w.is_null() {
                return;
            }
            ready.send(w as isize).ok();
            let mut m = MSG::default();
            while GetMessageW(&raw mut m, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&raw const m);
            }
        }
    });
    window.recv().ok()
}

unsafe extern "system" fn procedure(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows waits for this answer before it stops the program.
    if msg == WM_ENDSESSION && wp != 0 {
        finish();
        return 0;
    }
    // SAFETY: these are the arguments Windows has passed.
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::on_end;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    #[test]
    fn it_saves_before_windows_ends_the_session() {
        static SAVED: AtomicU32 = AtomicU32::new(0);
        on_end(|| _ = SAVED.fetch_add(1, SeqCst));
        let w = hidden_window().unwrap() as HWND;
        // SAFETY: the window belongs to this test. `SendMessageW` returns when it has answered.
        let send = |msg, wp| unsafe { SendMessageW(w, msg, wp, 0) };
        // Everybody is asked first, and another program may still refuse.
        assert_eq!(send(WM_QUERYENDSESSION, 0), 1);
        send(WM_ENDSESSION, 0);
        assert_eq!(SAVED.load(SeqCst), 0);
        send(WM_ENDSESSION, 1);
        send(WM_ENDSESSION, 1);
        assert_eq!(SAVED.load(SeqCst), 1);
    }
}
