#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod platform;
mod telemetry;
mod tray;
mod ui;

use config::Config;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use telemetry::engine::Engine;
use tray::Call;
use ui::{App, Exit, State};

/// A new version is about to take over.
static LEAVING: AtomicBool = AtomicBool::new(false);

const HELP: &str = "Task Winlu: a lightweight task manager

  taskwinlu              open the window
  taskwinlu --shortcut on|off
                         open it with the keys Ctrl+Shift+Esc (on Windows: Win+Shift+Esc), or no longer
  taskwinlu --snapshot   print one measurement as JSON and exit
  taskwinlu --version    print the version";

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => window(),
        ["--helper", request] => std::process::exit(platform::run_helper(request)),
        #[cfg(target_os = "windows")]
        [platform::WAIT] => std::process::exit(if platform::wait_for_shortcut() { 0 } else { 1 }),
        ["--snapshot"] => {
            snapshot();
            Ok(())
        }
        ["--shortcut", on @ ("on" | "off")] => {
            if let Err(e) = platform::set_shortcut(on == "on") {
                eprintln!("taskwinlu: {e}");
                std::process::exit(1);
            }
            Ok(())
        }
        ["--version"] => {
            println!("taskwinlu {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

fn snapshot() {
    let mut c = platform::collector();
    let mut g = platform::gpu_probe();
    c.sample();
    g.poll();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let mut s = c.sample();
    s.gpus = g.poll().gpus;
    match serde_json::to_string_pretty(&s) {
        Ok(text) => println!("{text}"),
        Err(e) => eprintln!("{e}"),
    }
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../packaging/taskwinlu.png")).unwrap_or_default()
}

/// Without this, a crash on Windows would close the window without a word.
fn show_crashes() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |crash| {
        print(crash);
        if cfg!(windows) {
            let page = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues");
            platform::complain(&format!("Task Winlu has stopped because of an error in the program.\n\n{crash}\n\nPlease report it at {page}"));
        }
    }));
}

fn window() -> eframe::Result {
    let Some(bell) = platform::first_copy() else { return Ok(()) };
    show_crashes();
    let cfg = Config::load();
    let hidden = cfg.start_minimized;
    let mut st = State::new(Engine::start(cfg.interval_ms, cfg.persist_history), cfg);
    let show = st.show_from_outside();
    bell.listen(move || {
        show();
        !LEAVING.load(Relaxed)
    });
    #[cfg(target_os = "windows")]
    platform::forget_old();
    let shared = st.engine.shared.clone();
    platform::on_end(move || shared.save_history());
    if hidden && st.tray.is_some() {
        st.exit = Exit::Tray;
        st.engine.attach(None);
    }
    loop {
        if st.exit == Exit::Tray && tray::wait(&st.calls) == Call::Quit {
            break;
        }
        // Hiding destroys the window completely. That frees its GPU memory, and it is
        // the only kind of hiding that Wayland supports.
        let (size, full) = st.size.take().unwrap_or((egui::vec2(1180.0, 760.0), false));
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_app_id("taskwinlu")
                .with_title("Task Winlu")
                .with_inner_size(size)
                .with_maximized(full)
                .with_min_inner_size([760.0, 480.0])
                .with_icon(icon()),
            renderer: eframe::Renderer::Glow,
            event_loop_builder: platform::event_loop(),
            ..Default::default()
        };
        let result = eframe::run_native("Task Winlu", options, Box::new(|cc| Ok(Box::new(App::new(cc, &mut st)))));
        st.engine.attach(None);
        if let Err(e) = result {
            platform::finish();
            let hint = match e {
                // There is no screen, or it is gone.
                eframe::Error::WinitEventLoop(_) => "",
                _ => " Task Winlu needs OpenGL 2.0 or newer, and a newer graphics driver often brings it.",
            };
            platform::complain(&format!("Cannot open a window.{hint}\n\n{e}"));
            return Err(e);
        }
        if st.exit == Exit::Quit {
            break;
        }
    }
    st.cfg.save();
    platform::finish();
    if let Some(program) = st.restart.take() {
        // Takes the icon out of the tray.
        drop(st);
        make_room();
        if let Err(e) = platform::start(&program) {
            platform::complain(&format!("The new version is installed but does not start. Please open it yourself: {}\n\n{e}", program.display()));
        }
    }
    Ok(())
}

/// Gives up being the first copy, or the new version would only call this one and end.
fn make_room() {
    LEAVING.store(true, Relaxed);
    for _ in 0..100 {
        if platform::first_copy().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
