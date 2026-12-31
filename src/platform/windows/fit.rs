//! The first place of the window. Windows only makes sure that its title bar can be reached. On a
//! small screen, or with a scaling of 125% or more, the lower end was below the taskbar.

use super::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Moves a new window to where all of it can be seen, and makes it smaller if it has to be.
pub fn fit(window: &impl HasWindowHandle) {
    if let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) {
        show_all(h.hwnd.get() as HWND);
    }
}

fn show_all(w: HWND) {
    let Some((now, room)) = places(w) else { return };
    let (x, width) = within((now.left, now.right), (room.left, room.right));
    let (y, height) = within((now.top, now.bottom), (room.top, room.bottom));
    // SAFETY: Windows checks the window itself.
    unsafe { SetWindowPos(w, std::ptr::null_mut(), x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Where the window is, and the room for windows on its screen.
fn places(w: HWND) -> Option<(RECT, RECT)> {
    let mut now = RECT::default();
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: Windows checks the window itself, and both pointers are to live locals.
    let known = unsafe {
        GetWindowRect(w, &raw mut now) != 0
            && GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &raw mut screen) != 0
    };
    known.then_some((now, screen.rcWork))
}

/// Start and length of what goes from `a` to `b`, moved and cut so that it is between `from` and `to`.
fn within((a, b): (i32, i32), (from, to): (i32, i32)) -> (i32, i32) {
    let size = (b - a).min(to - from);
    (a.clamp(from, to - size), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_moved_and_only_made_smaller_if_that_is_not_enough() {
        // It fits already.
        assert_eq!(within((26, 825), (0, 1032)), (26, 799));
        // 1920 x 1080 with a scaling of 125%, and 1366 x 768.
        assert_eq!(within((96, 1093), (0, 1020)), (23, 997));
        assert_eq!(within((156, 955), (0, 720)), (0, 720));
        // The taskbar is on the left, and another screen is on the left of the first one.
        assert_eq!(within((26, 1222), (60, 1920)), (60, 1196));
        assert_eq!(within((-400, 796), (-1920, 0)), (-1196, 1196));
    }

    #[test]
    fn all_of_a_new_window_can_be_seen() {
        let (class, none) = (wide("STATIC"), std::ptr::null_mut());
        // SAFETY: the name outlives the call, and the window belongs to this test.
        unsafe {
            let w = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPEDWINDOW, 50, 50, 700, 9000, none, none, none, std::ptr::null());
            let outside = places(w).unwrap();
            show_all(w);
            let (now, room) = places(w).unwrap();
            DestroyWindow(w);
            assert!(outside.0.bottom > room.bottom, "the window was too high at first");
            assert!(now.top >= room.top && now.bottom <= room.bottom, "from {} to {}, room to {}", now.top, now.bottom, room.bottom);
            assert_eq!((now.left, now.right - now.left), (50, 700), "it only changes what it has to");
        }
    }
}
