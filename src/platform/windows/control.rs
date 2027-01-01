//! Process control, services and startup entries.

use super::icon::icon_key;
use super::registry::Key;
use super::{Handle, error, from_ptr, last_error, message, narrow, wide};
use crate::platform::Control;
use crate::telemetry::model::*;
use crate::telemetry::update;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::Security::TokenElevation;
use windows_sys::Win32::System::SystemInformation::{
    GetSystemTimeAsFileTime, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_UNKNOWN,
};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> NTSTATUS;
    fn NtResumeProcess(process: HANDLE) -> NTSTATUS;
}

pub struct WindowsControl;

impl Control for WindowsControl {
    fn run(&self, action: &Action) -> Result<String, ActionError> {
        match action {
            Action::EndTask(p) => {
                let h = open(p, PROCESS_TERMINATE)?;
                if close_windows(p.pid) == 0 {
                    terminate(&h)?;
                }
            }
            Action::ForceKill(p) => terminate(&open(p, PROCESS_TERMINATE)?)?,
            Action::KillTree(p) => return kill_tree(p),
            Action::Suspend(p) => {
                let h = open(p, PROCESS_SUSPEND_RESUME)?;
                refuse_critical(&h)?;
                // SAFETY: live handle with the required access.
                nt(unsafe { NtSuspendProcess(h.0) })?;
            }
            Action::Resume(p) => {
                let h = open(p, PROCESS_SUSPEND_RESUME)?;
                // SAFETY: as above.
                nt(unsafe { NtResumeProcess(h.0) })?;
            }
            Action::SetPriority(p, class) => {
                let h = open(p, PROCESS_SET_INFORMATION)?;
                // SAFETY: as above.
                let before = unsafe { GetPriorityClass(h.0) };
                // SAFETY: as above.
                ok(unsafe { SetPriorityClass(h.0, *class as u32) })?;
                // Without the privilege Windows silently picks High instead of Realtime. Put the
                // old class back, or it would stay High when the user declines the UAC prompt.
                // SAFETY: as above.
                if unsafe { GetPriorityClass(h.0) } != *class as u32 {
                    // SAFETY: as above.
                    unsafe { SetPriorityClass(h.0, before) };
                    return Err(ActionError::NeedsAdmin);
                }
            }
            Action::SetAffinity(p, cores) => {
                let h = open(p, PROCESS_SET_INFORMATION)?;
                let mask = cores.iter().take(64).enumerate().fold(0usize, |m, (i, on)| m | usize::from(*on) << i);
                // SAFETY: as above.
                ok(unsafe { SetProcessAffinityMask(h.0, mask) })?;
            }
            Action::OpenLocation(path) => {
                if path.is_empty() || path.contains('"') {
                    return Err(ActionError::Other("the file location is not available".into()));
                }
                // explorer does not follow normal quoting rules, so the argument goes in raw.
                std::process::Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{path}\""))
                    .spawn()
                    .map_err(|e| ActionError::Other(e.to_string()))?;
            }
            Action::SwitchTo(pids) => switch_to(pids)?,
            Action::GetUpdate => return update::get(),
            Action::InstallUpdate(file) => return super::install_update(file),
            Action::ShareTemperature(on) => super::sensor::allow(*on)?,
            Action::SetShortcut(on) => super::set_shortcut(*on)?,
            Action::Startup(item, on) => set_startup(item, *on)?,
            Action::Service { id, op, .. } => service(id, *op)?,
        }
        Ok(String::new())
    }

    fn inspect(&self, p: &ProcRef) -> Result<Details, ActionError> {
        let h = open(p, 0)?;
        let mut d = Details { files_label: "Loaded modules", ..Details::default() };
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        let (mut handles, mut mask, mut system) = (0, 0usize, 0usize);
        // SAFETY: live handle; every struct is passed with its own size.
        unsafe {
            let size = size_of_val(&m) as u32;
            if K32GetProcessMemoryInfo(h.0, (&raw mut m).cast(), size) != 0 {
                d.memory = vec![
                    ("Working set", m.WorkingSetSize as u64),
                    ("Peak working set", m.PeakWorkingSetSize as u64),
                    ("Private bytes", m.PrivateUsage as u64),
                    ("Paged pool", m.QuotaPagedPoolUsage as u64),
                    ("Non-paged pool", m.QuotaNonPagedPoolUsage as u64),
                ];
                d.facts.push(("Page faults", m.PageFaultCount.to_string()));
            }
            if GetProcessHandleCount(h.0, &raw mut handles) != 0 {
                d.facts.push(("Handles", handles.to_string()));
            }
            let class = GetPriorityClass(h.0) as i32;
            if let Some((label, _)) = super::PRIORITIES.iter().find(|x| x.1 == class) {
                d.facts.push(("Priority class", (*label).into()));
            }
            if let Some((domain, name)) = super::collect::account(h.0) {
                d.facts.push(("Account", format!(r"{domain}\{name}")));
            }
            if let Some(on) = super::token_number(h.0, TokenElevation) {
                d.facts.push(("Administrator rights", if on != 0 { "Yes" } else { "No" }.into()));
            }
            let (mut program, mut computer) = (0, 0);
            if IsWow64Process2(h.0, &raw mut program, &raw mut computer) != 0 {
                // Nothing stands for a program that is made for this kind of processor.
                let kind = match if program == IMAGE_FILE_MACHINE_UNKNOWN { computer } else { program } {
                    IMAGE_FILE_MACHINE_AMD64 => "64-bit",
                    IMAGE_FILE_MACHINE_ARM64 => "64-bit (ARM)",
                    _ => "32-bit",
                };
                d.facts.push(("Made for", kind.into()));
            }
            if GetProcessAffinityMask(h.0, &raw mut mask, &raw mut system) != 0 && system != 0 {
                d.affinity = (0..usize::BITS - system.leading_zeros()).map(|i| mask >> i & 1 == 1).collect();
            }
        }
        d.threads = threads(p.pid);
        match open(p, PROCESS_VM_READ) {
            Ok(h) => {
                // SAFETY: live handle with read access.
                unsafe {
                    d.files = modules(h.0);
                    match environment(h.0) {
                        Some(env) => d.env = env,
                        None => d.env_note = Some("The environment could not be read.".into()),
                    }
                }
            }
            Err(_) => d.env_note = Some("Run Task Winlu as administrator to read this process.".into()),
        }
        Ok(d)
    }

    fn services(&self) -> Result<Vec<Service>, String> {
        let m = Scm::open(SC_MANAGER_ENUMERATE_SERVICE).map_err(|e| e.to_string())?;
        let (mut need, mut n, mut resume) = (0, 0, 0);
        let mut buf = vec![0u64; 32 * 1024];
        let mut out = Vec::new();
        // SAFETY: entries point into `buf`, which is not touched until they are copied.
        unsafe {
            loop {
                let ok = EnumServicesStatusExW(
                    m.0,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_STATE_ALL,
                    buf.as_mut_ptr().cast(),
                    (buf.len() * 8) as u32,
                    &raw mut need,
                    &raw mut n,
                    &raw mut resume,
                    std::ptr::null(),
                );
                let code = GetLastError();
                if ok == 0 && code != ERROR_MORE_DATA {
                    return Err(message(code));
                }
                let rows = buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
                for r in std::slice::from_raw_parts(rows, n as usize) {
                    let s = r.ServiceStatusProcess;
                    let id = from_ptr(r.lpServiceName);
                    out.push(Service {
                        description: from_ptr(r.lpDisplayName),
                        running: s.dwCurrentState != SERVICE_STOPPED,
                        state: state_name(s.dwCurrentState).into(),
                        startup: startup_type(&m, &id).unwrap_or("Unknown").into(),
                        pid: Some(s.dwProcessId).filter(|p| *p != 0),
                        user: false,
                        id,
                    });
                }
                if ok != 0 {
                    break;
                }
            }
        }
        out.sort_by_key(|s| s.id.to_lowercase());
        Ok(out)
    }

    fn startup_items(&self) -> Result<Vec<StartupItem>, String> {
        use StartupSource::*;
        let mut out = Vec::new();
        for source in [UserRun, MachineRun, MachineRun32] {
            let (root, path, _) = location(source);
            for (name, command) in Key::open(root, path).map(|k| k.strings()).unwrap_or_default() {
                out.push(StartupItem { id: name.clone(), enabled: approved(source, &name), name, icon: icon_key(&command), command, source });
            }
        }
        for source in [UserFolder, CommonFolder] {
            let var = if source == UserFolder { "APPDATA" } else { "ProgramData" };
            let Some(base) = std::env::var_os(var) else { continue };
            let dir = PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
            for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let file = f.file_name().to_string_lossy().into_owned();
                if file.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                out.push(StartupItem {
                    enabled: approved(source, &file),
                    name: f.path().file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                    icon: icon_key(&f.path().to_string_lossy()),
                    command: f.path().to_string_lossy().into_owned(),
                    id: file,
                    source,
                });
            }
        }
        out.sort_by_key(|i| i.name.to_lowercase());
        Ok(out)
    }
}

