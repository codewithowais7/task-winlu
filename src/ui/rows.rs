//! Turns a snapshot into the visible rows of a process table: grouping, tree,
//! search and sorting. No drawing, so all of it can be tested.

use crate::config::View;
use crate::telemetry::model::{Proc, ProcKind, Str};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Col {
    Name,
    Pid,
    Ppid,
    User,
    Status,
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
    Threads,
    Priority,
    #[cfg(target_os = "linux")]
    Nice,
    Virt,
    Rss,
    #[cfg(target_os = "windows")]
    Commit,
    #[cfg(target_os = "windows")]
    Handles,
    Read,
    Write,
    Reads,
    Writes,
    Cores,
    Started,
    Path,
    Cmd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    Processes(ViewKey),
    ByUser,
}

/// Hashable twin of [`View`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKey {
    Grouped,
    Tree,
    Flat,
}

impl From<View> for ViewKey {
    fn from(v: View) -> Self {
        match v {
            View::Grouped => Self::Grouped,
            View::Tree => Self::Tree,
            View::Flat => Self::Flat,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Section(ProcKind),
    Group(Str),
    /// PID and start stamp.
    Proc(u32, u64),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sums {
    pub cpu: f32,
    pub mem: u64,
    pub disk: Option<f32>,
    pub net: Option<f32>,
    pub gpu: Option<f32>,
    pub threads: u32,
}

impl Sums {
    fn of<'a>(procs: impl IntoIterator<Item = &'a Proc>) -> Self {
        let add = |a: &mut Option<f32>, b: Option<f32>| {
            if let Some(b) = b {
                *a = Some(a.unwrap_or(0.0) + b);
            }
        };
        let mut s = Self::default();
        for p in procs {
            s.cpu += p.cpu;
            s.mem += p.mem;
            s.threads += p.threads;
            add(&mut s.disk, p.disk());
            add(&mut s.net, p.net);
            add(&mut s.gpu, p.gpu);
        }
        s
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub key: Key,
    pub label: Str,
    pub depth: u8,
    /// Index of the process in the snapshot; `None` for headings and groups.
    pub index: Option<usize>,
    /// Every process this row stands for.
    pub members: Vec<usize>,
    pub open: Option<bool>,
    pub sums: Sums,
}

pub struct Request<'a> {
    pub layout: Layout,
    pub query: &'a str,
    pub sort: (Col, bool),
    /// Rows whose open state differs from the default.
    pub flipped: &'a HashSet<Key>,
}

fn key_of(p: &Proc) -> Key {
    Key::Proc(p.pid, p.start)
}

/// Every word must fit: as a [`filter`], or by appearing somewhere, or its letters in order in the name ("ffx" finds Firefox).
pub fn matches(p: &Proc, query: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let name = p.name.to_lowercase();
    let app = p.app.as_deref().unwrap_or_default().to_lowercase();
    let rest = format!("{} {} {}", p.pid, p.user, p.cmd).to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| {
        if let Some(fits) = filter(p, w) {
            return fits;
        }
        name.contains(w) || app.contains(w) || rest.contains(w) || w.len() > 2 && (in_order(w, &name) || in_order(w, &app))
    })
}

/// What a word such as `cpu>5`, `mem<200` (in MB), `user:sam` or `status:suspended` says about a
/// process. `None` for a word to look for.
fn filter(p: &Proc, word: &str) -> Option<bool> {
    let at = word.find(['>', '<', ':'])?;
    let (what, want) = (&word[..at], &word[at + 1..]);
    if word[at..].starts_with(':') {
        let text = match what {
            "user" => p.user.to_lowercase(),
            "status" => p.state.label().to_lowercase(),
            _ => return None,
        };
        return Some(text.contains(want));
    }
    let have = match what {
        "cpu" => p.cpu,
        "mem" => p.mem as f32 / (1 << 20) as f32,
        "gpu" => p.gpu.unwrap_or(0.0),
        "priority" => p.priority as f32,
        _ => return None,
    };
    // Somebody who has only written `cpu>` so far sees everything.
    let Ok(want) = want.parse::<f32>() else { return Some(true) };
    Some(if word[at..].starts_with('>') { have > want } else { have < want })
}

fn in_order(needle: &str, hay: &str) -> bool {
    let mut h = hay.chars();
    needle.chars().all(|n| h.any(|c| c == n))
}

fn compare(col: Col, a: (&Row, Option<&Proc>), b: (&Row, Option<&Proc>)) -> Ordering {
    let num = |x: Option<f32>, y: Option<f32>| x.unwrap_or(-1.0).total_cmp(&y.unwrap_or(-1.0));
    let field = |f: &dyn Fn(&Proc) -> i64| a.1.map(f).cmp(&b.1.map(f));
    let part = |f: &dyn Fn(&Proc) -> Option<f32>| num(a.1.and_then(f), b.1.and_then(f));
    let text = |f: &dyn Fn(&Proc) -> Str| a.1.map(f).cmp(&b.1.map(f));
    let (s, t) = (&a.0.sums, &b.0.sums);
    match col {
        Col::Name => a.0.label.to_lowercase().cmp(&b.0.label.to_lowercase()),
        Col::Cpu => s.cpu.total_cmp(&t.cpu),
        Col::Mem => s.mem.cmp(&t.mem),
        Col::Disk => num(s.disk, t.disk),
        Col::Net => num(s.net, t.net),
        Col::Gpu => num(s.gpu, t.gpu),
        Col::Threads => s.threads.cmp(&t.threads),
        Col::Pid => field(&|p| p.pid.into()),
        Col::Ppid => field(&|p| p.ppid.into()),
        Col::Status => field(&|p| p.state as i64),
        Col::Priority => field(&|p| p.priority.into()),
        #[cfg(target_os = "linux")]
        Col::Nice => field(&|p| p.nice.unwrap_or(0).into()),
        Col::Virt => field(&|p| p.virt as i64),
        Col::Rss => field(&|p| p.rss as i64),
        #[cfg(target_os = "windows")]
        Col::Commit => field(&|p| p.commit.unwrap_or(0) as i64),
        #[cfg(target_os = "windows")]
        Col::Handles => field(&|p| p.handles.unwrap_or(0).into()),
        Col::Read => part(&|p| p.disk_read),
        Col::Write => part(&|p| p.disk_write),
        Col::Reads => part(&|p| p.reads),
        Col::Writes => part(&|p| p.writes),
        Col::Cores => text(&|p| p.cores.clone().unwrap_or_default()),
        Col::Started => field(&|p| (p.started * 100.0) as i64),
        Col::User => text(&|p| p.user.clone()),
        Col::Path => text(&|p| p.exe.clone()),
        Col::Cmd => text(&|p| p.cmd.clone()),
    }
}

pub fn build(procs: &[Proc], r: &Request) -> Vec<Row> {
    let hits: Vec<usize> = (0..procs.len()).filter(|i| matches(&procs[*i], r.query)).collect();
    let single = |i: usize, depth: u8| Row {
        key: key_of(&procs[i]),
        label: procs[i].name.clone(),
        depth,
        index: Some(i),
        members: vec![i],
        open: None,
        sums: Sums::of([&procs[i]]),
    };
    let sort = |rows: &mut Vec<Row>| {
        rows.sort_by(|a, b| {
            let get = |r: &Row| r.index.or(r.members.first().copied()).map(|i| &procs[i]);
            let o = compare(r.sort.0, (a, get(a)), (b, get(b)));
            // PIDs break ties, so equal rows never swap places between refreshes.
            if r.sort.1 { o.reverse() } else { o }.then_with(|| a.members.first().cmp(&b.members.first()))
        });
    };
    let searching = !r.query.trim().is_empty();
    let is_open = |key: &Key, default: bool| (default || searching) != r.flipped.contains(key);

    // Rows for `name -> members`, each followed by its members when open.
    let grouped = |groups: HashMap<Str, Vec<usize>>, out: &mut Vec<Row>, keep_single: bool| {
        let mut heads: Vec<Row> = groups
            .into_iter()
            .map(|(name, members)| {
                if members.len() == 1 && !keep_single {
                    return Row { label: name, ..single(members[0], 1) };
                }
                let key = Key::Group(name.clone());
                let open = Some(is_open(&key, false));
                let sums = Sums::of(members.iter().map(|i| &procs[*i]));
                Row { key, label: name, depth: u8::from(!keep_single), index: None, members, open, sums }
            })
            .collect();
        sort(&mut heads);
        for h in heads {
            let (open, members, depth) = (h.open, h.members.clone(), h.depth);
            out.push(h);
            if open == Some(true) {
                let mut kids: Vec<Row> = members.into_iter().map(|i| single(i, depth + 1)).collect();
                sort(&mut kids);
                out.append(&mut kids);
            }
        }
    };

    let mut out = Vec::new();
    match r.layout {
        Layout::Processes(ViewKey::Flat) => {
            out = hits.into_iter().map(|i| single(i, 0)).collect();
            sort(&mut out);
        }
        Layout::ByUser => {
            let mut users: HashMap<Str, Vec<usize>> = HashMap::new();
            for i in hits {
                users.entry(procs[i].user.clone()).or_default().push(i);
            }
            let at = out.len();
            grouped(users, &mut out, true);
            // Windows does not tell a standard user who runs the processes of other accounts.
            out[at..].iter_mut().filter(|r| r.label.is_empty()).for_each(|r| r.label = "System and other users".into());
        }
        Layout::Processes(ViewKey::Grouped) => {
            for kind in [ProcKind::App, ProcKind::Background, ProcKind::System] {
                let mut groups: HashMap<Str, Vec<usize>> = HashMap::new();
                let members: Vec<usize> = hits.iter().copied().filter(|i| procs[*i].kind == kind).collect();
                for &i in &members {
                    groups.entry(procs[i].app.clone().unwrap_or_else(|| procs[i].name.clone())).or_default().push(i);
                }
                if members.is_empty() {
                    continue;
                }
                let key = Key::Section(kind);
                let title = match kind {
                    ProcKind::App => "Apps",
                    ProcKind::Background => "Background processes",
                    ProcKind::System => "System processes",
                };
                let open = is_open(&key, true);
                let label = format!("{title} ({})", groups.len()).into();
                let sums = Sums::of(members.iter().map(|i| &procs[*i]));
                out.push(Row { key, label, depth: 0, index: None, members, open: Some(open), sums });
                if open {
                    grouped(groups, &mut out, false);
                }
            }
        }
        Layout::Processes(ViewKey::Tree) => tree(procs, &hits, &single, &sort, &is_open, &mut out),
    }
    out
}

fn tree(
    procs: &[Proc],
    hits: &[usize],
    single: &impl Fn(usize, u8) -> Row,
    sort: &impl Fn(&mut Vec<Row>),
    is_open: &impl Fn(&Key, bool) -> bool,
    out: &mut Vec<Row>,
) {
    let by_pid: HashMap<u32, usize> = procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    // A parent must be older than its child; otherwise the parent PID was recycled.
    let parent = |i: usize| {
        let up = *by_pid.get(&procs[i].ppid)?;
        (up != i && procs[up].start <= procs[i].start).then_some(up)
    };
    let mut shown: HashSet<usize> = HashSet::new();
    for &h in hits {
        let mut cur = Some(h);
        while let Some(i) = cur.filter(|i| shown.insert(*i)) {
            cur = parent(i);
        }
    }
    let mut children: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for &i in &shown {
        children.entry(parent(i)).or_default().push(i);
    }
    let subtree = |root: usize| {
        let mut all = vec![root];
        let mut at = 0;
        while at < all.len() {
            all.extend(children.get(&Some(all[at])).into_iter().flatten().filter(|c| **c != root));
            at += 1;
            if all.len() > procs.len() {
                break;
            }
        }
        all
    };
    let level = |under: Option<usize>, depth: u8| {
        let mut rows: Vec<Row> = children
            .get(&under)
            .into_iter()
            .flatten()
            .map(|&i| {
                let mut row = single(i, depth);
                if children.contains_key(&Some(i)) {
                    let open = is_open(&row.key, true);
                    row.open = Some(open);
                    if !open {
                        // A closed branch answers for everything inside it.
                        let all = subtree(i);
                        row.sums = Sums::of(all.iter().map(|i| &procs[*i]));
                    }
                }
                row
            })
            .collect();
        sort(&mut rows);
        rows.reverse(); // popped from the back below
        rows
    };
    let mut stack = level(None, 0);
    while let Some(row) = stack.pop() {
        if row.open == Some(true) {
            stack.extend(level(row.index, row.depth.saturating_add(1)));
        }
        out.push(row);
    }
}

/// The members of `row` whose parent is not a member too: ending those ends the app.
pub fn roots(procs: &[Proc], members: &[usize]) -> Vec<usize> {
    let pids: HashSet<u32> = members.iter().map(|i| procs[*i].pid).collect();
    members.iter().copied().filter(|i| !pids.contains(&procs[*i].ppid) || procs[*i].ppid == procs[*i].pid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::model::ProcState;

    fn p(pid: u32, ppid: u32, name: &str, app: Option<&str>, kind: ProcKind, cpu: f32) -> Proc {
        Proc {
            pid,
            ppid,
            start: u64::from(pid),
            started: 0.0,
            name: name.into(),
            app: app.map(Into::into),
            kind,
            exe: "".into(),
            icon: "".into(),
            cmd: format!("/usr/bin/{name} --flag").into(),
            user: if kind == ProcKind::System { "root" } else { "sam" }.into(),
            state: ProcState::Running,
            cpu,
            mem: 1 << 20,
            rss: 0,
            virt: 0,
            disk_read: (pid != 1).then_some(1.0),
            disk_write: None,
            reads: None,
            writes: None,
            net: None,
            gpu: None,
            threads: 2,
            priority: 20,
            nice: Some(0),
            cores: None,
            handles: None,
            commit: None,
        }
    }

    fn sample() -> Vec<Proc> {
        use ProcKind::*;
        vec![
            p(1, 0, "init", None, System, 0.0),
            p(10, 1, "firefox", Some("Firefox"), App, 5.0),
            p(11, 10, "Web Content", Some("Firefox"), App, 9.0),
            p(12, 10, "Web Content", Some("Firefox"), App, 1.0),
            p(20, 1, "agent", None, Background, 2.0),
            p(5, 11, "recycled", None, Background, 0.0),
        ]
    }

    fn names(layout: Layout, query: &str, flipped: &[Key]) -> Vec<String> {
        let flipped = flipped.iter().cloned().collect();
        let r = Request { layout, query, sort: (Col::Cpu, true), flipped: &flipped };
        build(&sample(), &r).iter().map(|r| format!("{}{}", ">".repeat(r.depth.into()), r.label)).collect()
    }

    const GROUPED: Layout = Layout::Processes(ViewKey::Grouped);
    const TREE: Layout = Layout::Processes(ViewKey::Tree);

    #[test]
    fn groups_apps_and_opens_on_request() {
        let closed = names(GROUPED, "", &[]);
        assert_eq!(closed[..2], ["Apps (1)", ">Firefox"]);
        assert_eq!(closed[2..5], ["Background processes (2)", ">agent", ">recycled"]);
        let open = names(GROUPED, "", &[Key::Group("Firefox".into())]);
        assert_eq!(open[1..5], [">Firefox", ">>Web Content", ">>firefox", ">>Web Content"]);
        let shut = names(GROUPED, "", &[Key::Section(ProcKind::App)]);
        assert_eq!(shut[..2], ["Apps (1)", "Background processes (2)"]);
    }

    #[test]
    fn tree_nests_and_ignores_recycled_parents() {
        let t = names(TREE, "", &[]);
        assert_eq!(t, ["init", ">firefox", ">>Web Content", ">>Web Content", ">agent", "recycled"]);
        let shut = HashSet::from([Key::Proc(10, 10)]);
        let r = Request { layout: TREE, query: "", sort: (Col::Cpu, true), flipped: &shut };
        let rows = build(&sample(), &r);
        let fx = rows.iter().find(|r| &*r.label == "firefox").unwrap();
        assert_eq!((fx.sums.cpu, fx.members.len()), (15.0, 1), "a closed row sums, but acts on itself only");
    }

    #[test]
    fn search_is_fuzzy_and_keeps_ancestors() {
        assert_eq!(names(TREE, "agent", &[]), ["init", ">agent"]);
        assert_eq!(names(Layout::Processes(ViewKey::Flat), "ffx", &[]).len(), 3);
        assert_eq!(names(Layout::Processes(ViewKey::Flat), "firefox 12", &[]), ["Web Content"]);
        assert_eq!(names(Layout::Processes(ViewKey::Flat), "root", &[]), ["init"]);
        assert!(names(GROUPED, "nothing-like-this", &[]).is_empty());
    }

    #[test]
    fn a_search_can_ask_for_numbers_users_and_states() {
        let flat = |query: &str| names(Layout::Processes(ViewKey::Flat), query, &[]);
        assert_eq!(flat("cpu>4"), ["Web Content", "firefox"]);
        assert_eq!(flat("cpu>0.5 cpu<3 user:sam"), ["agent", "Web Content"]);
        assert_eq!(flat("user:root"), ["init"]);
        assert!(flat("status:suspended").is_empty() && flat("mem>1").is_empty());
        assert_eq!((flat("cpu>").len(), flat("mem<2").len()), (6, 6));
        assert!(flat("c:").is_empty(), "other words are only looked for");
    }

    #[test]
    fn users_are_summed_and_missing_values_stay_missing() {
        let none = HashSet::new();
        let r = Request { layout: Layout::ByUser, query: "", sort: (Col::Cpu, true), flipped: &none };
        let rows = build(&sample(), &r);
        assert_eq!(rows.iter().map(|r| &*r.label).collect::<Vec<_>>(), ["sam", "root"]);
        assert_eq!((rows[0].sums.cpu, rows[0].sums.disk, rows[1].sums.disk), (17.0, Some(5.0), None));
        let mut unknown = sample();
        unknown.iter_mut().filter(|p| &*p.user == "root").for_each(|p| p.user = "".into());
        assert_eq!(build(&unknown, &r).iter().map(|r| &*r.label).collect::<Vec<_>>(), ["sam", "System and other users"]);
    }

    #[test]
    fn ending_a_group_targets_its_root() {
        assert_eq!(roots(&sample(), &[1, 2, 3]), [1]);
    }
}
