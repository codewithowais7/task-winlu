//! GPUs: NVML for NVIDIA, `sysfs` for AMD and Intel.

use super::{file_name, list, read, read_num};
use crate::platform::nvidia::Nvidia;
use crate::platform::{GpuFrame, GpuProbe};
use crate::telemetry::model::Gpu;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Probe {
    nvidia: Nvidia,
    names: HashMap<String, String>,
}

impl GpuProbe for Probe {
    fn poll(&mut self) -> GpuFrame {
        let mut frame = GpuFrame::default();
        let mut cards: Vec<PathBuf> = list("/sys/class/drm")
            .filter(|p| file_name(p).strip_prefix("card").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
            .collect();
        cards.sort();
        let mut nvidia = Vec::new();
        for card in cards {
            let dev = card.join("device");
            let Ok(real) = std::fs::canonicalize(&dev) else { continue };
            let id = file_name(&real);
            // Asked first, because reading most other files would wake the device.
            let asleep = read(dev.join("power/runtime_status")).as_deref() == Some("suspended");
            match read(dev.join("vendor")).as_deref() {
                Some("0x10de") => nvidia.push((id, asleep)),
                Some("0x1002") => frame.gpus.push(amd(&dev, id, asleep)),
                Some("0x8086") => frame.gpus.push(intel(&card, id, asleep)),
                _ => {}
            }
        }
        // Skip the driver entirely while every NVIDIA GPU sleeps.
        if nvidia.iter().any(|(_, asleep)| !asleep)
            && let Some(mut f) = self.nvidia.poll(true)
        {
            self.names.extend(f.gpus.iter().map(|g| (g.id.clone(), g.name.clone())));
            nvidia.retain(|(id, _)| !f.gpus.iter().any(|g| g.id == *id));
            frame.gpus.append(&mut f.gpus);
            frame.per_process = f.per_process;
        }
        for (id, asleep) in nvidia {
            let name = self.names.get(&id).cloned().unwrap_or_else(|| "NVIDIA GPU".into());
            frame.gpus.push(Gpu { id, name, asleep, ..Gpu::default() });
        }
        frame.gpus.sort_by(|a, b| a.id.cmp(&b.id));
        frame
    }
}

fn hwmon(dev: &Path) -> Option<PathBuf> {
    list(dev.join("hwmon")).next()
}

fn milli(dir: &Path, file: &str) -> Option<f32> {
    read_num::<f32>(dir.join(file)).map(|v| v / 1000.0)
}

fn amd(dev: &Path, id: String, asleep: bool) -> Gpu {
    let mut g = Gpu {
        id,
        name: read(dev.join("product_name")).filter(|n| !n.is_empty()).unwrap_or_else(|| "AMD Radeon Graphics".into()),
        asleep,
        ..Gpu::default()
    };
    if asleep {
        return g;
    }
    g.util = read_num(dev.join("gpu_busy_percent"));
    g.vram_used = read_num(dev.join("mem_info_vram_used"));
    g.vram_total = read_num(dev.join("mem_info_vram_total"));
    if let Some(h) = hwmon(dev) {
        let micro = |f: &str| milli(&h, f).map(|v| v / 1000.0);
        g.temp = milli(&h, "temp1_input");
        g.power_w = micro("power1_average").or_else(|| micro("power1_input"));
        g.power_limit_w = micro("power1_cap");
        g.fan = read_num::<f32>(h.join("pwm1")).map(|v| v / 255.0 * 100.0);
        let mhz = |f: &str| read_num::<u64>(h.join(f)).map(|hz| (hz / 1_000_000) as u32);
        g.core_mhz = mhz("freq1_input");
        g.mem_mhz = mhz("freq2_input");
    }
    g
}

fn intel(card: &Path, id: String, asleep: bool) -> Gpu {
    let mut g = Gpu { id, name: "Intel Graphics".into(), asleep, ..Gpu::default() };
    if !asleep {
        g.core_mhz = read_num(card.join("gt_act_freq_mhz"))
            .or_else(|| read_num(card.join("device/tile0/gt0/freq0/act_freq")));
        if let Some(h) = hwmon(&card.join("device")) {
            g.temp = milli(&h, "temp1_input");
        }
    }
    g
}
