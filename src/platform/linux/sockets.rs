//! Per-process TCP throughput without root: the kernel's `sock_diag` netlink interface
//! reports byte counters per socket, and `/proc/<pid>/fd` says who owns each socket.

use super::{list, pids};
use std::collections::{HashMap, HashSet};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

const SOCK_DIAG_BY_FAMILY: u16 = 20;
const INET_DIAG_INFO: u16 = 2;
const MSG: usize = 72; // sizeof(struct inet_diag_msg)
const RESCAN: Duration = Duration::from_secs(3);

pub struct Sockets {
    fd: Option<OwnedFd>,
    totals: HashMap<u32, u64>,
    owners: HashMap<u32, u32>,
    looked_for: HashSet<u32>,
    scanned: Option<Instant>,
    primed: bool,
}

impl Sockets {
    pub fn new() -> Self {
        // SAFETY: plain socket creation; a non-negative result is a descriptor we own.
        let fd = unsafe {
            let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_SOCK_DIAG);
            (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
        };
        if let Some(fd) = &fd {
            let tv = libc::timeval { tv_sec: 0, tv_usec: 200_000 };
            // SAFETY: valid descriptor and a correctly sized option value.
            unsafe {
                libc::setsockopt(
                    fd.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_RCVTIMEO,
                    (&raw const tv).cast(),
                    size_of_val(&tv) as u32,
                );
            }
        }
        Self {
            fd,
            totals: HashMap::new(),
            owners: HashMap::new(),
            looked_for: HashSet::new(),
            scanned: None,
            primed: false,
        }
    }

    /// Bytes moved per PID since the previous call, or `None` if the kernel refuses.
    pub fn poll(&mut self) -> Option<HashMap<u32, u64>> {
        let mut now = HashMap::new();
        let fd = self.fd.as_ref()?.as_raw_fd();
        for family in [libc::AF_INET, libc::AF_INET6] {
            dump(fd, family as u8, &mut now)?;
        }
        if now.keys().any(|i| !self.looked_for.contains(i)) && self.scanned.is_none_or(|t| t.elapsed() > RESCAN) {
            self.scan_owners();
            self.looked_for = now.keys().copied().collect();
        }
        let mut out = HashMap::new();
        for (inode, total) in &now {
            // A socket first seen after start-up moved all its bytes since then.
            let before = self.totals.get(inode).copied().unwrap_or(if self.primed { 0 } else { *total });
            if let Some(pid) = self.owners.get(inode) {
                *out.entry(*pid).or_default() += total.saturating_sub(before);
            } else if !self.looked_for.contains(inode) {
                continue;
            }
        }
        // Sockets without a known owner yet keep their old baseline, so nothing is lost.
        now.retain(|inode, total| {
            if self.looked_for.contains(inode) {
                return true;
            }
            *total = self.totals.get(inode).copied().unwrap_or(if self.primed { 0 } else { *total });
            true
        });
        self.totals = now;
        self.primed = true;
        Some(out)
    }

    fn scan_owners(&mut self) {
        self.scanned = Some(Instant::now());
        self.owners.clear();
        // SAFETY: no arguments, cannot fail.
        let uid = unsafe { libc::geteuid() };
        for pid in pids() {
            let dir = format!("/proc/{pid}");
            if uid != 0 && std::fs::metadata(&dir).map_or(true, |m| m.uid() != uid) {
                continue;
            }
            for fd in list(format!("{dir}/fd")) {
                let Ok(link) = std::fs::read_link(fd) else { continue };
                let inode = link.to_str().and_then(|l| l.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok());
                if let Some(inode) = inode {
                    self.owners.insert(inode, pid);
                }
            }
        }
    }
}

fn dump(fd: i32, family: u8, out: &mut HashMap<u32, u64>) -> Option<()> {
    // struct nlmsghdr (16 bytes) + struct inet_diag_req_v2 (56 bytes)
    let mut req = [0u8; 72];
    req[0..4].copy_from_slice(&72u32.to_ne_bytes());
    req[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    let flags = (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16;
    req[6..8].copy_from_slice(&flags.to_ne_bytes());
    req[16] = family;
    req[17] = libc::IPPROTO_TCP as u8;
    req[18] = 1 << (INET_DIAG_INFO - 1);
    req[20..24].copy_from_slice(&u32::MAX.to_ne_bytes()); // every TCP state
    // SAFETY: the buffer outlives the call and its length is passed along.
    if unsafe { libc::send(fd, req.as_ptr().cast(), req.len(), 0) } != req.len() as isize {
        return None;
    }
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        // SAFETY: as above.
        let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n <= 0 {
            return None;
        }
        let mut rest = &buf[..n as usize];
        while rest.len() >= 16 {
            let len = u32_at(rest, 0)? as usize;
            if len < 16 || len > rest.len() {
                return None;
            }
            match i32::from(u16::from_ne_bytes([rest[4], rest[5]])) {
                libc::NLMSG_DONE => return Some(()),
                libc::NLMSG_ERROR => return None,
                _ => {
                    if let Some((inode, bytes)) = parse_socket(&rest[16..len]) {
                        out.insert(inode, bytes);
                    }
                }
            }
            rest = rest.get(len.next_multiple_of(4)..).unwrap_or_default();
        }
    }
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// `(inode, bytes sent + received)`; loopback traffic is not network traffic.
fn parse_socket(m: &[u8]) -> Option<(u32, u64)> {
    let src = m.get(8..24)?;
    let v6_loopback = src[..15].iter().all(|b| *b == 0) && src[15] == 1;
    let v4_loopback = m[0] == libc::AF_INET as u8 && src[0] == 127;
    let mapped = src[..10].iter().all(|b| *b == 0) && src[10..13] == [0xff, 0xff, 127];
    let inode = u32_at(m, 68)?;
    if inode == 0 || v4_loopback || v6_loopback || mapped {
        return None;
    }
    let mut attrs = m.get(MSG..)?;
    while attrs.len() >= 4 {
        let len = u16::from_ne_bytes([attrs[0], attrs[1]]) as usize;
        if u16::from_ne_bytes([attrs[2], attrs[3]]) == INET_DIAG_INFO {
            // struct tcp_info: tcpi_bytes_acked at 120, tcpi_bytes_received at 128
            let info = attrs.get(4..len)?;
            let num = |o: usize| Some(u64::from_ne_bytes(info.get(o..o + 8)?.try_into().ok()?));
            return Some((inode, num(120)? + num(128)?));
        }
        attrs = attrs.get(len.max(4).next_multiple_of(4)..).unwrap_or_default();
    }
    None
}