fn ok(r: i32) -> Result<(), ActionError> {
    if r != 0 { Ok(()) } else { Err(last_error()) }
}

fn nt(status: NTSTATUS) -> Result<(), ActionError> {
    // SAFETY: pure conversion.
    if status >= 0 { Ok(()) } else { Err(error(unsafe { RtlNtStatusToDosError(status) })) }
}

/// Opens the process and verifies it is still the same one. An open handle keeps the
/// PID reserved, so nothing can take its place afterwards.
fn open(p: &ProcRef, access: u32) -> Result<Handle, ActionError> {
    let mut t = [FILETIME::default(); 4];
    let mut code = 0;
    // SAFETY: the handles are owned; the outputs are live locals.
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, p.pid));
        if h.0.is_null() {
            return Err(match GetLastError() {
                // Windows' answer for a process ID that is not in use.
                ERROR_INVALID_PARAMETER => ActionError::Gone,
                code => error(code),
            });
        }
        let [created, exited, kernel, user] = &mut t;
        ok(GetProcessTimes(h.0, created, exited, kernel, user))?;
        ok(GetExitCodeProcess(h.0, &raw mut code))?;
        let start = u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime);
        if start != p.start {
            return Err(ActionError::Gone);
        }
        if access == 0 {
            return Ok(h);
        }
        // An ended process lingers while any program holds a handle to it. Windows then denies
        // access, which must not be mistaken for missing administrator rights.
        if code != STILL_ACTIVE as u32 {
            return Err(ActionError::Gone);
        }
        let full = Handle(OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, 0, p.pid));
        if full.0.is_null() { Err(last_error()) } else { Ok(full) }
    }
}

