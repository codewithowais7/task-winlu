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
    nvidia: Nvidia,
}

struct Adapter {
    name: String,
    vendor: u64,
    vram: u64,
}

impl Probe {
    pub fn new() -> Self {
        let query = Query::new();
        let add = |p: &str| query.as_ref()?.add(p);
        let engines = add(r"\GPU Engine(*)\Utilization Percentage");
        let dedicated = add(r"\GPU Adapter Memory(*)\Dedicated Usage");
        if let Some(q) = &query {
            q.collect();
        }
        Self { query, engines, dedicated, nvidia: Nvidia::default() }
    }
}

impl GpuProbe for Probe {
    fn poll(&mut self) -> GpuFrame {
        if let Some(q) = &self.query {
            q.collect();
        }
        let rows = values(self.engines.as_ref());
        let (busy, per_process) = engine_load(&rows);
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
}
