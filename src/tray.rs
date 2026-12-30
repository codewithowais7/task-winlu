//! Tray icon with live CPU and memory bars. It runs on its own thread, so it keeps
//! working while the window, and the GPU memory it needs, is gone.

use crate::telemetry::engine::Shared;
use crossbeam_channel::Receiver;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Quit,
}

const REFRESH: Duration = Duration::from_secs(3);
const SIZE: usize = 22;

pub struct Tray {
    pub events: Receiver<TrayEvent>,
    _backend: os::Backend,
}

impl Tray {
    /// Fails where the desktop has no tray, e.g. GNOME without the AppIndicator extension.
    pub fn start(shared: Arc<Shared>) -> Result<Self, String> {
        let (tx, events) = crossbeam_channel::unbounded();
        Ok(Self { events, _backend: os::start(shared, tx)? })
    }

    /// Blocks until the user picks something, while the process has no window.
    pub fn wait(&self) -> TrayEvent {
        loop {
            match self.events.recv_timeout(Duration::from_millis(250)) {
                Ok(e) => return e,
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return TrayEvent::Show,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => os::pump(),
            }
        }
    }
}

fn load(s: &Shared) -> (f32, f32) {
    let s = s.snapshot();
    (s.cpu.usage, s.mem.percent())
}

fn tooltip((cpu, mem): (f32, f32)) -> String {
    format!("Taskdeck: CPU {cpu:.0}%, memory {mem:.0}%")
}

