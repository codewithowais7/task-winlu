//! One Task Winlu per session. The first one creates a named event, and a later start sets it.

use super::*;

/// Rings when Task Winlu is started again. Empty if Windows refuses the event.
pub struct Bell(Option<Handle>);

/// `None` when Task Winlu is already open. That one has been called and shows its window.
pub fn first_copy() -> Option<Bell> {
    // A normal program cannot call one that runs as administrator, so each has its own.
    open(if is_admin() { r"Local\Task Winlu administrator" } else { r"Local\Task Winlu" })
}

fn open(name: &str) -> Option<Bell> {
    // SAFETY: the name outlives the call, and the handle is owned here.
    unsafe {
        let event = CreateEventW(std::ptr::null(), 0, 0, wide(name).as_ptr());
        let known = GetLastError() == ERROR_ALREADY_EXISTS;
        if event.is_null() {
            return Some(Bell(None));
        }
        let event = Handle(event);
        if !known {
            return Some(Bell(Some(event)));
        }
        // The user has just started this one, so only it can allow the other to come to the front.
        AllowSetForegroundWindow(ASFW_ANY);
        SetEvent(event.0);
        None
    }
}

impl Bell {
    /// Runs `answer` each time Task Winlu is started again, until it returns `false`. From then on,
    /// the next start is the first one.
    pub fn listen(self, answer: impl Fn() -> bool + Send + 'static) {
        let Some(event) = self.0 else { return };
        std::thread::spawn(move || {
            // The whole handle moves here, not only the pointer in it.
            let event = event;
            // SAFETY: the handle stays open as long as this thread runs.
            while unsafe { WaitForSingleObject(event.0, INFINITE) } == WAIT_OBJECT_0 && answer() {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn a_second_start_calls_the_first_one() {
        let name = |n: u32| format!(r"Local\Task Winlu test {} {n}", std::process::id());
        // One that ended without a word is no obstacle.
        drop(open(&name(1)));
        let (tx, calls) = channel();
        let first = open(&name(1)).unwrap();
        assert!(first.0.is_some());
        first.listen(move || tx.send(()).is_ok());
        for _ in 0..3 {
            assert!(open(&name(1)).is_none(), "a second one opened");
            calls.recv_timeout(Duration::from_secs(5)).expect("the first one was not called");
        }
        assert!(open(&name(2)).is_some());
    }
}
