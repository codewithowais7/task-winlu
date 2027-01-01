//! GPUs: the same performance counters Task Manager reads, plus NVML sensors.

use super::pdh::{Counter, Query, values};
use super::registry::Key;
use crate::platform::nvidia::Nvidia;
use crate::platform::{GpuFrame, GpuProbe};
use crate::telemetry::model::Gpu;
use std::collections::{BTreeMap, HashMap};
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

pub struct Probe {
    query: Option<Query>,
    engines: Option<Counter>,
    dedicated: Option<Counter>,
    shared: Option<Counter>,
    /// By the LUID. They never change while Windows runs.
    facts: HashMap<u64, Vec<(&'static str, String)>>,
    nvidia: Nvidia,
}

struct Adapter {
    name: String,
    vendor: u64,
    vram: u64,
    shared: u64,
    driver: u64,
    /// The newest Direct3D that it knows, such as 0xc200 for 12.2.
    level: u64,
}

impl Probe {
    pub fn new() -> Self {
        let query = Query::new();
        let add = |p: &str| query.as_ref()?.add(p);
        let engines = add(r"\GPU Engine(*)\Utilization Percentage");
        let dedicated = add(r"\GPU Adapter Memory(*)\Dedicated Usage");
        let shared = add(r"\GPU Adapter Memory(*)\Shared Usage");
        if let Some(q) = &query {
            q.collect();
        }
        Self { query, engines, dedicated, shared, facts: HashMap::new(), nvidia: Nvidia::default() }
    }
}

impl GpuProbe for Probe {
    fn poll(&mut self) -> GpuFrame {
        if let Some(q) = &self.query {
            q.collect();
        }
        let rows = values(self.engines.as_ref());
        let (busy, per_process) = engine_load(&rows);
        let parts = part_load(&rows);
        let shared: HashMap<u64, f64> = values(self.shared.as_ref()).iter().filter_map(|(i, v)| Some((parse_luid(i)?, *v))).collect();
        let mut frame = GpuFrame { gpus: Vec::new(), per_process: (!rows.is_empty()).then_some(per_process) };
        let known = adapters();
        let mut nvml = self.nvidia.poll(false).map(|f| f.gpus).unwrap_or_default();
        for (instance, used) in values(self.dedicated.as_ref()) {
            let Some(luid) = parse_luid(&instance) else { continue };
            // 0x1414 is Microsoft's software renderer.
            let Some(a) = known.get(&luid).filter(|a| a.vendor != 0x1414) else { continue };
            // An adapter without busy engines has no rows, but no rows at all means no answer.
            let util = (!rows.is_empty()).then(|| busy.get(&luid).copied().unwrap_or(0.0));
            let sensors = (a.vendor == 0x10DE)
                .then(|| nvml.iter().position(|g| a.name.contains(&g.name) || g.name.contains(&a.name)))
                .flatten()
                .map(|i| nvml.remove(i));
            let twin = frame.gpus.iter().filter(|g| g.name == a.name).count();
            frame.gpus.push(Gpu {
                // The LUID changes on every boot; the name keeps history attached.
                id: format!("{} {twin}", a.name),
                name: a.name.clone(),
                util,
                vram_used: Some(used as u64),
                vram_total: Some(a.vram).filter(|v| *v > 0),
                shared_used: shared.get(&luid).map(|v| *v as u64),
                shared_total: Some(a.shared).filter(|v| *v > 0),
                engines: if rows.is_empty() { Vec::new() } else { PARTS.map(|(name, _)| (name, parts.get(&(luid, name)).copied().unwrap_or(0.0))).to_vec() },
                facts: self.facts.entry(luid).or_insert_with(|| facts(a)).clone(),
                ..sensors.unwrap_or_default()
            });
        }
        frame.gpus.append(&mut nvml);
        frame
    }
}

/// Load per adapter and per process. Like Task Manager, the busiest engine counts.
fn engine_load(rows: &[(String, f64)]) -> (HashMap<u64, f32>, HashMap<u32, f32>) {
    let mut engines: BTreeMap<(u64, &str), f64> = BTreeMap::new();
    let mut processes: HashMap<u32, f32> = HashMap::new();
    for (name, v) in rows {
        let (Some(luid), Some(engine)) = (parse_luid(name), name.split("_eng_").nth(1)) else { continue };
        *engines.entry((luid, engine)).or_default() += v;
        if let Some(pid) = name.strip_prefix("pid_").and_then(|s| s.split('_').next()?.parse().ok()) {
            let e = processes.entry(pid).or_default();
            *e = e.max(*v as f32).min(100.0);
        }
    }
    let mut adapters: HashMap<u64, f32> = HashMap::new();
    for ((luid, _), v) in engines {
        let e = adapters.entry(luid).or_default();
        *e = e.max(v as f32).min(100.0);
    }
    (adapters, processes)
}

/// The parts that Task Manager shows too, and how Windows calls them.
const PARTS: [(&str, &str); 4] = [("3D", "3D"), ("Copy", "Copy"), ("Video encode", "VideoEncode"), ("Video decode", "VideoDecode")];

/// Load of each part of an adapter. It may have several of a kind, and the busiest one counts.
fn part_load(rows: &[(String, f64)]) -> HashMap<(u64, &'static str), f32> {
    let mut engines: HashMap<(u64, &str, &'static str), f64> = HashMap::new();
    for (name, v) in rows {
        let Some((engine, kind)) = name.split("_eng_").nth(1).and_then(|e| e.split_once("_engtype_")) else { continue };
        // Some drivers write "Video Encode", and a second one of a kind has a number behind it.
        let kind = kind.replace(' ', "");
        let part = PARTS.iter().find(|(_, k)| kind.trim_end_matches(|c: char| c == '_' || c.is_ascii_digit() && *k != "3D").eq_ignore_ascii_case(k));
        if let (Some(luid), Some((part, _))) = (parse_luid(name), part) {
            *engines.entry((luid, engine, part)).or_default() += v;
        }
    }
    let mut out = HashMap::new();
    for ((luid, _, part), v) in engines {
        let e: &mut f32 = out.entry((luid, part)).or_default();
        *e = e.max(v as f32).min(100.0);
    }
    out
}

/// What Windows has noted about an adapter when its driver was installed.
fn facts(a: &Adapter) -> Vec<(&'static str, String)> {
    const DISPLAYS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let open = |path: &str| Key::open(HKEY_LOCAL_MACHINE, path);
    let mut out = vec![("Windows driver", version(a.driver))];
    let drivers = open(DISPLAYS).map(|k| k.subkeys()).unwrap_or_default();
    let own = drivers.iter().find_map(|n| open(&format!(r"{DISPLAYS}\{n}")).filter(|k| k.string("DriverDesc").as_ref() == Some(&a.name)).map(|k| (n, k)));
    if let Some((number, key)) = own {
        out.extend(key.string("DriverDate").and_then(|d| date(&d)).map(|d| ("Driver date", d)));
        if let Some(size) = key.number("HardwareInformation.qwMemorySize").filter(|s| a.vram > 0 && *s >= a.vram) {
            // The driver leaves out a few megabytes of what is on the card.
            out.push(("Reserved memory", format!("{} MB", size.next_multiple_of(256 << 20).saturating_sub(a.vram) >> 20)));
        }
        out.extend(place(number).map(|p| ("Location", p)));
    }
    if a.level > 0 {
        out.push(("DirectX", format!("{} (level {}.{})", a.level >> 12, a.level >> 12, a.level >> 8 & 15)));
    }
    out
}

/// `32.0.16.2101` from one number.
fn version(v: u64) -> String {
    [48, 32, 16, 0].map(|by| (v >> by & 0xffff).to_string()).join(".")
}

/// Windows notes `10-19-2026`, and the rest of the app writes 2026-10-19.
fn date(d: &str) -> Option<String> {
    let parts: Vec<u32> = d.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [month, day, year] = parts[..] else { return None };
    Some(format!("{year}-{month:02}-{day:02}"))
}

/// Where the device with the display driver `number` is.
fn place(number: &str) -> Option<String> {
    const DEVICES: &str = r"SYSTEM\CurrentControlSet\Enum\PCI";
    let open = |path: &str| Key::open(HKEY_LOCAL_MACHINE, path);
    for device in open(DEVICES)?.subkeys().iter().filter(|d| d.starts_with("VEN_")) {
        let device = format!(r"{DEVICES}\{device}");
        for one in open(&device).map(|k| k.subkeys()).unwrap_or_default() {
            let Some(k) = open(&format!(r"{device}\{one}")) else { continue };
            if k.string("Driver").is_some_and(|d| d.to_lowercase() == format!(r"{{4d36e968-e325-11ce-bfc1-08002be10318}}\{number}")) {
                return slot(&k.string("LocationInformation")?);
            }
        }
    }
    None
}

/// The three numbers at the end of `@System32\drivers\pci.sys,#65536;PCI bus %1, device %2, function %3;(1,0,0)`.
fn slot(text: &str) -> Option<String> {
    let numbers: Vec<&str> = text.rsplit_once('(')?.1.trim_end_matches(')').split(',').collect();
    let [bus, device, function] = numbers[..] else { return None };
    Some(format!("PCI bus {bus}, device {device}, function {function}"))
}

/// `..luid_0x00000000_0x0000C2E1_phys_0..` as one number.
fn parse_luid(s: &str) -> Option<u64> {
    let mut parts = s.split("luid_").nth(1)?.split('_');
    let mut hex = || u64::from_str_radix(parts.next()?.trim_start_matches("0x"), 16).ok();
    Some(hex()? << 32 | hex()?)
}

fn adapters() -> HashMap<u64, Adapter> {
    let path = r"SOFTWARE\Microsoft\DirectX";
    let Some(root) = Key::open(HKEY_LOCAL_MACHINE, path) else { return HashMap::new() };
    root.subkeys()
        .iter()
        .filter_map(|k| {
            let k = Key::open(HKEY_LOCAL_MACHINE, &format!("{path}\\{k}"))?;
            let a = Adapter {
                name: k.string("Description")?,
                vendor: k.number("VendorId").unwrap_or(0),
                vram: k.number("DedicatedVideoMemory").unwrap_or(0),
                shared: k.number("SharedSystemMemory").unwrap_or(0),
                driver: k.number("DriverVersion").unwrap_or(0),
                level: k.number("MaxD3D12FeatureLevel").or_else(|| k.number("MaxD3D11FeatureLevel")).unwrap_or(0),
            };
            Some((k.number("AdapterLuid")?, a))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busiest_engine_wins() {
        let row = |pid: u32, eng: &str, v: f64| (format!("pid_{pid}_luid_0x00000001_0x0000C2E1_phys_0_eng_{eng}"), v);
        let rows = [row(7, "0_engtype_3D", 30.0), row(8, "0_engtype_3D", 20.0), row(7, "3_engtype_VideoDecode", 40.0)];
        let (adapters, processes) = engine_load(&rows);
        assert_eq!(adapters[&0x1_0000_C2E1], 50.0);
        assert_eq!((processes[&7], processes[&8]), (40.0, 20.0));
    }

    #[test]
    fn each_part_has_its_own_load() {
        let row = |pid: u32, eng: &str, v: f64| (format!("pid_{pid}_luid_0x00000000_0x0000C2E1_phys_0_eng_{eng}"), v);
        let rows = [
            row(7, "0_engtype_3D", 30.0),
            row(8, "0_engtype_3D", 20.0),
            row(7, "1_engtype_Copy", 5.0),
            row(7, "2_engtype_Copy", 9.0),
            row(7, "3_engtype_Video Encode", 40.0),
            row(7, "4_engtype_VideoDecode_1", 11.0),
            row(7, "5_engtype_Compute_0", 99.0),
        ];
        let parts = part_load(&rows);
        assert_eq!(PARTS.map(|(name, _)| parts[&(0xC2E1, name)]), [50.0, 9.0, 40.0, 11.0]);
    }

    #[test]
    fn notes_of_windows_are_readable() {
        assert_eq!(version(9_007_199_255_791_669), "32.0.16.2101");
        assert_eq!(date("10-19-2026").as_deref(), Some("2026-10-19"));
        assert_eq!(date("soon"), None);
        let text = r"@System32\drivers\pci.sys,#65536;PCI bus %1, device %2, function %3;(1,0,0)";
        assert_eq!(slot(text).as_deref(), Some("PCI bus 1, device 0, function 0"));
        assert_eq!(slot("Internal"), None);
    }
}