/// Windows stops with a blue screen when one of these ends.
fn refuse_critical(h: &Handle) -> Result<(), ActionError> {
    let mut critical = 0u32;
    // SAFETY: class 29 (ProcessBreakOnTermination) writes one u32.
    let r = unsafe { NtQueryInformationProcess(h.0, 29, (&raw mut critical).cast(), 4, std::ptr::null_mut()) };
    if r >= 0 && critical != 0 {
        return Err(ActionError::Other("Windows needs this process to keep running".into()));
    }
    Ok(())
}

fn terminate(h: &Handle) -> Result<(), ActionError> {
    refuse_critical(h)?;
    // SAFETY: live handle with terminate access.
    ok(unsafe { TerminateProcess(h.0, 1) })
}

/// Asks every main window of the process to close. Returns how many there were.
fn close_windows(pid: u32) -> u32 {
    struct Search {
        pid: u32,
        found: u32,
    }
    unsafe extern "system" fn each(w: HWND, s: LPARAM) -> i32 {
        // SAFETY: `s` is the struct below, alive for the whole enumeration.
        unsafe {
            let s = &mut *(s as *mut Search);
            let mut owner = 0;
            GetWindowThreadProcessId(w, &raw mut owner);
            // The desktop answers a close request with the "Shut Down Windows" dialog.
            if owner == s.pid && w != GetShellWindow() && IsWindowVisible(w) != 0 && GetWindow(w, GW_OWNER).is_null() {
                s.found += u32::from(PostMessageW(w, WM_CLOSE, 0, 0) != 0);
            }
        }
        1
    }
    let mut s = Search { pid, found: 0 };
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), (&raw mut s) as LPARAM) };
    s.found
}

