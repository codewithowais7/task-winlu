//! The temperature of each core, from MSI Afterburner while it is open. Windows itself has no way to
//! read it without a driver in its kernel. Afterburner brings one, and shares what it measures with
//! every program that asks.

use super::{Handle, wide};
use windows_sys::Win32::System::Memory::*;

const SHARED: &str = "MAHMSharedMemory";
/// "MAHM". It is another number while Afterburner starts or ends.
const SIGNATURE: u32 = 0x4D41_484D;
/// In each entry: five texts of this length, the value, its two limits, and three numbers.
const TEXT: usize = 260;
const VALUE: usize = 5 * TEXT;

/// One temperature for each of the `logical` processors. Empty without Afterburner.
pub fn core_temps(logical: usize) -> Vec<Option<f32>> {
    read(SHARED).map(|data| temps(&data, logical)).unwrap_or_default()
}

/// A copy of the shared memory with this name.
fn read(name: &str) -> Option<Vec<u8>> {
    // SAFETY: the name outlives the call, the handle is owned here, and the view is read only as far
    // as Windows says that it reaches, before it is closed.
    unsafe {
        let map = Handle(OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr()));
        if map.0.is_null() {
            return None;
        }
        let view = MapViewOfFile(map.0, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            return None;
        }
        let mut info = MEMORY_BASIC_INFORMATION::default();
        VirtualQuery(view.Value, &raw mut info, size_of_val(&info));
        let mut data = vec![0u8; info.RegionSize];
        std::ptr::copy_nonoverlapping(view.Value.cast::<u8>(), data.as_mut_ptr(), data.len());
        UnmapViewOfFile(view);
        Some(data)
    }
}

fn temps(data: &[u8], logical: usize) -> Vec<Option<f32>> {
    let number = |at: usize| Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let header = || Some((number(0)?, number(8)? as usize, number(12)? as usize, number(16)? as usize));
    let Some((SIGNATURE, start, count, size)) = header() else { return Vec::new() };
    let mut out = vec![None; logical];
    for entry in data.get(start..).unwrap_or_default().chunks_exact(size.max(VALUE + 4)).take(count) {
        // The first processor is "CPU1 temperature". "CPU temperature" is the one for all of them.
        let name = text(entry, 0);
        let core = name.strip_prefix("CPU").and_then(|n| n.strip_suffix(" temperature")?.parse::<usize>().ok());
        let value = f32::from_le_bytes([entry[VALUE], entry[VALUE + 1], entry[VALUE + 2], entry[VALUE + 3]]);
        let celsius = if text(entry, TEXT).ends_with('F') { (value - 32.0) / 1.8 } else { value };
        // What it cannot measure has the largest number there is.
        if let Some(slot) = core.and_then(|n| out.get_mut(n.checked_sub(1)?))
            && (1.0..150.0).contains(&celsius)
        {
            *slot = Some(celsius);
        }
    }
    if out.iter().all(Option::is_none) { Vec::new() } else { out }
}

fn text(entry: &[u8], at: usize) -> String {
    entry[at..at + TEXT].iter().take_while(|b| **b != 0).map(|b| char::from(*b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    fn shared(entries: &[(&str, &str, f32)]) -> Vec<u8> {
        let size = VALUE + 24;
        let mut d: Vec<u8> = [SIGNATURE, 0x0002_0000, 32, entries.len() as u32, size as u32, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        for (name, unit, value) in entries {
            let mut e = vec![0u8; size];
            e[..name.len()].copy_from_slice(name.as_bytes());
            let unit: Vec<u8> = unit.chars().map(|c| c as u8).collect();
            e[TEXT..TEXT + unit.len()].copy_from_slice(&unit);
            e[VALUE..VALUE + 4].copy_from_slice(&value.to_le_bytes());
            d.extend(e);
        }
        d
    }

    #[test]
    fn each_core_gets_its_own_temperature() {
        let c = "\u{b0}C";
        let all = [("GPU temperature", c, 50.0), ("CPU1 temperature", c, 61.0), ("CPU3 temperature", "\u{b0}F", 212.0), ("CPU2 temperature", c, f32::MAX)];
        let all = [&all[..], &[("CPU temperature", c, 99.0), ("CPU1 usage", "%", 12.0), ("CPU9 temperature", c, 70.0)]].concat();
        assert_eq!(temps(&shared(&all), 4), [Some(61.0), None, Some(100.0), None]);
        assert!(temps(&shared(&[("GPU temperature", c, 50.0)]), 4).is_empty());
        // Whatever stands there, reading it must not fail.
        let whole = shared(&all);
        for n in 0..whole.len() {
            temps(&whole[..n], 4);
        }
        assert!(temps(&[0xff; 4000], 4).is_empty() && temps(&[], 4).is_empty());
    }

    #[test]
    fn it_reads_what_another_program_shares() {
        let name = format!("taskwinlu test {}", std::process::id());
        assert_eq!(read(&name), None);
        let data = shared(&[("CPU2 temperature", "\u{b0}C", 55.0)]);
        // SAFETY: the name outlives the call, and the view is as large as what is written to it.
        let _map = unsafe {
            let map = Handle(CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, data.len() as u32, wide(&name).as_ptr()));
            let view = MapViewOfFile(map.0, FILE_MAP_WRITE, 0, 0, 0);
            std::ptr::copy_nonoverlapping(data.as_ptr(), view.Value.cast::<u8>(), data.len());
            UnmapViewOfFile(view);
            map
        };
        assert_eq!(temps(&read(&name).unwrap(), 2), [None, Some(55.0)]);
    }
}
