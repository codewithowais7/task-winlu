# Task Winlu

[![Checks](https://github.com/codewithowais7/task-winlu/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/codewithowais7/task-winlu/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

A task manager for Windows and Ubuntu that remembers the last 24 hours. It is a small native program, written in Rust. There is no browser engine in it, no account, and nothing about you or your computer leaves it. When the system does not report a value, you see "–" and not a made-up number.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/processes-light.png">
  <img src="docs/processes-dark.png" alt="The list of processes. The cells of a terminal at work are much stronger in colour than all others.">
</picture>

## Install

Download the newest version from the [Releases page](https://github.com/codewithowais7/task-winlu/releases/latest). It is for computers with a 64-bit Intel or AMD processor.

**Windows 11:** open `taskwinlu_…_windows.exe`. There is nothing to install, so keep it in a folder where it can stay. The file is not signed, so Windows may warn at first: choose **More info**, then **Run anyway**. Edge may ask before that whether to keep the download: choose **Keep**, then **Keep anyway**.

**Ubuntu 22.04 or newer:** open a terminal in the folder with the download and run

```sh
sudo apt install ./taskwinlu_*_amd64.deb
```

Then open Task Winlu from the app menu. `sudo apt remove taskwinlu` removes it again.

**Open it with a shortcut:**

| | Keys | How to turn it on |
|---|---|---|
| Ubuntu | `Ctrl+Shift+Esc` | By itself, when you open the installed app for the first time |
| Windows | `Win+Shift+Esc` | Task Winlu asks you once. `Ctrl+Shift+Esc` still opens the task manager of Windows |

If the keys already have another use, Task Winlu leaves them alone. The switch is under **Settings → Behaviour**. On Ubuntu this is one of the custom shortcuts in the keyboard settings of GNOME. On Windows a small helper waits for the keys. It starts when you sign in, and your startup apps list it as "Task Winlu shortcut". Turn the switch off before you remove Task Winlu.

On other systems, [build it yourself](#build-it-yourself).

**New versions:** when there is one, Task Winlu says so in the corner of the window, and **Download** gets it. Then **Install and restart** puts it in the place of the old one. On Ubuntu that asks for your password, as for every package. On Windows the file is called `taskwinlu.exe` from then on, without a number. Where Task Winlu cannot replace itself, the page above opens instead. To find out, it asks GitHub for the number of the latest version, at the start and then once a day. As with every visit to a website, GitHub sees your internet address, but the app adds nothing about you or your computer. It downloads and installs nothing until you say so, and checks every download against the checksum from GitHub. Turn it off under **Settings → About**. On Ubuntu it needs `curl` or `wget`.

## What makes it different

- **One colour, and more of it means more load.** The window is grey, and the one other colour is the accent of your desktop. A cell gets stronger as a program gets busier, so the cause of a slow computer stands out.
- **Lists stretch like a rubber band** when you scroll past their end, with a touchpad and with a mouse wheel, and spring back.
- **One shortcut away**, also while it is closed: `Ctrl+Shift+Esc` on Ubuntu, `Win+Shift+Esc` on Windows.
- **"What caused that spike?"** Hover a CPU, memory or disk chart, even hours later, to see the busiest programs around that moment.
- **24 hours of history** that survives a restart. Periods when Task Winlu was not running stay visibly empty.
- **It cannot kill the wrong process.** Processes are identified by ID and start time, so a reused ID is refused.
- **Admin rights for one action at a time.** You are asked (UAC or polkit) only when an action needs it. The app itself stays unprivileged.
- **It lets a laptop GPU sleep** instead of waking it to measure it.
- **The tray mode closes the window completely** and keeps recording. On Ubuntu that takes about 35 MB of memory.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/performance-light.png">
  <img src="docs/performance-dark.png" alt="The processor over the last minute. The mouse points at a spike, and a list names the programs that were busy at that moment.">
</picture>

## Pages

| Page | What you get |
|---|---|
| Processes | Total CPU, memory, disk, network and GPU use above the columns. Point at one to see its last minute. Apps, tree or list view, search, sorting. End task, force kill, end tree, suspend, priority, CPU affinity, file location, properties |
| Performance | CPU (overall, and per core with its temperature), memory, disks, network and GPU (3D, copy, video encode and decode, its own and shared memory), from 60 seconds to 24 hours. Zoom, pan, hover values, CSV and JSON export |
| Startup apps | Turn programs on or off without deleting their entry |
| Services | Start, stop, restart, enable and disable (systemd or Windows services) |
| Users | Usage per signed-in user, expandable to processes |
| Details | Every process in one plain table, with export. CPU affinity, reads and writes per second, and on Windows handles and commit size. Right-click the title of a column to move or hide it |
| Settings | Theme, accent colour, size, shortcut, tray, history, notice of new versions |

**Search** finds names, users, PIDs and command lines. It also understands `cpu>5`, `mem>500` (in MB), `gpu>5`, `priority>8`, `user:name` and `status:suspended`. Several words must all fit.

**Keys in the window:** `Ctrl+F` search, `Del` end task, `Space` pause, `1`–`7` pages, arrows move, `Enter` properties, `Esc` back. In a chart: drag to move, `Ctrl`+wheel to zoom, double-click to reset.

Settings are in `~/.config/taskwinlu` or `%APPDATA%\Task Winlu\config`. History is in `~/.local/share/taskwinlu` or `%LOCALAPPDATA%\Task Winlu\data`.

## Limits

- **Windows** was tested on one Windows 11 laptop with an Intel processor and an NVIDIA GPU, as a standard user and with administrator rights. A script has also used it on Windows Server 2025, with screens from 1366×768 to 1920×1080 and a display scaling of up to 175%. Not tested: Windows 10, other GPUs, several signed-in users, and whether the laptop's GPU really stays asleep.
- **Ubuntu** was tested on the same laptop with Ubuntu 26.04 and GNOME 50 on Wayland. On 22.04 and 24.04, CI installs the package and opens the window, but nobody has tried the pages by hand there. Other desktops, such as KDE, and AMD GPUs are not tested.
- **CPU temperature on Windows** needs a laptop with Intel's thermal driver. At first only administrators may read it, so Task Winlu asks once whether to allow it to everybody at this computer. That lets programs read this one sensor and nothing else, and the switch is under **Settings → Behaviour**. On other computers it is "–".
- **The temperature of single cores** needs an Intel processor on Linux. On Windows it needs [MSI Afterburner](https://www.msi.com/Landing/afterburner/graphics-cards) to be open, with "CPU1 temperature" and so on switched on under its monitoring settings, because Windows has no way to read them without an extra driver in its kernel. Most AMD processors have one sensor for all cores together.
- **System processes on Windows** show "–" for user and path unless Task Winlu runs as administrator.
- **Per-process network** counts TCP only. Windows shows it to administrators only; Linux shows other users' processes to root only.
- **Per-process disk on Windows** includes all reads and writes, such as pipes, because Windows does not separate them.
- **The parts of a GPU**, such as 3D and copy, and shared memory come from Windows. On Linux, NVIDIA cards report video encode and decode, and others none.
- **Intel GPUs on Linux** do not report utilization to normal users.
- **Program icons on Linux** come from the PNG files of the icon theme. A program that ships only an SVG icon gets a plain symbol.
- **On Wayland** a program cannot keep its window on top. Use the menu of the title bar. It cannot bring its window to the front either, so when you open Task Winlu again while it is minimized or behind other windows, it closes that window and opens a new one in front.
- **The shortcut on Linux** needs GNOME, as Ubuntu has it. On other desktops, add one in the keyboard settings, with the command `taskwinlu`.
- **The tray on GNOME** needs the AppIndicator extension, which Ubuntu includes.
- **Less motion:** Task Winlu leaves out its movements when "Animation effects" is off in the Windows settings, or when a Linux desktop asks for it, such as with "Reduced Motion" in the accessibility settings of GNOME. A change counts once you come back to the window. Lists still follow your fingers and run out after a flick.

## Measured

### Ubuntu

Ubuntu 26.04, GNOME 50 on Wayland with a virtual screen of 1440×900 at 165 Hz, Core i7-14650HX (24 threads), RTX 4060, about 525 processes, updating every second. Ranges are from two runs of 12 seconds per row.

| | CPU, whole machine | CPU, one core | Private memory |
|---|---|---|---|
| Processes page open | 0.08% | 1.8–1.9% | 118 MB |
| Performance page open | 0.07–0.08% | 1.8–2.0% | 69–70 MB |
| Hidden in the tray | 0.02% | 0.4–0.5% | 35 MB |

The program itself is about 15 MB.

### Windows

Windows 11 Home (build 26300), the same computer, about 325 processes, updating every second. Ranges are from several runs of 8 to 12 seconds per row.

| | CPU, whole machine | CPU, one core | Private memory |
|---|---|---|---|
| Processes page open | 0.03–0.06% | 0.8–1.4% | 112–127 MB |
| Performance page open | 0.03–0.07% | 0.6–1.8% | 113–127 MB |
| Started in the tray, window never opened | 0.01% | 0.2% | 32 MB |
| Hidden in the tray after the window was open | 0.00–0.01% | 0.0–0.3% | 94–131 MB |

After the window has been open once, Windows keeps the graphics driver loaded, so the tray needs more memory from then on. The program itself is about 8 MB.

## Build it yourself

Task Winlu is written in Rust (1.95 or newer) with [egui](https://github.com/emilk/egui) and OpenGL. It reads `/proc`, `/sys` and systemd on Linux, the Win32 API on Windows, and NVML for NVIDIA GPUs.

### Setup on Windows

1. Install [Git](https://git-scm.com/download/win).
2. Install [Build Tools for Visual Studio](https://visualstudio.microsoft.com/downloads/) with "Desktop development with C++".
3. Install Rust from [rustup.rs](https://rustup.rs), then open a new PowerShell window.
4. Clone and run:

```powershell
git clone https://github.com/codewithowais7/task-winlu.git
cd task-winlu
cargo run --release
```

To check, test and build `dist\windows\taskwinlu.exe`, one file with nothing to install:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
```

### Setup on Ubuntu

```sh
sudo apt install build-essential pkg-config libxkbcommon-x11-0 libegl1 libwayland-client0 curl git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Open a new terminal, then clone and run:

```sh
git clone https://github.com/codewithowais7/task-winlu.git
cd task-winlu
cargo run --release
```

`scripts/build-linux.sh` checks, tests and builds `dist/linux/taskwinlu`. With `--install` it also adds that to your app menu, and with `--deb` it makes a package for the whole computer. A package works on the Ubuntu it was built on and on newer ones. Use one of the two: with both, the app menu keeps opening the copy from `--install`, until `scripts/install-linux.sh --remove`.

### Commands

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
| `scripts/licenses.py` | Linux: collect the licences of all libraries again, after a change of `Cargo.lock` |

There are no environment variables, keys or accounts to set up.

### Folder structure

```text
src/platform/    system calls, behind the traits in mod.rs (linux/ and windows/)
src/telemetry/   data model, 24-hour history, background threads
src/ui/          the pages
scripts/         build, package, install and release scripts
packaging/       app icons, typeface, app menu entry, and the licences of the libraries
docs/            the pictures on this page
.github/         checks, releases and issue templates
```

The UI only reads finished measurements, so a slow system call never freezes the window.

## Roadmap

- [ ] Test on Windows 10
- [ ] Windows installer, and a signed program
- [ ] Lower memory use while the window is open

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as described in [SECURITY.md](SECURITY.md). What changed is in the [changelog](CHANGELOG.md), and how a release is made is in [RELEASING.md](RELEASING.md).

## License

[MIT](LICENSE), © 2026 Mohammad Owais. The app is built from the work of many others. Their licences are in [third-party-licenses.txt](packaging/third-party-licenses.txt), and in the app under **Settings → About**.

The icons of other programs in the pictures on this page are from the [Yaru](https://github.com/ubuntu/yaru) theme, © Sam Hewitt, [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).
