//! Compact binary file for the history, so graphs survive restarts.

use super::history::{Culprits, History, Series, Slot, Store, TIERS, Unit};
use super::model::Str;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"TDHIST01";

pub fn path() -> Option<PathBuf> {
    Some(directories::ProjectDirs::from("", "", "Task Winlu")?.data_local_dir().join("history.bin"))
}

pub fn encode(h: &History) -> Vec<u8> {
    let mut o = Vec::with_capacity(h.bytes() + 4096);
    o.extend(MAGIC);
    put32(&mut o, h.series.len());
    for (key, s) in &h.series {
        put_str(&mut o, key);
        o.push(u8::from(matches!(s.tiers[0].store, Store::Value(_))));
        for t in &s.tiers {
            o.extend(t.head.map_or(0, |h| h + 1).to_le_bytes());
            match &t.store {
                Store::Percent(d) => d.iter().flatten().for_each(|v| o.extend(v.to_le_bytes())),
                Store::Value(d) => d.iter().flatten().for_each(|v| o.extend(v.to_le_bytes())),
            }
        }
    }
    put32(&mut o, h.culprits.names.len());
    for n in &h.culprits.names {
        put_str(&mut o, n);
    }
    let used = h.culprits.slots.iter().filter(|s| s.bucket != 0);
    put32(&mut o, used.clone().count());
    for s in used {
        o.extend(s.bucket.to_le_bytes());
        for (n, v) in s.top.iter().flatten() {
            o.extend(n.to_le_bytes());
            o.extend(v.to_le_bytes());
        }
    }
    o
}

pub fn decode(bytes: &[u8]) -> Option<History> {
    let mut r = bytes;
    if &take::<8>(&mut r)? != MAGIC {
        return None;
    }
    let mut h = History::default();
    for _ in 0..get32(&mut r)?.min(512) {
        let key = get_str(&mut r)?;
        let unit = if take::<1>(&mut r)?[0] == 0 { Unit::Percent } else { Unit::Value };
        let mut s = Series::new(unit);
        for (t, (_, n)) in s.tiers.iter_mut().zip(TIERS) {
            t.head = u64::from_le_bytes(take(&mut r)?).checked_sub(1);
            match &mut t.store {
                Store::Percent(d) => {
                    for v in d[..n].iter_mut().flatten() {
                        *v = u16::from_le_bytes(take(&mut r)?);
                    }
                }
                Store::Value(d) => {
                    for v in d[..n].iter_mut().flatten() {
                        *v = f32::from_le_bytes(take(&mut r)?);
                    }
                }
            }
        }
        h.series.insert(key.as_str().into(), s);
    }
    let names = (0..get32(&mut r)?).map(|_| get_str(&mut r).map(Str::from)).collect::<Option<Vec<_>>>()?;
    let mut slots = std::mem::take(&mut h.culprits.slots);
    for _ in 0..get32(&mut r)? {
        let mut s = Slot { bucket: u32::from_le_bytes(take(&mut r)?), ..Slot::default() };
        for e in s.top.iter_mut().flatten() {
            *e = (u16::from_le_bytes(take(&mut r)?), u16::from_le_bytes(take(&mut r)?));
        }
        let i = s.bucket as usize % slots.len();
        slots[i] = s;
    }
    h.culprits = Culprits::default();
    h.culprits.restore(names, slots);
    Some(h)
}

/// Write to a sibling file first, so a crash cannot leave a torn history.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Each copy of Task Winlu has its own, such as one that runs as administrator.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, path)
}

pub fn load(path: &Path) -> Option<History> {
    decode(&std::fs::read(path).ok()?)
}

fn put32(o: &mut Vec<u8>, v: usize) {
    o.extend((v as u32).to_le_bytes());
}
fn put_str(o: &mut Vec<u8>, s: &str) {
    put32(o, s.len());
    o.extend(s.as_bytes());
}
fn take<const N: usize>(r: &mut &[u8]) -> Option<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b).ok()?;
    Some(b)
}
fn get32(r: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take(r)?) as usize)
}
fn get_str(r: &mut &[u8]) -> Option<String> {
    let n = get32(r)?;
    let (s, rest) = r.split_at_checked(n)?;
    *r = rest;
    String::from_utf8(s.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::history::Window;

    #[test]
    fn history_round_trips_and_rejects_damage() {
        let mut h = History::default();
        for i in 0..400 {
            let t = 1_800_000_000.0 + f64::from(i);
            h.push("cpu", Unit::Percent, t, 1.0, 12.5);
            h.push("net/x/rx", Unit::Value, t, 1.0, 1e9);
        }
        let bytes = encode(&h);
        let back = decode(&bytes).unwrap();
        let now = 1_800_000_399.0;
        for k in ["cpu", "net/x/rx"] {
            let (a, b) = (h.window(k, Window::H1, now), back.window(k, Window::H1, now));
            assert_eq!(format!("{a:?}"), format!("{b:?}"));
        }
        assert!(decode(&bytes[..bytes.len() / 2]).is_none());
        assert!(decode(b"garbage").is_none());
    }
}
