//! NVIDIA telemetry through NVML, loaded at run time. Without the driver this is a no-op.

use super::GpuFrame;
use crate::telemetry::model::Gpu;
use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::error::NvmlError;
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(60);
const RELEASE_AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Nvidia {
    nvml: Option<Nvml>,
    retry_at: Option<Instant>,
    idle_since: Option<Instant>,
    last_sample: u64,
}

impl Nvidia {
    /// `releasable`: close NVML once every GPU is unused, because an open handle
    /// stops a hybrid laptop from powering its GPU down.
    pub fn poll(&mut self, releasable: bool) -> Option<GpuFrame> {
        if self.nvml.is_none() {
            if self.retry_at.is_some_and(|t| Instant::now() < t) {
                return None;
            }
            self.nvml = Nvml::init().ok();
            self.retry_at = Some(Instant::now() + RETRY);
        }
        let nvml = self.nvml.as_ref()?;
        let driver = nvml.sys_driver_version().ok();
        let mut frame = GpuFrame::default();
        let mut busy = false;
        for i in 0..nvml.device_count().ok()? {
            let Ok(d) = nvml.device_by_index(i) else { continue };
            let mem = d.memory_info().ok();
            let util = d.utilization_rates().ok().map(|u| u.gpu as f32);
            busy |= util.is_none_or(|u| u > 0.0)
                || d.running_graphics_processes_count().unwrap_or(1) > 0
                || d.running_compute_processes_count().unwrap_or(1) > 0;
            let place = d.pci_info().map(|p| short_pci(&p.bus_id)).ok();
            let engine = |name, v: Result<u32, NvmlError>| v.ok().map(|v| (name, v as f32));
            frame.gpus.push(Gpu {
                facts: place.iter().map(|p| ("Location", format!("PCI {p}"))).collect(),
                id: place.unwrap_or_else(|| format!("nvidia{i}")),
                name: d.name().unwrap_or_else(|_| "NVIDIA GPU".into()),
                driver: driver.clone(),
                util,
                engines: [
                    engine("Video encode", d.encoder_utilization().map(|u| u.utilization)),
                    engine("Video decode", d.decoder_utilization().map(|u| u.utilization)),
                ]
                .into_iter()
                .flatten()
                .collect(),
                shared_used: None,
                shared_total: None,
                vram_used: mem.as_ref().map(|m| m.used),
                vram_total: mem.as_ref().map(|m| m.total),
                temp: d.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32),
                power_w: d.power_usage().ok().map(|mw| mw as f32 / 1000.0),
                power_limit_w: d.enforced_power_limit().ok().map(|mw| mw as f32 / 1000.0),
                fan: d.fan_speed(0).ok().map(|f| f as f32),
                core_mhz: d.clock_info(Clock::Graphics).ok(),
                mem_mhz: d.clock_info(Clock::Memory).ok(),
                asleep: false,
            });
            let samples = match d.process_utilization_stats(self.last_sample) {
                Ok(s) => s,
                // The driver's way of saying "nothing ran since you last asked".
                Err(NvmlError::NotFound) => Vec::new(),
                Err(_) => continue,
            };
            let map = frame.per_process.get_or_insert_default();
            for s in samples {
                self.last_sample = self.last_sample.max(s.timestamp);
                let e = map.entry(s.pid).or_insert(0.0f32);
                *e = e.max(s.sm_util.min(100) as f32);
            }
        }
        if busy || !releasable {
            self.idle_since = None;
        } else if self.idle_since.get_or_insert_with(Instant::now).elapsed() > RELEASE_AFTER {
            self.nvml = None;
            self.idle_since = None;
            self.retry_at = Some(Instant::now() + RETRY);
        }
        Some(frame)
    }
}

/// `00000000:01:00.0` and `0000:01:00.0` both become `0000:01:00.0`.
fn short_pci(id: &str) -> String {
    let id = id.trim_matches('\0').to_lowercase();
    match id.split_once(':') {
        Some((dom, rest)) if dom.len() > 4 => format!("{}:{rest}", &dom[dom.len() - 4..]),
        _ => id,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pci_ids_match_sysfs_names() {
        assert_eq!(super::short_pci("00000000:01:00.0"), "0000:01:00.0");
        assert_eq!(super::short_pci("0000:0A:00.0"), "0000:0a:00.0");
    }
}