fn threads(pid: u32) -> Vec<String> {
    let mut all = Vec::new();
    // SAFETY: the handles are owned, the entry carries its own size, and the outputs are live locals.
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0));
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snap.0, &raw mut e);
        while more != 0 {
            if e.th32OwnerProcessID == pid {
                all.push((e.th32ThreadID, e.tpBasePri));
            }
            more = Thread32Next(snap.0, &raw mut e);
        }
    }
    all.sort_unstable();
    all.into_iter().map(|(id, priority)| thread(id, priority)).collect()
}

fn thread(id: u32, priority: i32) -> String {
    let (mut text, mut name) = (format!("{id}  priority {priority}"), std::ptr::null_mut());
    let mut t = [FILETIME::default(); 4];
    // SAFETY: the handle is owned, and Windows hands over the name, which is freed once.
    unsafe {
        let h = Handle(OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id));
        if h.0.is_null() {
            return text;
        }
        let [created, exited, kernel, user] = &mut t;
        if GetThreadTimes(h.0, created, exited, kernel, user) != 0 {
            let ticks: u64 = t[2..].iter().map(|t| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)).sum();
            text += &format!(", {:.1} s of CPU time", ticks as f64 / 1e7);
        }
        if GetThreadDescription(h.0, &raw mut name) >= 0 && !name.is_null() {
            let name_text = from_ptr(name);
            LocalFree(name.cast());
            if !name_text.is_empty() {
                text += &format!("  {name_text}");
            }
        }
    }
    text
}

fn switch_to(pids: &[u32]) -> Result<(), ActionError> {
    let window = super::collect::app_windows().into_iter().find(|(_, pid)| pids.contains(pid));
    let Some((w, _)) = window else { return Err(ActionError::Other("it has no window any more".into())) };
    // SAFETY: both accept any window handle, even a stale one.
    unsafe {
        if IsIconic(w) != 0 {
            ShowWindowAsync(w, SW_RESTORE);
        }
        ok(SetForegroundWindow(w))
    }
}

fn kill_tree(p: &ProcRef) -> Result<String, ActionError> {
    let root = open(p, PROCESS_TERMINATE)?;
    refuse_critical(&root)?;
    let mut parents = Vec::new();
    // SAFETY: the snapshot handle is owned and the entry carries its own size.
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap.0, &raw mut e);
        while more != 0 {
            parents.push((e.th32ProcessID, e.th32ParentProcessID));
            more = Process32NextW(snap.0, &raw mut e);
        }
    }
    let rows: Vec<(u32, u32, u64)> = parents.iter().map(|(p, pp)| (*p, *pp, created(*p).unwrap_or(0))).collect();
    let me = std::process::id();
    let mut handles = vec![root];
    for (pid, start) in descendants(p.pid, &rows) {
        if pid != me {
            handles.extend(open(&ProcRef { pid, start, name: String::new() }, PROCESS_TERMINATE));
        }
    }
    let results: Vec<_> = handles.iter().map(terminate).collect();
    results.into_iter().collect::<Result<Vec<()>, _>>()?;
    Ok(format!("{} processes", handles.len()))
}

fn created(pid: u32) -> Option<u64> {
    let mut t = [FILETIME::default(); 4];
    // SAFETY: the handle is owned; the outputs are live locals.
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        let [c, e, k, u] = &mut t;
        if h.0.is_null() || GetProcessTimes(h.0, c, e, k, u) == 0 {
            return None;
        }
    }
    Some(u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime))
}

