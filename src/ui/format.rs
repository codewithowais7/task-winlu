//! Numbers as people read them.

pub const NONE: &str = "\u{2013}";

pub fn bytes(v: u64) -> String {
    scaled(v as f64, &["B", "KB", "MB", "GB", "TB", "PB"])
}

fn scaled(mut v: f64, units: &[&str]) -> String {
    let mut i = 0;
    while v >= 999.5 && i + 1 < units.len() {
        v /= 1024.0;
        i += 1;
    }
    let digits = usize::from(i > 0 && v < 99.95);
    format!("{v:.digits$} {}", units[i])
}

/// One digit after the point, and a plain "0" for nothing.
fn tenths(v: f64) -> String {
    let t = (v.max(0.0) * 10.0).round() as u64;
    if t == 0 { "0".into() } else { format!("{}.{}", count(t / 10), t % 10) }
}

// The columns of a table keep to one unit, so that the rows can be compared at a glance.

pub fn table_bytes(v: u64) -> String {
    tenths(v as f64 / 1_048_576.0) + " MB"
}

pub fn table_rate(v: f32) -> String {
    speed(f64::from(v) / 1_048_576.0) + " MB/s"
}

pub fn table_bits(v: f32) -> String {
    speed(f64::from(v) * 8.0 / 1e6) + " Mbps"
}

/// Beyond a thousand nobody misses the tenths, and the column is narrow.
fn speed(v: f64) -> String {
    if v < 999.95 { tenths(v) } else { count(v.round() as u64) }
}

pub fn table_pct(v: f32) -> String {
    tenths(v.into()) + "%"
}

/// Bytes per second.
pub fn rate(v: f32) -> String {
    if v < 1.0 { "0 KB/s".into() } else { format!("{}/s", bytes(v.max(1024.0 * 0.1) as u64)) }
}

/// Bytes per second as network speed.
pub fn bits(v: f32) -> String {
    both_bits(v, v).1
}

/// Two network speeds. The unit fits the faster one and stands only after the second.
pub fn both_bits(a: f32, b: f32) -> (String, String) {
    let kilo = |v: f32| f64::from(v) * 8.0 / 1000.0;
    let (mut by, mut i) = (1.0, 0);
    let units = ["Kbps", "Mbps", "Gbps"];
    while kilo(a.max(b)) / by >= 999.5 && i + 1 < units.len() {
        by *= 1000.0;
        i += 1;
    }
    let number = |v: f32| {
        let v = kilo(v) / by;
        let digits = usize::from(v < 99.95 && v > 0.0);
        format!("{v:.digits$}")
    };
    (number(a), format!("{} {}", number(b), units[i]))
}

pub fn pct(v: f32) -> String {
    format!("{v:.1}%")
}

pub fn opt<T>(v: Option<T>, f: impl Fn(T) -> String) -> String {
    v.map_or_else(|| NONE.into(), f)
}

pub fn ghz(mhz: f32) -> String {
    format!("{:.2} GHz", mhz / 1000.0)
}

pub fn duration(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 { format!("{d}d {h:02}:{m:02}:{:02}", s % 60) } else { format!("{h}:{m:02}:{:02}", s % 60) }
}

pub fn count(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Local wall-clock time.
pub fn clock(unix: f64) -> String {
    let (_, _, _, h, m, s) = local(unix);
    format!("{h:02}:{m:02}:{s:02}")
}

pub fn stamp(unix: f64) -> String {
    let (y, mo, d, h, m, s) = local(unix);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}")
}

/// A moment in the past in few letters: only the time today, and the day without the year otherwise.
pub fn moment(unix: f64, now: f64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, mo, d, h, m, s) = local(unix);
    let today = local(now);
    if (y, mo, d) == (today.0, today.1, today.2) {
        return format!("{h:02}:{m:02}:{s:02}");
    }
    let month = MONTHS[(mo - 1).clamp(0, 11) as usize];
    // On the first days of a year, the last ones of the old year are still near.
    if (0.0..300.0 * 86400.0).contains(&(now - unix)) { format!("{d} {month}, {h:02}:{m:02}") } else { format!("{d} {month} {y}") }
}

/// `a` of `b`, in two parts. The first is the number that matters. The unit stands only once when
/// both have the same.
pub fn part_of(a: &str, b: &str) -> (String, String) {
    let unit = |s: &str| s.rsplit_once(' ').map(|(v, u)| (v.to_owned(), u.to_owned()));
    let first = match (unit(a), unit(b)) {
        (Some((v, x)), Some((_, y))) if x == y => v,
        _ => a.to_owned(),
    };
    (first, format!(" / {b}"))
}

