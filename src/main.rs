#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod platform;
mod telemetry;
mod tray;
mod ui;

use config::Config;
use eframe::egui;
use telemetry::engine::Engine;
use tray::TrayEvent;
use ui::{App, Exit, State};

const HELP: &str = "Taskdeck: a lightweight task manager

  taskdeck              open the window
  taskdeck --snapshot   print one measurement as JSON and exit
  taskdeck --version    print the version";

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => window(),
        ["--helper", request] => std::process::exit(platform::run_helper(request)),
        ["--snapshot"] => {
            snapshot();
            Ok(())
        }
        ["--version"] => {
            println!("taskdeck {}", env!("CARGO_PKG_VERSION"));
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

/// The app icon: the activity line on a rounded tile.
fn icon() -> egui::IconData {
    const N: usize = 64;
    let line = [(8.0, 36.0), (20.0, 36.0), (27.0, 14.0), (38.0, 50.0), (45.0, 28.0), (56.0, 28.0)];
    let distance = |x: f32, y: f32| {
        line.windows(2)
            .map(|w| {
                let ((ax, ay), (bx, by)) = (w[0], w[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (x - ax - t * dx).hypot(y - ay - t * dy)
            })
            .fold(f32::MAX, f32::min)
    };
    let mut rgba = Vec::with_capacity(N * N * 4);
    for i in 0..N * N {
        let (x, y) = ((i % N) as f32 + 0.5, (i / N) as f32 + 0.5);
        let corner = ((x - 32.0).abs() - 18.0).max(0.0).hypot(((y - 32.0).abs() - 18.0).max(0.0));
        let cover = (14.5 - corner).clamp(0.0, 1.0);
        let ink = (3.5 - distance(x, y)).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| (a + (b - a) * ink) as u8;
        rgba.extend([mix(22.0, 57.0), mix(26.0, 135.0), mix(34.0, 229.0), (cover * 255.0) as u8]);
    }
    egui::IconData { rgba, width: N as u32, height: N as u32 }
}

fn window() -> eframe::Result {
    let cfg = Config::load();
    let hidden = cfg.start_minimized;
    let mut st = State::new(Engine::start(cfg.interval_ms, cfg.persist_history), cfg);
    if hidden && st.tray.is_some() {
        st.exit = Exit::Tray;
        st.engine.attach(None);
    }
    loop {
        if st.exit == Exit::Tray
            && let Some(t) = &st.tray
            && t.wait() == TrayEvent::Quit
        {
            break;
        }
        // Hiding destroys the window completely. That frees its GPU memory, and it is
        // the only kind of hiding that Wayland supports.
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_app_id("taskdeck")
                .with_title("Taskdeck")
                .with_inner_size([1180.0, 760.0])
                .with_min_inner_size([760.0, 480.0])
                .with_icon(icon()),
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        };
        let result = eframe::run_native("Taskdeck", options, Box::new(|cc| Ok(Box::new(App::new(cc, &mut st)))));
        st.engine.attach(None);
        if let Err(e) = result {
            st.engine.save_history();
            eprintln!("taskdeck: cannot open a window: {e}");
            return Err(e);
        }
        if st.exit == Exit::Quit {
            break;
        }
    }
    st.cfg.save();
    st.engine.save_history();
    Ok(())
}
