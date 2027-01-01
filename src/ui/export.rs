//! CSV and JSON files in the user's Downloads folder.

use super::format as f;
use super::{State, Toast};
use crate::telemetry::engine::unix_now;
use crate::telemetry::history::Point;
use crate::telemetry::model::{Action, Snapshot};
use std::fmt::Write;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Named {
    pub name: String,
    pub unit: &'static str,
    pub points: Vec<Point>,
}

fn save(stem: &str, ext: &str, text: &str) -> io::Result<PathBuf> {
    let dirs = directories::UserDirs::new().ok_or_else(|| io::Error::other("no home directory"))?;
    let dir = dirs.download_dir().unwrap_or(dirs.home_dir());
    let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let path = dir.join(format!("taskwinlu-{stem}-{}.{ext}", f::stamp(unix_now()).replace([' ', ':'], "-")));
    std::fs::write(&path, text)?;
    Ok(path)
}

pub fn report(st: &mut State, r: io::Result<PathBuf>) {
    match r {
        Ok(p) => st.toasts.push(Toast {
            text: format!("Saved {}", p.file_name().unwrap_or_default().to_string_lossy()),
            error: false,
            born: Instant::now(),
            until: Some(Instant::now() + Duration::from_secs(8)),
            offer: Some(("Show file", Action::OpenLocation(p.to_string_lossy().into_owned()))),
        }),
        Err(e) => st.toast(format!("Export failed: {e}"), true),
    }
}

/// Quotes a CSV field when needed. A leading formula character is defused, because
/// process names and command lines are chosen by whoever wrote the program.
fn field(s: &str) -> String {
    let risky = s.starts_with(['=', '+', '-', '@', '\t', '\r']) && s.parse::<f64>().is_err();
    let s = if risky { format!("'{s}") } else { s.to_owned() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

fn series_csv(series: &[Named]) -> String {
    let mut o = String::from("unix_time,local_time");
    for s in series {
        for stat in ["min", "avg", "max"] {
            let _ = write!(o, ",{}", field(&format!("{} {stat} ({})", s.name, s.unit)));
        }
    }
    o.push('\n');
    let Some(first) = series.first() else { return o };
    for (i, p) in first.points.iter().enumerate() {
        let row: Vec<&Point> = series.iter().filter_map(|s| s.points.get(i)).collect();
        if row.iter().all(|p| p.avg.is_nan()) {
            continue;
        }
        let _ = write!(o, "{},{}", p.t, f::stamp(p.t));
        for v in row.iter().flat_map(|p| [p.min, p.avg, p.max]) {
            if v.is_nan() { o.push(',') } else { _ = write!(o, ",{v}") }
        }
        o.push('\n');
    }
    o
}

pub fn series(panel: &str, window: &str, series: &[Named], csv: bool) -> io::Result<PathBuf> {
    let stem = format!("{panel}-{window}");
    if csv {
        return save(&stem, "csv", &series_csv(series));
    }
    let list: Vec<_> = series
        .iter()
        .map(|s| {
            let points: Vec<_> = s.points.iter().filter(|p| !p.avg.is_nan()).collect();
            serde_json::json!({ "name": s.name, "unit": s.unit, "points": points })
        })
        .collect();
    let doc = serde_json::json!({ "panel": panel, "window": window, "series": list });
    save(&stem, "json", &serde_json::to_string_pretty(&doc)?)
}

fn processes_csv(s: &Snapshot) -> String {
    let mut o = String::from(
        "pid,ppid,name,app,user,state,cpu_percent,private_bytes,resident_bytes,virtual_bytes,read_bytes_per_s,write_bytes_per_s,net_bytes_per_s,threads,priority,started,path,command_line,reads_per_s,writes_per_s,cpu_affinity,handles,commit_bytes\n",
    );
    for p in &s.procs {
        let num = |v: Option<f32>| v.map(|v| v.to_string()).unwrap_or_default();
        let row = [
            p.pid.to_string(),
            p.ppid.to_string(),
            field(&p.name),
            field(p.app.as_deref().unwrap_or_default()),
            field(&p.user),
            p.state.label().into(),
            p.cpu.to_string(),
            p.mem.to_string(),
            p.rss.to_string(),
            p.virt.to_string(),
            num(p.disk_read),
            num(p.disk_write),
            num(p.net),
            p.threads.to_string(),
            p.priority.to_string(),
            f::stamp(p.started),
            field(&p.exe),
            field(&p.cmd),
            num(p.reads),
            num(p.writes),
            field(p.cores.as_deref().unwrap_or_default()),
            p.handles.map(|v| v.to_string()).unwrap_or_default(),
            p.commit.map(|v| v.to_string()).unwrap_or_default(),
        ];
        o.push_str(&row.join(","));
        o.push('\n');
    }
    o
}

pub fn processes(s: &Snapshot, csv: bool) -> io::Result<PathBuf> {
    if csv { save("processes", "csv", &processes_csv(s)) } else { save("snapshot", "json", &serde_json::to_string_pretty(s)?) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_is_safe_and_skips_gaps() {
        assert_eq!(field("a,\"b\""), "\"a,\"\"b\"\"\"");
        assert_eq!(field("=cmd()"), "'=cmd()");
        assert_eq!(field("-5"), "-5");
        let p = |t: f64, v: f32| Point { t, min: v, avg: v, max: v };
        let s = [Named { name: "CPU".into(), unit: "%", points: vec![p(1.0, 5.0), p(2.0, f32::NAN)] }];
        let csv = series_csv(&s);
        assert_eq!(csv.lines().count(), 2);
        assert!(csv.lines().nth(1).unwrap().ends_with(",5,5,5"), "{csv}");
    }
}
