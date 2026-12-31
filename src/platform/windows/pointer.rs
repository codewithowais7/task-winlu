//! The pointer after another window has covered this one. winit only says where it is when that is
//! not where it last was in the window. After Alt+Tab and back, clicks and the wheel did nothing
//! until the mouse had moved.

use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use winit::platform::windows::EventLoopBuilderExtWindows;

/// Sees every message before winit does.
pub fn event_loop() -> Option<eframe::EventLoopBuilderHook> {
    Some(Box::new(|builder| {
        builder.with_msg_hook(|message| {
            // SAFETY: winit passes the message that it has just received.
            let m = unsafe { &*message.cast::<MSG>() };
            if m.message == WM_MOUSELEAVE {
                // It leaves by way of a place that is in no window, so every other one is new again.
                // SAFETY: Windows checks the window itself.
                unsafe { SendMessageW(m.hwnd, WM_MOUSEMOVE, 0, -1) };
            }
            false
        });
    }))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::window::{Window, WindowId};

    /// A hidden window, and where it last knew the pointer to be.
    #[derive(Default)]
    struct Watcher {
        window: Option<Window>,
        pointer: Option<(f64, f64)>,
        left: bool,
    }

    impl ApplicationHandler<eframe::UserEvent> for Watcher {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let window = events.create_window(Window::default_attributes().with_visible(false)).unwrap();
            let RawWindowHandle::Win32(h) = window.window_handle().unwrap().as_raw() else { unreachable!() };
            let here = 7 << 16 | 5;
            for (message, place) in [(WM_MOUSEMOVE, here), (WM_MOUSELEAVE, 0), (WM_MOUSEMOVE, here), (WM_CLOSE, 0)] {
                // SAFETY: the window belongs to this test.
                assert_ne!(unsafe { PostMessageW(h.hwnd.get() as HWND, message, 0, place) }, 0);
            }
            self.window = Some(window);
        }

        fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CursorMoved { position, .. } => self.pointer = Some(position.into()),
                WindowEvent::CursorLeft { .. } => (self.pointer, self.left) = (None, true),
                WindowEvent::CloseRequested => events.exit(),
                _ => {}
            }
        }
    }

    #[test]
    fn a_pointer_that_comes_back_to_where_it_was_is_noticed() {
        let mut builder = EventLoop::with_user_event();
        builder.with_any_thread(true).with_dpi_aware(false);
        if let Some(prepare) = event_loop() {
            prepare(&mut builder);
        }
        let mut watcher = Watcher::default();
        builder.build().unwrap().run_app(&mut watcher).unwrap();
        assert!(watcher.left, "it was gone in between");
        assert_eq!(watcher.pointer, Some((5.0, 7.0)));
    }
}
