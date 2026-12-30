//! Desktop entries and mapping a process to its application through its cgroup.

use super::{file_name, list, read};
use crate::telemetry::model::Str;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Keys of the `[Desktop Entry]` group.
pub fn parse_entry(text: &str) -> HashMap<&str, &str> {
    text.lines()
        .map(str::trim)
        .skip_while(|l| *l != "[Desktop Entry]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect()
}

#[derive(Clone)]
pub struct App {
    pub name: Str,
    pub icon: Str,
}

/// By application id, in lowercase.
pub struct Apps(HashMap<String, App>);

impl Apps {
    pub fn load() -> Self {
        let mut dirs: Vec<PathBuf> =
            ["/usr/share", "/usr/local/share", "/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"]
                .iter()
                .map(|d| PathBuf::from(d).join("applications"))
                .collect();
        if let Some(b) = directories::BaseDirs::new() {
            dirs.push(b.data_dir().join("applications"));
            dirs.push(b.data_dir().join("flatpak/exports/share/applications"));
        }
        let mut map = HashMap::new();
        for path in dirs.iter().flat_map(list) {
            if path.extension().is_none_or(|e| e != "desktop") {
                continue;
            }
            let Some(text) = read(&path) else { continue };
            let e = parse_entry(&text);
            let Some(name) = e.get("Name") else { continue };
            let hidden = |k| e.get(k) == Some(&"true");
            if e.get("Type").is_some_and(|t| *t != "Application") || hidden("Hidden") {
                continue;
            }
            // `NoDisplay` alone says little: Chrome sets it on the entry its windows use.
            // Helpers that start with the session are the ones that are not apps.
            if hidden("NoDisplay") && Path::new("/etc/xdg/autostart").join(file_name(&path)).exists() {
                continue;
            }
            let id = file_name(&path).trim_end_matches(".desktop").to_lowercase();
            let app = App { name: (*name).into(), icon: e.get("Icon").copied().unwrap_or_default().into() };
            // Terminals name their scopes after the short id: org.gnome.Ptyxis -> ptyxis.
            if let Some((_, short)) = id.rsplit_once('.') {
                map.entry(short.to_owned()).or_insert_with(|| app.clone());
            }
            map.insert(id, app);
        }
        Self(map)
    }

    pub fn find(&self, cgroup: &str, exe: &str) -> Option<App> {
        if let Some(app) = app_id(cgroup).and_then(|id| self.0.get(&id)) {
            return Some(app.clone());
        }
        // Apps started over D-Bus stay in the bus's own cgroup; go by the program instead.
        let program = exe.rsplit('/').next()?.to_lowercase();
        cgroup.trim().ends_with("/dbus.service").then(|| self.0.get(&program).cloned())?
    }
}

/// Application id from a systemd cgroup path, following the desktop's naming scheme:
/// `app-[launcher-]ID-RANDOM.scope`, `snap.NAME.APP-UUID.scope`, `TERMINAL-spawn-UUID.scope`.
pub fn app_id(cgroup: &str) -> Option<String> {
    cgroup.trim().rsplit('/').find_map(|unit| {
        let (name, kind) = unit.rsplit_once('.')?;
        let name = unescape(name).to_lowercase();
        if let Some(s) = name.strip_prefix("snap.") {
            let (pkg, app) = s.split_once('.')?;
            let app = app.split('-').next()?;
            return (kind == "scope").then(|| format!("{pkg}_{app}"));
        }
        if let Some((term, _)) = name.split_once("-spawn-") {
            return Some(if term == "vte" { "terminal".into() } else { term.into() });
        }
        let id = name.strip_prefix("app-")?;
        if id.contains('@') || kind == "service" {
            return None; // autostarted, so a background program
        }
        let id = match id.rsplit_once('-') {
            Some((id, n)) if n.bytes().all(|b| b.is_ascii_digit()) => id,
            _ => id,
        };
        let id = ["gnome-", "flatpak-", "kde-", "dbus-:"].iter().find_map(|l| id.strip_prefix(l)).unwrap_or(id);
        Some(id.to_owned())
    })
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        match rest.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) if b.is_ascii() => {
                out.push(b as char);
                rest = &rest[i + 4..];
            }
            _ => {
                out.push_str("\\x");
                rest = &rest[i + 2..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ids() {
        let u = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/";
        let id = |s: &str| app_id(&format!("{u}{s}"));
        assert_eq!(id("app-com.google.Chrome-10022.scope").as_deref(), Some("com.google.chrome"));
        assert_eq!(id("app-gnome-google\\x2dchrome-10022.scope").as_deref(), Some("google-chrome"));
        assert_eq!(id("app-flatpak-org.gimp.GIMP-77.scope").as_deref(), Some("org.gimp.gimp"));
        assert_eq!(id("ptyxis-spawn-6a765939-b494.scope").as_deref(), Some("ptyxis"));
        assert_eq!(id("snap.firefox.firefox-0e1f.scope").as_deref(), Some("firefox_firefox"));
        assert_eq!(id("app-gnome-foo-3.scope/sub").as_deref(), Some("foo"));
        assert_eq!(id("app-foo@autostart.service"), None);
        assert_eq!(id("dbus.service"), None);
        assert_eq!(app_id("0::/system.slice/cron.service"), None);
    }

    #[test]
    fn entries_stop_at_the_next_group() {
        let e = parse_entry("#c\n[Desktop Entry]\nName=A\nExec = a %U\n[Desktop Action x]\nName=B\n");
        assert_eq!((e["Name"], e["Exec"]), ("A", "a %U"));
    }
}
