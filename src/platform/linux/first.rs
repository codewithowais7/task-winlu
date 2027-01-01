//! One Task Winlu per user. A lock tells who was first, and a socket lets a later start call it.

use std::fs::{File, TryLockError};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

/// Rings when Task Winlu is started again. Empty where the system has no place for it.
pub struct Bell(Option<(File, UnixListener)>);

/// `None` when Task Winlu is already open. That one has been called and shows its window.
pub fn first_copy() -> Option<Bell> {
    // Only this user can enter this folder, and it is emptied at the end of the session.
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return Some(Bell(None)) };
    open(Path::new(&dir), if super::is_admin() { "taskwinlu-admin" } else { "taskwinlu" })
}

fn open(dir: &Path, name: &str) -> Option<Bell> {
    let socket = dir.join(format!("{name}.sock"));
    let Ok(lock) = File::create(dir.join(format!("{name}.lock"))) else { return Some(Bell(None)) };
    for _ in 0..40 {
        match lock.try_lock() {
            Ok(()) => {
                // After a crash, the socket of the last one is still there.
                std::fs::remove_file(&socket).ok();
                return Some(Bell(UnixListener::bind(&socket).ok().map(|bell| (lock, bell))));
            }
            Err(TryLockError::WouldBlock) if UnixStream::connect(&socket).is_ok() => return None,
            // The first one has only just started, or it is just ending.
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::Error(_)) => break,
        }
    }
    Some(Bell(None))
}

impl Bell {
    /// Runs `answer` each time Task Winlu is started again, until it returns `false`. From then on,
    /// the next start is the first one.
    pub fn listen(self, answer: impl Fn() -> bool + Send + 'static) {
        let Some((lock, bell)) = self.0 else { return };
        std::thread::spawn(move || {
            let _held = lock;
            for call in bell.incoming() {
                match call {
                    Ok(_) if !answer() => break,
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_secs(1)),
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("taskwinlu-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_second_start_calls_the_first_one() {
        let dir = folder("bell");
        let (tx, calls) = channel();
        open(&dir, "a").unwrap().listen(move || tx.send(()).is_ok());
        for _ in 0..3 {
            assert!(open(&dir, "a").is_none(), "a second one opened");
            calls.recv_timeout(Duration::from_secs(5)).expect("the first one was not called");
        }
        // An administrator's copy is one of its own.
        assert!(open(&dir, "b").is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_next_start_works_after_a_crash() {
        let dir = folder("crash");
        let crashed = open(&dir, "a").unwrap();
        assert!(crashed.0.is_some());
        drop(crashed);
        assert!(dir.join("a.sock").exists(), "nothing was left behind, so this tests nothing");
        let (tx, calls) = channel();
        open(&dir, "a").unwrap().listen(move || tx.send(()).is_ok());
        assert!(open(&dir, "a").is_none());
        calls.recv_timeout(Duration::from_secs(5)).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_start_takes_over_when_the_lock_becomes_free_while_it_waits() {
        let dir = folder("late");
        // Held for a moment by somebody who never answers, such as a program that is just ending.
        let held = File::create(dir.join("a.lock")).unwrap();
        held.lock().unwrap();
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        let bell = open(&dir, "a").expect("nobody was there to call");
        ends.join().unwrap();
        assert!(bell.0.is_some(), "it opened, but the next start would open another one");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn of_many_starts_at_once_one_opens() {
        let dir = folder("many");
        let gate = std::sync::Barrier::new(16);
        let opened = std::thread::scope(|s| {
            let start = || {
                gate.wait();
                open(&dir, "a").map(|bell| bell.listen(|| true))
            };
            let all: Vec<_> = (0..16).map(|_| s.spawn(start)).collect();
            all.into_iter().filter_map(|t| t.join().unwrap()).count()
        });
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(opened, 1);
    }

    #[test]
    fn without_a_place_for_the_lock_it_opens_anyway() {
        for dir in ["/nonexistent", "/proc"] {
            assert!(open(Path::new(dir), "a").is_some_and(|b| b.0.is_none()), "{dir}");
        }
    }
}