/// # Safety
/// `h` must be a live process handle with query and read access.
unsafe fn modules(h: HANDLE) -> Vec<String> {
    let mut list = vec![std::ptr::null_mut(); 2048];
    let mut need = 0;
    // SAFETY: each buffer is passed with its own length.
    unsafe {
        let size = size_of_val(&*list) as u32;
        if K32EnumProcessModulesEx(h, list.as_mut_ptr(), size, &raw mut need, LIST_MODULES_ALL) == 0 {
            return Vec::new();
        }
        list.truncate(need as usize / size_of::<HMODULE>());
        let mut name = [0u16; 1024];
        list.iter()
            .map(|m| {
                let n = K32GetModuleFileNameExW(h, *m, name.as_mut_ptr(), 1024);
                String::from_utf16_lossy(&name[..n as usize])
            })
            .filter(|n| !n.is_empty())
            .collect()
    }
}

/// Environment block, found through the process environment block (64-bit layout).
///
/// # Safety
/// `h` must be a live process handle with query and read access.
unsafe fn environment(h: HANDLE) -> Option<Vec<String>> {
    // SAFETY: ReadProcessMemory validates remote addresses and only fills our buffer.
    unsafe {
        let read = |addr: usize, buf: &mut [u8]| {
            let mut n = 0;
            ReadProcessMemory(h, addr as _, buf.as_mut_ptr().cast(), buf.len(), &raw mut n) != 0
        };
        let word = |addr: usize| {
            let mut b = [0; 8];
            read(addr, &mut b).then(|| usize::from_le_bytes(b)).filter(|v| *v != 0)
        };
        let mut basic = [0usize; 6]; // PROCESS_BASIC_INFORMATION
        if NtQueryInformationProcess(h, 0, basic.as_mut_ptr().cast(), 48, std::ptr::null_mut()) < 0 {
            return None;
        }
        let params = word(basic[1] + 0x20)?;
        let (addr, size) = (word(params + 0x80)?, word(params + 0x3F0)?);
        let mut raw = vec![0u8; size.min(1 << 20)];
        if !read(addr, &mut raw) {
            return None;
        }
        let w: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(w.split(|c| *c == 0).take_while(|e| !e.is_empty()).map(narrow).filter(|e| !e.starts_with('=')).collect())
    }
}

// ---- services --------------------------------------------------------------------------

struct Scm(SC_HANDLE);

impl Drop for Scm {
    fn drop(&mut self) {
        // SAFETY: only built around handles opened below.
        unsafe { CloseServiceHandle(self.0) };
    }
}

impl Scm {
    fn open(access: u32) -> Result<Self, ActionError> {
        // SAFETY: null names mean the local machine and default database.
        let h = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), access) };
        if h.is_null() { Err(last_error()) } else { Ok(Self(h)) }
    }
    fn service(&self, id: &str, access: u32) -> Result<Self, ActionError> {
        // SAFETY: live manager handle; the name outlives the call.
        let h = unsafe { OpenServiceW(self.0, wide(id).as_ptr(), access) };
        if h.is_null() { Err(last_error()) } else { Ok(Self(h)) }
    }
    fn state(&self) -> u32 {
        let mut s = SERVICE_STATUS::default();
        // SAFETY: live service handle.
        unsafe { QueryServiceStatus(self.0, &raw mut s) };
        s.dwCurrentState
    }
    fn wait_for(&self, state: u32) -> Result<(), ActionError> {
        for _ in 0..120 {
            if self.state() == state {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(ActionError::Other(format!("the service is still {} after 30 seconds", state_name(self.state()).to_lowercase())))
    }
}

fn state_name(s: u32) -> &'static str {
    match s {
        SERVICE_RUNNING => "Running",
        SERVICE_STOPPED => "Stopped",
        SERVICE_START_PENDING => "Starting",
        SERVICE_STOP_PENDING => "Stopping",
        SERVICE_PAUSED => "Paused",
        _ => "Pending",
    }
}

