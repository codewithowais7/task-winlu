//! Performance Data Helper queries with language-independent counter names.

use super::{from_ptr, wide};
use windows_sys::Win32::System::Performance::*;

/// Report real values above 100 %, e.g. a boosted clock.
const PDH_FMT_NOCAP100: u32 = 0x8000;

pub struct Query(PDH_HQUERY);

// SAFETY: PDH query handles are not tied to the thread that opened them, and `Query`
// is only ever used by one thread at a time.
unsafe impl Send for Query {}

pub struct Counter(PDH_HCOUNTER);
// SAFETY: see `Query`.
unsafe impl Send for Counter {}

impl Query {
    pub fn new() -> Option<Self> {
        let mut q = std::ptr::null_mut();
        // SAFETY: the output pointer is valid; a null source means live data.
        (unsafe { PdhOpenQueryW(std::ptr::null(), 0, &raw mut q) } == 0).then_some(Self(q))
    }

    pub fn add(&self, path: &str) -> Option<Counter> {
        let mut c = std::ptr::null_mut();
        // SAFETY: the path outlives the call.
        (unsafe { PdhAddEnglishCounterW(self.0, wide(path).as_ptr(), 0, &raw mut c) } == 0).then_some(Counter(c))
    }

    pub fn collect(&self) -> bool {
        // SAFETY: the handle is live until drop.
        unsafe { PdhCollectQueryData(self.0) == 0 }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the handle was opened in `new`.
        unsafe { PdhCloseQuery(self.0) };
    }
}

impl Counter {
    /// Current value of every instance.
    pub fn values(&self) -> Vec<(String, f64)> {
        let (mut size, mut count) = (0u32, 0u32);
        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        // SAFETY: the first call sizes the buffer, which is over-aligned through u64. The
        // items point into that same buffer, which lives until the values are copied.
        unsafe {
            PdhGetFormattedCounterArrayW(self.0, format, &raw mut size, &raw mut count, std::ptr::null_mut());
            if size == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u64; (size as usize).div_ceil(8) + 512];
            size = (buf.len() * 8) as u32;
            let items: *mut PDH_FMT_COUNTERVALUE_ITEM_W = buf.as_mut_ptr().cast();
            if PdhGetFormattedCounterArrayW(self.0, format, &raw mut size, &raw mut count, items) != 0 {
                return Vec::new();
            }
            std::slice::from_raw_parts(items, count as usize)
                .iter()
                .filter(|i| i.FmtValue.CStatus <= PDH_CSTATUS_NEW_DATA)
                .map(|i| (from_ptr(i.szName), i.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }

    pub fn value(&self) -> Option<f64> {
        self.values().first().map(|v| v.1)
    }
}

pub fn values(c: Option<&Counter>) -> Vec<(String, f64)> {
    c.map(Counter::values).unwrap_or_default()
}