/// Seconds from UTC to local time, within one day.
pub fn utc_offset(unix: f64) -> f64 {
    let (_, _, _, h, m, s) = local(unix);
    (f64::from(h * 3600 + m * 60 + s) - unix.floor().rem_euclid(86400.0)).rem_euclid(86400.0)
}

#[cfg(target_os = "linux")]
fn local(unix: f64) -> (i32, i32, i32, i32, i32, i32) {
    // SAFETY: both pointers are to live locals; localtime_r is thread-safe.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(unix as libc::time_t), &raw mut t);
        t
    };
    (t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
}

#[cfg(target_os = "windows")]
fn local(unix: f64) -> (i32, i32, i32, i32, i32, i32) {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows_sys::Win32::System::Time::FileTimeToSystemTime;
    let v = (unix * 1e7) as u64 + 116_444_736_000_000_000;
    let ft = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
    let (mut l, mut t) = (FILETIME::default(), SYSTEMTIME::default());
    // SAFETY: all pointers are to live locals.
    unsafe {
        FileTimeToLocalFileTime(&raw const ft, &raw mut l);
        FileTimeToSystemTime(&raw const l, &raw mut t);
    }
    let i = i32::from;
    (t.wYear.into(), t.wMonth.into(), t.wDay.into(), i(t.wHour as i16), i(t.wMinute as i16), i(t.wSecond as i16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_keeps_to_one_unit() {
        assert_eq!([0, 40 << 10, 528 << 10, 4_584_243_200].map(table_bytes), ["0 MB", "0 MB", "0.5 MB", "4,371.9 MB"]);
        assert_eq!([0.0, 30e3, 12.0 * 1_048_576.0].map(table_rate), ["0 MB/s", "0 MB/s", "12.0 MB/s"]);
        assert_eq!([0.0, 12_500.0, 125e6].map(table_bits), ["0 Mbps", "0.1 Mbps", "1,000 Mbps"]);
        assert_eq!([0.0, 0.04, 21.34, 100.0].map(table_pct), ["0%", "0%", "21.3%", "100.0%"]);
    }

    #[test]
    fn a_moment_says_only_what_is_not_obvious() {
        let (_, _, _, h, m, s) = local(1_790_000_000.0);
        // Noon of a day, in whatever time zone this runs.
        let noon = 1_790_000_000.0 - f64::from(h * 3600 + m * 60 + s) + 43200.0;
        let (y, mo, d, ..) = local(noon);
        assert_eq!(moment(noon - 3723.0, noon), "10:57:57");
        let short = moment(noon - 86400.0 * 3.0, noon);
        let (_, _, before, ..) = local(noon - 86400.0 * 3.0);
        assert!(short.starts_with(&format!("{before} ")) && short.ends_with(", 12:00"), "{short}");
        let long_ago = moment(noon - 86400.0 * 400.0, noon);
        assert!(long_ago.ends_with(&format!(" {}", y - 1)) || long_ago.ends_with(&format!(" {}", y - 2)), "{long_ago}, now is {y}-{mo}-{d}");
        assert!(short.len() < 14 && long_ago.len() < 14);
    }

    #[test]
    fn a_unit_that_both_numbers_share_stands_only_once() {
        let split = |a: &str, b: &str| part_of(a, b);
        assert_eq!(split("37.2 GB", "11.4 GB"), ("37.2".into(), " / 11.4 GB".into()));
        assert_eq!(split("392 KB", "4.0 GB"), ("392 KB".into(), " / 4.0 GB".into()));
        assert_eq!(split(NONE, "8.0 GB"), (NONE.into(), " / 8.0 GB".into()));
    }

    #[test]
    fn units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1000), "1.0 KB");
        assert_eq!(bytes(16 << 30), "16.0 GB");
        assert_eq!(bytes(500 << 20), "500 MB");
        assert_eq!(bits(125_000.0), "1.0 Mbps");
        assert_eq!(bits(0.0), "0 Kbps");
        assert_eq!(rate(0.0), "0 KB/s");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(count(123), "123");
        assert_eq!(duration(90_061.0), "1d 01:01:01");
        assert_eq!(opt(None::<f32>, pct), NONE);
    }
}
