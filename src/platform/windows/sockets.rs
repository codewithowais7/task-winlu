//! Per-process TCP throughput. Windows only lets administrators read these counters.

use std::collections::HashMap;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

type Row = Vec<u32>;

#[derive(Default)]
pub struct Sockets {
    totals: HashMap<Row, u64>,
}

impl Sockets {
    /// Bytes moved per PID since the previous call.
    pub fn poll(&mut self) -> HashMap<u32, u64> {
        let mut now = HashMap::new();
        let mut out: HashMap<u32, u64> = HashMap::new();
        for (row, pid, v6) in connections() {
            let Some(total) = traffic(&row, v6) else { continue };
            // Counting starts when Task Winlu first sees the connection.
            let before = self.totals.get(&row).copied().unwrap_or(total);
            *out.entry(pid).or_default() += total.saturating_sub(before);
            now.insert(row, total);
        }
        self.totals = now;
        out
    }
}

fn table(family: u16) -> Vec<u32> {
    let mut size = 0;
    // SAFETY: the first call reports the size, the second fills a buffer of that size.
    unsafe {
        let get = |p, n| GetExtendedTcpTable(p, n, 0, u32::from(family), TCP_TABLE_OWNER_PID_CONNECTIONS, 0);
        get(std::ptr::null_mut(), &raw mut size);
        let mut buf = vec![0u32; size as usize / 4 + 256];
        size = (buf.len() * 4) as u32;
        if get(buf.as_mut_ptr().cast(), &raw mut size) == 0 { buf } else { Vec::new() }
    }
}

/// Connections as `(MIB_TCPROW or MIB_TCP6ROW words, pid, is v6)`, without loopback.
fn connections() -> Vec<(Row, u32, bool)> {
    let mut out = Vec::new();
    let v4 = table(AF_INET);
    let rows = |t: &[u32], w: usize| t.first().map_or(0, |n| (*n as usize).min((t.len() - 1) / w));
    for r in v4.get(1..).unwrap_or_default().as_chunks::<6>().0.iter().take(rows(&v4, 6)) {
        if r[1] & 0xFF != 127 {
            out.push((r[..5].to_vec(), r[5], false));
        }
    }
    let v6 = table(AF_INET6);
    for r in v6.get(1..).unwrap_or_default().as_chunks::<14>().0.iter().take(rows(&v6, 14)) {
        // owner row: local[4] scope port remote[4] scope port state pid; plain row: state first
        if r[..3] != [0; 3] {
            let mut row = vec![r[12]];
            row.extend(&r[..12]);
            out.push((row, r[13], true));
        }
    }
    out
}

fn traffic(row: &Row, v6: bool) -> Option<u64> {
    let rw = TCP_ESTATS_DATA_RW_v0 { EnableCollection: true };
    let mut rod = TCP_ESTATS_DATA_ROD_v0::default();
    let none = std::ptr::null_mut::<u8>();
    let rod_ptr = (&raw mut rod).cast::<u8>();
    let rod_size = size_of_val(&rod) as u32;
    let kind = TcpConnectionEstatsData;
    // SAFETY: `row` has exactly the layout of the matching MIB row type, and the output
    // struct and its size match the requested statistics.
    let r = unsafe {
        if v6 {
            let p = row.as_ptr().cast::<MIB_TCP6ROW>();
            SetPerTcp6ConnectionEStats(p, kind, (&raw const rw).cast(), 0, 1, 0);
            GetPerTcp6ConnectionEStats(p, kind, none, 0, 0, none, 0, 0, rod_ptr, 0, rod_size)
        } else {
            let p = row.as_ptr().cast::<MIB_TCPROW_LH>();
            SetPerTcpConnectionEStats(p, kind, (&raw const rw).cast(), 0, 1, 0);
            GetPerTcpConnectionEStats(p, kind, none, 0, 0, none, 0, 0, rod_ptr, 0, rod_size)
        }
    };
    (r == 0).then_some(rod.DataBytesIn + rod.DataBytesOut)
}
