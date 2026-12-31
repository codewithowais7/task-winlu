//! Small safe layer over the registry functions this app needs.

use super::{narrow, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::*;

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: only built around keys opened below.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    pub fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut k = std::ptr::null_mut();
        // SAFETY: the path outlives the call.
        let r = unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &raw mut k) };
        (r == ERROR_SUCCESS).then_some(Self(k))
    }

    pub fn create(root: HKEY, path: &str) -> Result<Self, u32> {
        let mut k = std::ptr::null_mut();
        // SAFETY: the path outlives the call; optional pointers are null.
        let r = unsafe {
            RegCreateKeyExW(
                root,
                wide(path).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                std::ptr::null(),
                &raw mut k,
                std::ptr::null_mut(),
            )
        };
        if r == ERROR_SUCCESS { Ok(Self(k)) } else { Err(r) }
    }

    pub fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        let name = wide(name);
        let mut n = 0;
        // SAFETY: first call asks for the size, second fills a buffer of that size.
        unsafe {
            let q = |p, n| RegQueryValueExW(self.0, name.as_ptr(), std::ptr::null(), std::ptr::null_mut(), p, n);
            if q(std::ptr::null_mut(), &raw mut n) != ERROR_SUCCESS {
                return None;
            }
            let mut b = vec![0u8; n as usize];
            if q(b.as_mut_ptr(), &raw mut n) != ERROR_SUCCESS {
                return None;
            }
            b.truncate(n as usize);
            Some(b)
        }
    }

    pub fn string(&self, name: &str) -> Option<String> {
        Some(text(&self.bytes(name)?))
    }

    pub fn number(&self, name: &str) -> Option<u64> {
        let b = self.bytes(name)?;
        match b.len() {
            4 => Some(u64::from(u32::from_le_bytes(b.try_into().ok()?))),
            8 => Some(u64::from_le_bytes(b.try_into().ok()?)),
            _ => None,
        }
    }

    pub fn set_binary(&self, name: &str, data: &[u8]) -> Result<(), u32> {
        // SAFETY: both buffers outlive the call.
        let r = unsafe { RegSetValueExW(self.0, wide(name).as_ptr(), 0, REG_BINARY, data.as_ptr(), data.len() as u32) };
        if r == ERROR_SUCCESS { Ok(()) } else { Err(r) }
    }

    pub fn set_string(&self, name: &str, text: &str) -> Result<(), u32> {
        let data = wide(text);
        // SAFETY: both buffers outlive the call, and the size counts the bytes with the terminator.
        let r = unsafe { RegSetValueExW(self.0, wide(name).as_ptr(), 0, REG_SZ, data.as_ptr().cast(), size_of_val(&*data) as u32) };
        if r == ERROR_SUCCESS { Ok(()) } else { Err(r) }
    }

    /// It is fine if there is no such value.
    pub fn remove(&self, name: &str) -> Result<(), u32> {
        // SAFETY: the name outlives the call.
        let r = unsafe { RegDeleteValueW(self.0, wide(name).as_ptr()) };
        if matches!(r, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND) { Ok(()) } else { Err(r) }
    }

    /// All string values as `(name, data)`.
    pub fn strings(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut name = vec![0u16; 16384];
        for i in 0.. {
            let mut n = name.len() as u32;
            let mut kind = 0;
            // SAFETY: `n` is the capacity of `name`; no data is requested here.
            let r = unsafe {
                RegEnumValueW(
                    self.0,
                    i,
                    name.as_mut_ptr(),
                    &raw mut n,
                    std::ptr::null(),
                    &raw mut kind,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if r != ERROR_SUCCESS {
                break;
            }
            let key = String::from_utf16_lossy(&name[..n as usize]);
            if matches!(kind, REG_SZ | REG_EXPAND_SZ)
                && let Some(v) = self.string(&key)
            {
                out.push((key, v));
            }
        }
        out
    }

    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut name = [0u16; 256];
        for i in 0.. {
            let mut n = name.len() as u32;
            let null = std::ptr::null_mut();
            // SAFETY: `n` is the capacity of `name`; the other outputs are optional.
            let r = unsafe {
                RegEnumKeyExW(self.0, i, name.as_mut_ptr(), &raw mut n, std::ptr::null(), null, std::ptr::null_mut(), std::ptr::null_mut())
            };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..n as usize]));
        }
        out
    }
}

fn text(b: &[u8]) -> String {
    let w: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    narrow(&w)
}
