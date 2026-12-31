//! The end of the session. Linux tells every program with a signal when the user signs out or
//! shuts down, and gives it a few seconds.

use super::super::finish;
use std::io::Read;
use std::os::fd::IntoRawFd;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// The end of a pipe that never closes.
static PIPE: AtomicI32 = AtomicI32::new(-1);

/// Almost nothing is allowed in here, so a thread does the work.
extern "C" fn pass_on(signal: i32) {
    let byte = signal as u8;
    // SAFETY: `write` may be called from a signal handler, and the byte is a live local.
    unsafe { libc::write(PIPE.load(Relaxed), (&raw const byte).cast(), 1) };
}

/// Xlib ends the program by itself when its screen is gone.
extern "C" fn at_exit() {
    finish();
}

pub fn watch_end() {
    let Ok((mut told, pipe)) = std::io::pipe() else { return };
    PIPE.store(pipe.into_raw_fd(), Relaxed);
    // SAFETY: the function lives as long as the program.
    unsafe { libc::atexit(at_exit) };
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: all-zero is a valid `sigaction`, the pointers are to live locals, and the handler
        // does only what a signal handler may do.
        unsafe {
            let mut now: libc::sigaction = std::mem::zeroed();
            // `nohup` asks to ignore a signal, and that stays so.
            if libc::sigaction(signal, std::ptr::null(), &raw mut now) == 0 && now.sa_sigaction != libc::SIG_IGN {
                now.sa_sigaction = pass_on as *const () as usize;
                now.sa_flags = libc::SA_RESTART;
                libc::sigaction(signal, &raw const now, std::ptr::null_mut());
            }
        }
    }
    std::thread::spawn(move || {
        let mut signal = [0];
        if told.read_exact(&mut signal).is_ok() {
            finish();
            // SAFETY: no memory is involved. The signal now does what it does without a handler.
            unsafe {
                libc::signal(signal[0].into(), libc::SIG_DFL);
                libc::raise(signal[0].into());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::platform::on_end;
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, Command, Stdio};

    const FILE: &str = "TASKWINLU_TEST_END";

    /// Runs only the test below, in a process of its own that may be stopped.
    fn child(file: &std::path::Path, before: &str) -> Child {
        let exe = std::env::current_exe().unwrap();
        let test = concat!(module_path!(), "::it_saves_before_it_stops").split_once("::").unwrap().1;
        let mut c = Command::new("sh");
        c.args(["-c", &format!(r#"{before}exec "$0" --exact {test} --nocapture"#)]).arg(exe).env(FILE, file);
        let mut c = c.stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(c.stdout.as_mut().unwrap()).lines();
        assert!(lines.any(|l| l.unwrap().contains("ready")), "the child did not start");
        c
    }

    fn send(c: &Child, signal: i32) {
        // SAFETY: this is a child of this test, and it has not been waited for.
        assert_eq!(unsafe { libc::kill(c.id() as i32, signal) }, 0);
    }

    #[test]
    fn it_saves_before_it_stops() {
        if let Some(file) = std::env::var_os(FILE) {
            on_end(move || std::fs::write(file, "saved").unwrap());
            println!("ready");
            if std::env::var_os("TASKWINLU_TEST_EXIT").is_some() {
                // SAFETY: the process has nothing left to do.
                unsafe { libc::exit(3) };
            }
            std::thread::sleep(std::time::Duration::from_secs(20));
            return;
        }
        let file = std::env::temp_dir().join(format!("taskwinlu-end-{}", std::process::id()));
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            let mut c = child(&file, "");
            send(&c, signal);
            assert_eq!(c.wait().unwrap().signal(), Some(signal));
            assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), "saved", "signal {signal}");
            std::fs::remove_file(&file).unwrap();
        }
        // Xlib does this when the screen is gone.
        let mut c = child(&file, "TASKWINLU_TEST_EXIT=1 ");
        assert_eq!(c.wait().unwrap().code(), Some(3));
        assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), "saved", "exit");
        std::fs::remove_file(&file).unwrap();
        // `nohup` lets a program outlive its terminal.
        let mut c = child(&file, "trap '' HUP; ");
        send(&c, libc::SIGHUP);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(c.try_wait().unwrap().is_none(), "it stopped in spite of nohup");
        assert!(!file.exists());
        send(&c, libc::SIGTERM);
        c.wait().unwrap();
        assert!(file.exists());
        std::fs::remove_file(&file).unwrap();
    }
}
