//! Names for SMBIOS memory device codes, shared by both platforms.

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Default, PartialEq)]
pub struct Memory {
    pub speed: Option<u32>,
    pub form: Option<String>,
    pub kind: Option<String>,
    pub used: u32,
    pub slots: u32,
}

/// Walks a raw SMBIOS structure table and summarises its type 17 (memory device) entries.
#[cfg(any(target_os = "windows", test))]
pub fn memory(table: &[u8]) -> Memory {
    let mut m = Memory::default();
    let mut rest = table;
    while rest.len() >= 4 {
        let len = rest[1] as usize;
        if len < 4 || len > rest.len() {
            break;
        }
        let (s, strings) = rest.split_at(len);
        if s[0] == 17 && len >= 0x15 {
            let word = |o: usize| s.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            m.slots += 1;
            if word(0x0C) != 0 {
                m.used += 1;
                let speed = [word(0x20), word(0x15)].into_iter().find(|v| *v != 0 && *v != 0xFFFF);
                m.speed = m.speed.or(speed.map(u32::from));
                m.form = m.form.take().or_else(|| form(s[0x0E]).map(Into::into));
                m.kind = m.kind.take().or_else(|| kind(s[0x12]).map(Into::into));
            }
        }
        // The string area ends with a double NUL.
        let Some(end) = strings.windows(2).position(|w| w == [0, 0]) else { break };
        rest = &strings[end + 2..];
        if s[0] == 127 {
            break;
        }
    }
    m
}

#[cfg(any(target_os = "windows", test))]
fn form(code: u8) -> Option<&'static str> {
    Some(match code {
        0x05 => "Chip",
        0x09 => "DIMM",
        0x0B => "Row of chips",
        0x0D => "SODIMM",
        0x0F => "FB-DIMM",
        0x10 => "Die",
        _ => return None,
    })
}

#[cfg(any(target_os = "windows", test))]
fn kind(code: u8) -> Option<&'static str> {
    Some(match code {
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_memory_devices() {
        let mut dev = vec![0u8; 0x22];
        dev[0] = 17;
        dev[1] = 0x22;
        dev[0x0C..0x0E].copy_from_slice(&8192u16.to_le_bytes());
        dev[0x0E] = 0x0D;
        dev[0x12] = 0x22;
        dev[0x15..0x17].copy_from_slice(&5600u16.to_le_bytes());
        dev[0x20..0x22].copy_from_slice(&5200u16.to_le_bytes());
        let mut empty = dev.clone();
        empty[0x0C..0x0E].fill(0);
        let mut t = dev;
        t.extend(b"DIMM0\0\0");
        t.extend(empty);
        t.extend([0, 0, 127, 4, 0, 0, 0, 0]);
        let m = super::memory(&t);
        assert_eq!((m.speed, m.used, m.slots), (Some(5200), 1, 2));
        assert_eq!((m.form.as_deref(), m.kind.as_deref()), (Some("SODIMM"), Some("DDR5")));
        assert_eq!(super::memory(&t[..10]).slots, 0);
    }
}
