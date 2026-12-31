# Taskdeck

![Status: work in progress](https://img.shields.io/badge/status-work%20in%20progress-orange)
![License: MIT](https://img.shields.io/badge/license-MIT-blue)
![Rust 1.95+](https://img.shields.io/badge/rust-1.95%2B-brown)

A native task manager for Windows 10/11 and Ubuntu, written in Rust with egui. No browser engine and no made-up numbers: when the system does not report a value, you see "–".

## Features

"Done" means built and running on Ubuntu and on Windows 11. Windows 10 has not been tested yet.

| Page | Status | What you get |
|---|---|---|
| Processes | Done | Total CPU, memory, disk, network and GPU use above the columns, with the last minute as a strip. Real program icons, apps, tree or list view, search, sorting. End task, force kill, end tree, suspend, priority, CPU affinity, file location, properties |
| Performance | Done | CPU (overall and per core), memory, disks, network and GPU, from 60 seconds to 24 hours. Zoom, pan, hover values, CSV/JSON export |
| Startup apps | Done | Turn programs on or off without deleting their entry, with program icons |
| Services | Done | Start, stop, restart, enable and disable (systemd or Windows services) |
| Users | Done | Usage per signed-in user, expandable to processes |
| Details | Done | Every process in one plain table, with export |
| Settings | Done | Theme, accent colour, size, tray, history |

See the [roadmap](#roadmap) for what is planned.

**Keys:** `Ctrl+F` search, `Del` end task, `Space` pause, `1`–`7` pages, arrows move, `Enter` properties, `Esc` back. In a chart: drag to move, `Ctrl`+wheel to zoom, double-click to reset.

## Better than the built-in tools

- **Colour only means load.** The window is grey. A part of the computer turns pale yellow, amber and then red as it gets busier, so the cause of a slow computer stands out.
- **Lists stretch like a rubber band** when you scroll past their end, with a touchpad and with a mouse wheel, and spring back.
- **"What caused that spike?"** Hover a CPU, memory or disk chart, even hours later, to see the busiest programs at that moment.
- **24 hours of history** that survives a restart. Periods when Taskdeck was not running stay visibly empty.
- **It cannot kill the wrong process.** Processes are identified by ID and start time, so a reused ID is refused.
- **Admin rights for one action at a time.** You are asked (UAC or polkit) only when an action needs it. The app itself stays unprivileged.
- **It lets a laptop GPU sleep** instead of waking it to measure it.
- **The tray mode closes the window completely** and keeps recording with a fraction of the memory.

## Tech stack

Rust (edition 2024), [egui/eframe](https://github.com/emilk/egui) with OpenGL, `egui_plot` for charts, `/proc`, `/sys` and systemd on Linux, the Win32 API through `windows-sys` on Windows, and NVML for NVIDIA GPUs.

## Setup on Windows

1. Install [Git](https://git-scm.com/download/win).
2. Install [Build Tools for Visual Studio](https://visualstudio.microsoft.com/downloads/) with "Desktop development with C++".
3. Install Rust from [rustup.rs](https://rustup.rs), then open a new PowerShell window.
4. Clone and run:

```powershell
git clone https://github.com/codewithowais7/taskdeck.git
cd taskdeck
cargo run --release
```

To check, test and build `dist\windows\taskdeck.exe`, one file with nothing to install:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
```

## Setup on Ubuntu

```sh
sudo apt install build-essential pkg-config libxkbcommon-x11-0 libegl1 libwayland-client0 curl git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Open a new terminal, then clone and run:

```sh
git clone https://github.com/codewithowais7/taskdeck.git
cd taskdeck
cargo run --release
```

To check, test, build `dist/linux/taskdeck` and add it to your app menu, run `scripts/build-linux.sh --install`.

### Package

To make a package for the whole computer instead, and to install it:

```sh
scripts/build-linux.sh --deb
sudo apt install ./dist/linux/taskdeck_0.1.0_amd64.deb
```

`sudo apt remove taskdeck` removes it again. A package works on the Ubuntu it was built on and on newer ones. CI builds one for Ubuntu 22.04 and newer.

If you used `--install` before, run `scripts/install-linux.sh --remove` first. The app menu would keep opening that copy.

## Commands

The `cargo` commands are the same on both systems.

| Command | What it does |
|---|---|
| `cargo run --release` | Build and open the app |
| `cargo test` | Run the tests |
| `cargo clippy --all-targets -- -D warnings` | Run the linter |
| `scripts/build-linux.sh [--install \| --deb]` | Linux: check, test, build, and optionally install or make a package |
| `scripts/install-linux.sh [--remove]` | Linux: install the built app for the current user, or remove it |
| `scripts/package-linux.sh` | Linux: make a `.deb` package of the built app |
| `scripts/test-package.sh <file>` | Linux: install, open and remove a package, in a clean container |
| `scripts\build-windows.ps1` | Windows: check, test, build |

## Environment variables

None. Taskdeck has no keys, accounts or servers, so there is no `.env` file to set up.

## Measured

### Ubuntu

Ubuntu 26.04, GNOME on Wayland, Core i7-14650HX (24 threads), RTX 4060, about 500 processes, updating every second. Ranges are from two runs of 8 to 12 seconds per row, made before the redesign.

| | CPU, whole machine | CPU, one core | Private memory |
|---|---|---|---|
| Processes page open | 0.16–0.44% | 4–11% | 141–194 MB |
| Performance page open | 0.08–0.21% | 2–5% | 143–146 MB |
| Hidden in the tray | 0.02% | 0.5% | 34–36 MB |

The Linux program is 13.7 MB. **The 40 MB memory goal is met only in the tray.** With a window open, about 50 MB is allocated memory and about 90 MB is code from the graphics driver, which every OpenGL program loads.

### Windows

Windows 11 Home (build 26300), the same computer, about 325 processes, updating every second. Ranges are from several runs of 8 to 12 seconds per row.

| | CPU, whole machine | CPU, one core | Private memory |
|---|---|---|---|
| Processes page open | 0.03–0.06% | 0.8–1.4% | 112–127 MB |
| Performance page open | 0.03–0.07% | 0.6–1.8% | 113–127 MB |
| Started in the tray, window never opened | 0.01% | 0.2% | 32 MB |
| Hidden in the tray after the window was open | 0.00–0.01% | 0.0–0.3% | 94–131 MB |

The Windows program is 7.3 MB. After the window has been open once, the graphics driver stays loaded, so **on Windows the 40 MB goal is met only until the window is first opened.**

## Limits

- **Windows status:** tested on one Windows 11 laptop with an Intel CPU and an NVIDIA GPU, as a standard user and with UAC. Not tested: Windows 10, AMD and Intel GPUs, Windows display scaling other than 100%, several signed-in users, and whether a laptop GPU stays asleep.
- **CPU temperature on Windows** is shown as "–". Windows has no reliable source for it without a driver.
- **System processes on Windows** show "–" for user and path unless Taskdeck runs as administrator.
- **Per-process network** counts TCP only. Windows shows it to administrators only; Linux shows other users' processes to root only.
- **Per-process disk on Windows** includes all reads and writes, such as pipes, because Windows does not separate them.
- **Program icons on Linux** come from the PNG files of the icon theme. A program that ships only an SVG icon gets a plain symbol.
- **The new design on Ubuntu** was checked on Ubuntu 26.04 with GNOME 50 on Wayland: every page in a virtual machine with simulated mouse and touchpad input, and scrolling in the Processes page on one laptop with a real touchpad and a 165 Hz screen.
- **Ubuntu 22.04 and 24.04:** CI installs the package there and opens the window, in containers. Nobody has tried the pages by hand on them yet.
- **Less motion:** the app leaves out its movements when "Animation effects" is off in the Windows settings, or when a Linux desktop asks for it, such as with "Reduced Motion" in the accessibility settings of GNOME. A change counts once you come back to the window. Lists still follow your fingers and run out after a flick. On Windows this is covered by unit tests only.
- **Intel GPUs on Linux** do not report utilization to normal users.
- **Always on top** is not possible for a program on Wayland. Use the window's title bar menu.
- **The tray on GNOME** needs the AppIndicator extension, which Ubuntu includes.

## Folder structure

```text
src/platform/    system calls, behind the traits in mod.rs (linux/ and windows/)
src/telemetry/   data model, 24-hour history, background threads
src/ui/          the pages
scripts/         build, package and install scripts
packaging/       app icons, typeface and the Linux app menu entry
.github/         CI and issue templates
```

The UI only reads finished measurements, so a slow system call never freezes the window.

Settings are in `~/.config/taskdeck` or `%APPDATA%\Taskdeck\config`. History is in `~/.local/share/taskdeck` or `%LOCALAPPDATA%\Taskdeck\data`. Nothing is sent anywhere.

## Roadmap

- [x] Test and fix on a real Windows 11 computer
- [ ] Planned: test on Windows 10
- [x] Icon inside the Windows `.exe`
- [x] Check the new design on an Ubuntu 26.04 desktop in a virtual machine
- [x] Try it on a real Ubuntu computer with a touchpad
- [x] Less motion on Linux when the desktop asks for it
- [x] `.deb` package for Ubuntu
- [ ] Planned: Windows installer
- [ ] Planned: lower memory use while the window is open

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE), © 2026 Mohammad Owais. The app includes the [Inter](https://github.com/rsms/inter) typeface under the [SIL Open Font License](packaging/fonts/OFL.txt).