fn startup_type(m: &Scm, id: &str) -> Option<&'static str> {
    let s = m.service(id, SERVICE_QUERY_CONFIG).ok()?;
    let mut buf = [0u64; 1024];
    let mut need = 0;
    // SAFETY: 8 KiB is the documented maximum size of this structure.
    let kind = unsafe {
        if QueryServiceConfigW(s.0, buf.as_mut_ptr().cast(), 8192, &raw mut need) == 0 {
            return None;
        }
        (*buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType
    };
    Some(match kind {
        SERVICE_AUTO_START => "Automatic",
        SERVICE_DEMAND_START => "Manual",
        SERVICE_DISABLED => "Disabled",
        _ => "Boot",
    })
}

fn service(id: &str, op: ServiceOp) -> Result<(), ActionError> {
    let m = Scm::open(SC_MANAGER_CONNECT)?;
    let access = match op {
        ServiceOp::Start => SERVICE_START,
        ServiceOp::Stop => SERVICE_STOP,
        ServiceOp::Restart => SERVICE_START | SERVICE_STOP,
        ServiceOp::Enable | ServiceOp::Disable => SERVICE_CHANGE_CONFIG,
    };
    let s = m.service(id, access | SERVICE_QUERY_STATUS)?;
    let configure = |kind| {
        let null = std::ptr::null();
        // SAFETY: null and SERVICE_NO_CHANGE leave every other setting alone.
        ok(unsafe {
            let same = SERVICE_NO_CHANGE;
            ChangeServiceConfigW(s.0, same, kind, same, null, null, std::ptr::null_mut(), null, null, null, null)
        })
    };
    if matches!(op, ServiceOp::Stop | ServiceOp::Restart) && s.state() != SERVICE_STOPPED {
        let mut status = SERVICE_STATUS::default();
        // SAFETY: live service handle with stop access.
        ok(unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &raw mut status) })?;
        s.wait_for(SERVICE_STOPPED)?;
    }
    match op {
        ServiceOp::Start | ServiceOp::Restart => {
            // SAFETY: live service handle with start access.
            ok(unsafe { StartServiceW(s.0, 0, std::ptr::null()) })?;
            s.wait_for(SERVICE_RUNNING)
        }
        ServiceOp::Enable => configure(SERVICE_AUTO_START),
        ServiceOp::Disable => configure(SERVICE_DISABLED),
        ServiceOp::Stop => Ok(()),
    }
}

// ---- startup ---------------------------------------------------------------------------