/// Two vertical bars as `[a, r, g, b]` pixels, top row first.
fn pixels((cpu, mem): (f32, f32)) -> Vec<[u8; 4]> {
    let mut out = vec![[0; 4]; SIZE * SIZE];
    for (x0, v, rgb) in [(2, cpu, [0x39, 0x87, 0xE5]), (12, mem, [0x19, 0x9E, 0x70])] {
        let filled = (v / 100.0 * 18.0).round().clamp(1.0, 18.0) as usize;
        for y in 2..20 {
            let [r, g, b] = if 20 - y <= filled { rgb } else { [0x55, 0x5D, 0x6B] };
            for x in x0..x0 + 8 {
                out[y * SIZE + x] = [255, r, g, b];
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use crossbeam_channel::Sender;
    use ksni::blocking::{Handle, TrayMethods};

    pub struct Backend {
        handle: Handle<Item>,
        _stop: Sender<()>,
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            self.handle.shutdown();
        }
    }

    pub fn pump() {}

    struct Item {
        load: (f32, f32),
        tx: Sender<TrayEvent>,
        shared: Arc<Shared>,
    }

    impl Item {
        fn send(&self, e: TrayEvent) {
            self.tx.send(e).ok();
            self.shared.repaint();
        }
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "taskdeck".into()
        }
        fn title(&self) -> String {
            tooltip(self.load)
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let data = pixels(self.load).into_iter().flatten().collect();
            vec![ksni::Icon { width: SIZE as i32, height: SIZE as i32, data }]
        }
        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip { title: tooltip(self.load), ..Default::default() }
        }
        fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
            self.send(TrayEvent::Show);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::StandardItem;
            vec![
                StandardItem { label: tooltip(self.load), enabled: false, ..Default::default() }.into(),
                ksni::MenuItem::Separator,
                StandardItem {
                    label: "Open Taskdeck".into(),
                    activate: Box::new(|t: &mut Self, _| t.send(TrayEvent::Show)),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Quit".into(),
                    activate: Box::new(|t: &mut Self, _| t.send(TrayEvent::Quit)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub fn start(shared: Arc<Shared>, tx: Sender<TrayEvent>) -> Result<Backend, String> {
        let item = Item { load: load(&shared), tx, shared: shared.clone() };
        let handle = item.spawn().map_err(|e| e.to_string())?;
        let (stop, stopped) = crossbeam_channel::bounded::<()>(0);
        let h = handle.clone();
        std::thread::spawn(move || {
            while stopped.recv_timeout(REFRESH) == Err(crossbeam_channel::RecvTimeoutError::Timeout) {
                let now = load(&shared);
                h.update(|t| t.load = now);
            }
        });
        Ok(Backend { handle, _stop: stop })
    }
}

#[cfg(target_os = "windows")]
mod os {
    use super::*;
    use crossbeam_channel::Sender;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CALLBACK: u32 = WM_APP + 1;
    const STOP: u32 = WM_APP + 2;
    const OPEN: usize = 1;
    const QUIT: usize = 2;

    pub struct Backend {
        window: isize,
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            // SAFETY: posting to a window that is already gone fails harmlessly.
            unsafe { PostMessageW(self.window as HWND, STOP, 0, 0) };
        }
    }

    /// The main thread still owns hidden windows, so broadcasts to it must be answered.
    pub fn pump() {
        let mut m = MSG::default();
        // SAFETY: standard message loop on live locals.
        unsafe {
            while PeekMessageW(&raw mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&raw const m);
                DispatchMessageW(&raw const m);
            }
        }
    }

    struct State {
        shared: Arc<Shared>,
        tx: Sender<TrayEvent>,
        taskbar_created: u32,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn start(shared: Arc<Shared>, tx: Sender<TrayEvent>) -> Result<Backend, String> {
        let (ready, started) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || run(shared, tx, &ready));
        match started.recv() {
            Ok(Some(window)) => Ok(Backend { window }),
            _ => Err("the notification area is not available".into()),
        }
    }

    fn run(shared: Arc<Shared>, tx: Sender<TrayEvent>, ready: &Sender<Option<isize>>) {
        let class = wide("TaskdeckTray");
        // SAFETY: the window lives on this thread, and `state` is freed only after its
        // message loop has ended.
        unsafe {
            let state =
                Box::into_raw(Box::new(State { shared, tx, taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) }));
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class.as_ptr(), ..Default::default() };
            RegisterClassW(&raw const wc);
            let none = std::ptr::null_mut();
            let w = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, none, none, instance, std::ptr::null());
            if w.is_null() {
                ready.send(None).ok();
                drop(Box::from_raw(state));
                return;
            }
            SetWindowLongPtrW(w, GWLP_USERDATA, state as isize);
            let added = notify(w, &*state, NIM_ADD);
            ready.send(added.then_some(w as isize)).ok();
            if added {
                SetTimer(w, 1, REFRESH.as_millis() as u32, None);
                let mut m = MSG::default();
                while GetMessageW(&raw mut m, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&raw const m);
                    DispatchMessageW(&raw const m);
                }
                notify(w, &*state, NIM_DELETE);
            }
            DestroyWindow(w);
            drop(Box::from_raw(state));
        }
    }

    unsafe fn notify(w: HWND, s: &State, op: NOTIFY_ICON_MESSAGE) -> bool {
        // SAFETY: the icon handle is destroyed after the shell has copied it.
        unsafe {
            let now = load(&s.shared);
            let icon = icon(now);
            let mut d = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: w,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: CALLBACK,
                hIcon: icon,
                ..Default::default()
            };
            let tip = wide(&tooltip(now));
            d.szTip[..tip.len()].copy_from_slice(&tip);
            let ok = Shell_NotifyIconW(op, &raw const d) != 0;
            DestroyIcon(icon);
            ok
        }
    }

    unsafe fn icon(now: (f32, f32)) -> HICON {
        let color: Vec<u8> = pixels(now).iter().flat_map(|[a, r, g, b]| [*b, *g, *r, *a]).collect();
        let mask = vec![0u8; SIZE.div_ceil(16) * 2 * SIZE];
        let n = SIZE as i32;
        // SAFETY: both pixel buffers have the size the bitmap parameters describe.
        unsafe {
            let c = CreateBitmap(n, n, 1, 32, color.as_ptr().cast());
            let m = CreateBitmap(n, n, 1, 1, mask.as_ptr().cast());
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: m, hbmColor: c };
            let icon = CreateIconIndirect(&raw const info);
            DeleteObject(c);
            DeleteObject(m);
            icon
        }
    }

    unsafe extern "system" fn procedure(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: the pointer is null until `run` stores the state, which outlives the window.
        unsafe {
            let Some(s) = (GetWindowLongPtrW(w, GWLP_USERDATA) as *const State).as_ref() else {
                return DefWindowProcW(w, msg, wp, lp);
            };
            let send = |e| {
                s.tx.send(e).ok();
                s.shared.repaint();
            };
            match msg {
                WM_TIMER => _ = notify(w, s, NIM_MODIFY),
                STOP => PostQuitMessage(0),
                CALLBACK if lp as u32 == WM_LBUTTONUP => send(TrayEvent::Show),
                CALLBACK if lp as u32 == WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    AppendMenuW(menu, MF_STRING, OPEN, wide("Open Taskdeck").as_ptr());
                    AppendMenuW(menu, MF_STRING, QUIT, wide("Quit").as_ptr());
                    let mut at = POINT::default();
                    GetCursorPos(&raw mut at);
                    // Without this the menu would stay open when the user clicks elsewhere.
                    SetForegroundWindow(w);
                    let flags = TPM_RETURNCMD | TPM_NONOTIFY;
                    match TrackPopupMenu(menu, flags, at.x, at.y, 0, w, std::ptr::null()) as usize {
                        OPEN => send(TrayEvent::Show),
                        QUIT => send(TrayEvent::Quit),
                        _ => {}
                    }
                    DestroyMenu(menu);
                }
                // Explorer restarted and forgot every icon.
                m if m == s.taskbar_created => _ = notify(w, s, NIM_ADD),
                _ => return DefWindowProcW(w, msg, wp, lp),
            }
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_follow_the_load() {
        let blue = |cpu| pixels((cpu, 0.0)).iter().filter(|p| p[1..] == [0x39, 0x87, 0xE5]).count();
        assert_eq!((blue(0.0), blue(50.0), blue(100.0)), (8, 72, 144));
        assert!(tooltip((100.0, 100.0)).len() < 128);
    }
}
