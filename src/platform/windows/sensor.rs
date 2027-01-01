//! The temperature of the processor, from the driver that Intel's laptops come with. At first
//! Windows lets only administrators read it. One of them can allow it to everybody at the computer.

use crate::telemetry::model::ActionError;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows_sys::Win32::System::Diagnostics::Etw::{EventAccessControl, EventAccessRemove, EventSecurityAddDACL};
use windows_sys::core::GUID;

// Every Windows has these, but no header describes them.
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WmiOpenBlock(guid: *const GUID, access: u32, block: *mut *mut c_void) -> u32;
    fn WmiQueryAllDataW(block: *mut c_void, size: *mut u32, buffer: *mut c_void) -> u32;
    fn WmiCloseBlock(block: *mut c_void) -> u32;
}

const QUERY: u32 = 1;
/// `EsifDeviceInformation` in `root\wmi`.
const PROCESSOR: GUID = GUID::from_u128(0xab27db29_db25_42e6_a3e7_28bd46bdb999);
/// The SID S-1-5-4, `INTERACTIVE`: whoever has signed in at the computer.
const INTERACTIVE: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 4, 0, 0, 0];

/// The temperature, or `Err` when this program may not read it.
type Answer = Result<Option<f32>, ()>;

/// Asks again and again in a thread of its own. The driver asks the firmware, which can take
/// seconds, and nothing else may wait for that.
pub struct Watch(Arc<Mutex<Answer>>);

impl Watch {
    pub fn start() -> Self {
        let latest = Arc::new(Mutex::new(Ok(None)));
        let goes_on = Arc::downgrade(&latest);
        std::thread::spawn(move || {
            while let Some(latest) = goes_on.upgrade() {
                let answer = celsius();
                *latest.lock().unwrap_or_else(PoisonError::into_inner) = answer;
                drop(latest);
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        Self(latest)
    }

    pub fn latest(&self) -> Answer {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn celsius() -> Answer {
    match read(&PROCESSOR) {
        Ok(data) => Ok(processor_celsius(&data)),
        Err(ERROR_ACCESS_DENIED) => Err(()),
        Err(_) => Ok(None),
    }
}

/// Whether everybody at the computer may read the temperature, and nothing but read it. Without
/// that, Windows goes by its own rules again.
pub fn allow(on: bool) -> Result<(), ActionError> {
    // SAFETY: both pointers are to constants, and the SID is a whole one.
    let code = unsafe {
        if on {
            EventAccessControl(&PROCESSOR, EventSecurityAddDACL as u32, INTERACTIVE.as_ptr().cast_mut().cast(), QUERY, true)
        } else {
            EventAccessRemove(&PROCESSOR)
        }
    };
    match code {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND if !on => Ok(()),
        code => Err(super::error(code)),
    }
}

fn read(guid: &GUID) -> Result<Vec<u8>, u32> {
    let mut block = std::ptr::null_mut();
    // Aligned for the numbers in it.
    let mut buf = vec![0u64; 1024];
    // SAFETY: the pointers are to live locals, the buffer is passed with its own size, and the block
    // is closed once.
    unsafe {
        let code = WmiOpenBlock(guid, QUERY, &raw mut block);
        if code != ERROR_SUCCESS {
            return Err(code);
        }
        let mut size = (buf.len() * 8) as u32;
        let mut code = WmiQueryAllDataW(block, &raw mut size, buf.as_mut_ptr().cast());
        if code == ERROR_INSUFFICIENT_BUFFER && size < 1 << 20 {
            buf.resize(size as usize / 8 + 1, 0);
            size = (buf.len() * 8) as u32;
            code = WmiQueryAllDataW(block, &raw mut size, buf.as_mut_ptr().cast());
        }
        WmiCloseBlock(block);
        if code != ERROR_SUCCESS {
            return Err(code);
        }
    }
    Ok(buf.iter().flat_map(|v| v.to_le_bytes()).collect())
}

fn processor_celsius(data: &[u8]) -> Option<f32> {
    // The same driver may also know the temperature of the case or of the memory.
    let all = instances(data);
    let mut own = all.iter().filter(|(name, _)| name.to_uppercase().starts_with(r"PCI\VEN_8086"));
    own.find_map(|(_, values)| number(values, 0).filter(|v| *v > 0)).map(|v| {
        // The driver describes it as tenths of a kelvin, but on the computer at hand it is in degrees.
        if v > 1500 { v as f32 / 10.0 - 273.15 } else { v as f32 }
    })
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// The name and the values of each instance in a chain of `WNODE_ALL_DATA`.
fn instances(mut node: &[u8]) -> Vec<(String, &[u8])> {
    const FIXED: u32 = 0x10;
    let mut out = Vec::new();
    loop {
        let at = |offset: usize| number(node, offset).unwrap_or(0) as usize;
        let fixed = at(44) as u32 & FIXED != 0;
        for i in 0..at(52).min(256) {
            let (start, len) = if fixed { (at(48) + i * at(60).next_multiple_of(8), at(60)) } else { (at(60 + i * 8), at(64 + i * 8)) };
            let name = at(at(56) + i * 4);
            let chars = node.get(name..name + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
            if let (Some(name), Some(values)) = (node.get(name + 2..name + 2 + chars), node.get(start..start + len)) {
                let name: Vec<u16> = name.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                out.push((String::from_utf16_lossy(&name), values));
            }
        }
        // How far it is to the next one, if more than one driver has answered.
        match at(12) {
            0 => return out,
            next => node = node.get(next..).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One node with instances of two numbers each.
    fn node(all: &[(&str, u32)]) -> Vec<u8> {
        let mut d = vec![0u8; 64 + all.len() * 4];
        let put = |d: &mut Vec<u8>, at: usize, v: usize| d[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        put(&mut d, 44, 0x10);
        put(&mut d, 52, all.len());
        put(&mut d, 56, 64);
        put(&mut d, 60, 8);
        for (i, (name, _)) in all.iter().enumerate() {
            let here = d.len();
            put(&mut d, 64 + i * 4, here);
            d.extend((name.len() as u16 * 2).to_le_bytes());
            d.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        }
        d.resize(d.len().next_multiple_of(8), 0);
        let data = d.len();
        put(&mut d, 48, data);
        for (_, value) in all {
            d.extend([*value, 157].iter().flat_map(|v| v.to_le_bytes()));
        }
        d
    }

    #[test]
    fn only_the_processor_counts() {
        let cpu = r"PCI\VEN_8086&DEV_A71D\3&11583659&1&20_0";
        assert_eq!(processor_celsius(&node(&[(r"ACPI\INTC1046\1", 40), (cpu, 0), (cpu, 61)])), Some(61.0));
        assert_eq!(processor_celsius(&node(&[(cpu, 3342)])).map(f32::round), Some(61.0));
        assert_eq!(processor_celsius(&node(&[(r"ACPI\INTC1046\1", 40)])), None);
        // Whatever a driver answers, reading it must not fail.
        let whole = node(&[(cpu, 61)]);
        for n in 0..whole.len() {
            instances(&whole[..n]);
        }
        assert!(instances(&[0xff; 200]).is_empty());
    }

    #[test]
    fn windows_answers_in_this_layout() {
        // The tables of the firmware, which every computer has and everybody may read.
        let data = read(&GUID::from_u128(0x8f680850_a584_11d1_bf38_00a0c9062910)).unwrap();
        let all = instances(&data);
        assert!(!all.is_empty() && !all[0].0.is_empty() && all[0].1.len() > 100, "{:?}", all.iter().map(|i| (&i.0, i.1.len())).collect::<Vec<_>>());
    }
}