const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// `(hive, Run key, StartupApproved subkey)`
fn location(s: StartupSource) -> (HKEY, &'static str, &'static str) {
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    match s {
        StartupSource::MachineRun => (HKEY_LOCAL_MACHINE, run, "Run"),
        StartupSource::MachineRun32 => {
            (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", "Run32")
        }
        StartupSource::UserFolder => (HKEY_CURRENT_USER, "", "StartupFolder"),
        StartupSource::CommonFolder => (HKEY_LOCAL_MACHINE, "", "StartupFolder"),
        _ => (HKEY_CURRENT_USER, run, "Run"),
    }
}

/// Windows records a switched-off entry as an odd first byte; no record means enabled.
fn approved(source: StartupSource, name: &str) -> bool {
    let (root, _, sub) = location(source);
    let flag = Key::open(root, &format!("{APPROVED}\\{sub}")).and_then(|k| k.bytes(name)?.first().copied());
    flag.is_none_or(|b| b & 1 == 0)
}

/// Uses the switch that Windows itself honours, so the entry is never deleted.
fn set_startup(item: &StartupItem, on: bool) -> Result<(), ActionError> {
    let (root, _, sub) = location(item.source);
    let mut data = [0u8; 12];
    data[0] = if on { 2 } else { 3 };
    if !on {
        let mut t = FILETIME::default();
        // SAFETY: the output is a live local.
        unsafe { GetSystemTimeAsFileTime(&raw mut t) };
        data[4..8].copy_from_slice(&t.dwLowDateTime.to_le_bytes());
        data[8..].copy_from_slice(&t.dwHighDateTime.to_le_bytes());
    }
    let key = Key::create(root, &format!("{APPROVED}\\{sub}")).map_err(error)?;
    key.set_binary(&item.id, &data).map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteKeyValueW;

    fn child() -> (std::process::Child, ProcRef) {
        let c = std::process::Command::new("cmd.exe").args(["/c", "pause"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let pid = c.id();
        (c, ProcRef { pid, start: created(pid).unwrap(), name: "cmd".into() })
    }

    #[test]
    fn control_a_real_process() {
        let (mut c, p) = child();
        let run = |a| WindowsControl.run(&a);
        run(Action::Suspend(p.clone())).unwrap();
        run(Action::Resume(p.clone())).unwrap();
        run(Action::SetPriority(p.clone(), BELOW_NORMAL_PRIORITY_CLASS as i32)).unwrap();
        run(Action::SetAffinity(p.clone(), vec![true])).unwrap();
        let d = WindowsControl.inspect(&p).unwrap();
        assert_eq!(d.affinity.iter().filter(|x| **x).count(), 1);
        assert!(d.facts.iter().any(|f| f.1 == "Below normal"));
        for (fact, sign) in [("Made for", "64-bit"), ("Account", "\\"), ("Administrator rights", "")] {
            assert!(d.facts.iter().any(|f| f.0 == fact && f.1.contains(sign)), "{fact}: {:?}", d.facts);
        }
        assert!(d.threads[0].contains("CPU time"), "{:?}", d.threads);
        assert!(d.env.iter().any(|e| e.to_uppercase().starts_with("PATH=")), "{:?}", d.env);
        let mut other = p.clone();
        other.start += 1;
        assert_eq!(run(Action::ForceKill(other)), Err(ActionError::Gone));
        assert!(c.try_wait().unwrap().is_none());
        run(Action::KillTree(p)).unwrap();
        c.wait().unwrap();
    }

    #[test]
    fn a_refused_change_leaves_the_process_alone() {
        let (mut c, p) = child();
        let run = |a| WindowsControl.run(&a);
        run(Action::SetPriority(p.clone(), BELOW_NORMAL_PRIORITY_CLASS as i32)).unwrap();
        // Only administrators may pick Realtime. Windows would quietly choose High instead.
        let realtime = run(Action::SetPriority(p.clone(), REALTIME_PRIORITY_CLASS as i32));
        let facts = WindowsControl.inspect(&p).unwrap().facts;
        let class = facts.iter().find(|f| f.0 == "Priority class").unwrap().1.clone();
        // An empty core list is invalid, which does not mean that the process has ended.
        let no_cores = run(Action::SetAffinity(p.clone(), vec![false]));
        run(Action::ForceKill(p.clone())).unwrap();
        c.wait().unwrap();
        match realtime {
            Ok(_) => assert_eq!(class, "Realtime"),
            Err(e) => assert_eq!((e, class.as_str()), (ActionError::NeedsAdmin, "Below normal")),
        }
        assert!(matches!(no_cores, Err(ActionError::Other(_))), "{no_cores:?}");
        assert_eq!(run(Action::ForceKill(p)), Err(ActionError::Gone));
    }

    #[test]
    fn startup_switch_round_trips() {
        let item = StartupItem {
            id: "TaskWinluTest".into(),
            name: String::new(),
            command: String::new(),
            icon: String::new(),
            source: StartupSource::UserRun,
            enabled: true,
        };
        assert!(approved(item.source, &item.id));
        set_startup(&item, false).unwrap();
        assert!(!approved(item.source, &item.id));
        set_startup(&item, true).unwrap();
        assert!(approved(item.source, &item.id));
        let key = format!("{APPROVED}\\Run");
        // SAFETY: both strings outlive the call, which removes only the value made above.
        let left = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(&key).as_ptr(), wide(&item.id).as_ptr()) };
        assert_eq!(left, ERROR_SUCCESS);
    }

    #[test]
    fn lists_services() {
        let all = WindowsControl.services().unwrap();
        assert!(all.iter().any(|s| s.running && s.startup != "Unknown"), "{all:?}");
    }
}
