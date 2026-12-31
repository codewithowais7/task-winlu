//! Ctrl+Shift+Esc opens Task Winlu. It is one of the user's own shortcuts of GNOME, so the
//! keyboard settings show it, and it also works while Task Winlu is closed.

use super::super::Shortcut;
use super::*;

pub const SHORTCUT: &str = "Ctrl+Shift+Esc";
pub const SHORTCUT_NOTE: &str = "From anywhere, also while Task Winlu is closed";

const KEYS: &str = "<Control><Shift>Escape";
const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const LIST: &str = "custom-keybindings";
const OWN: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/taskwinlu/";

/// What the desktop does with the keys now.
pub fn shortcut() -> Shortcut {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if is_admin() {
        return Shortcut::Unavailable("Open Task Winlu as yourself, not as root, to change this".into());
    }
    if !desktop.split(':').any(|d| d == "GNOME") {
        return Shortcut::Unavailable("Only GNOME can be asked for this. Elsewhere, add it in the keyboard settings with the command taskwinlu".into());
    }
    look().unwrap_or_else(Shortcut::Unavailable)
}

fn look() -> Result<Shortcut, String> {
    let paths = texts(&gsettings(&["get", SCHEMA, LIST])?);
    let mut others = Vec::new();
    for path in &paths {
        let set = gsettings(&["list-recursively", &schema_of(path)])?;
        let get = |key: &str| {
            let line = set.lines().find_map(|l| l.split_once(' ')?.1.strip_prefix(key)?.strip_prefix(' '));
            line.and_then(|v| texts(v).pop()).unwrap_or_default()
        };
        if path != OWN {
            others.push((get("name"), get("binding")));
        } else if keys(&get("binding")) == keys(KEYS) {
            return Ok(Shortcut::On);
        }
    }
    Ok(holder(&gsettings(&["list-recursively"])?, &others).map_or(Shortcut::Off, Shortcut::Taken))
}

pub fn set_shortcut(on: bool) -> Result<(), ActionError> {
    change(on).map_err(ActionError::Other)
}

fn change(on: bool) -> Result<(), String> {
    match shortcut() {
        Shortcut::Unavailable(why) => return Err(why),
        Shortcut::Taken(who) if on => return Err(format!("{who} already has {SHORTCUT}")),
        _ => {}
    }
    let mut paths = texts(&gsettings(&["get", SCHEMA, LIST])?);
    paths.retain(|p| p != OWN);
    let own = schema_of(OWN);
    if on {
        let exe = own_file(std::env::current_exe().map_err(|e| e.to_string())?);
        for (key, value) in [("name", "Task Winlu"), ("command", &command(&exe)), ("binding", KEYS)] {
            gsettings(&["set", &own, key, &quoted(value)])?;
        }
        paths.push(OWN.into());
    }
    let list: Vec<String> = paths.iter().map(|p| quoted(p)).collect();
    gsettings(&["set", SCHEMA, LIST, &format!("[{}]", list.join(", "))])?;
    if !on {
        gsettings(&["reset-recursively", &own])?;
    }
    Ok(())
}

/// Whether this program was installed. Then it may set up the shortcut without asking first.
pub fn installed() -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::env::current_exe().is_ok_and(|exe| is_installed(&own_file(exe), home.as_deref()))
}

/// Whether the program at `exe` was installed, and not only built or unpacked somewhere.
fn is_installed(exe: &Path, home: Option<&Path>) -> bool {
    exe.starts_with("/usr") || home.is_some_and(|h| exe == h.join(".local/bin/taskwinlu"))
}

fn schema_of(path: &str) -> String {
    format!("{SCHEMA}.custom-keybinding:{path}")
}

fn gsettings(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gsettings").args(args).env("LC_ALL", "C").stdin(Stdio::null()).output();
    let out = out.map_err(|_| "The program gsettings is missing (package libglib2.0-bin)".to_owned())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
}

/// The texts in what `gsettings` prints, such as `['a', "it's"]`.
fn texts(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = value.chars();
    while let Some(quote) = chars.find(|c| matches!(c, '\'' | '"')) {
        let mut text = String::new();
        loop {
            match chars.next() {
                None => return out,
                Some(c) if c == quote => break,
                Some('\\') => text.extend(chars.next()),
                Some(c) => text.push(c),
            }
        }
        out.push(text);
    }
    out
}

/// A text the way `gsettings` reads it.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

/// The keys of a shortcut in one order and spelling. GNOME knows several for the same.
fn keys(shortcut: &str) -> Option<(Vec<&'static str>, String)> {
    let (mut held, mut rest) = (Vec::new(), shortcut);
    while let Some(r) = rest.strip_prefix('<') {
        let (name, after) = r.split_once('>')?;
        held.push(match &*name.to_lowercase() {
            "primary" | "control" | "ctrl" | "ctl" => "control",
            "shift" | "shft" => "shift",
            "alt" | "mod1" => "alt",
            "super" | "mod4" => "super",
            _ => "other",
        });
        rest = after;
    }
    held.sort_unstable();
    (!held.is_empty() && !rest.is_empty()).then(|| (held, rest.to_lowercase()))
}

/// Who has the keys already. `all` is every setting of the desktop, one per line, and `own` are
/// the user's shortcuts with their names.
fn holder(all: &str, own: &[(String, String)]) -> Option<String> {
    let has = |value: &str| keys(value) == keys(KEYS);
    if let Some((name, _)) = own.iter().find(|s| has(&s.1)) {
        return Some(if name.is_empty() { "Another shortcut".into() } else { name.clone() });
    }
    let desktop = ["org.gnome.desktop.wm.", "org.gnome.shell.", "org.gnome.mutter.", "org.gnome.settings-daemon."];
    all.lines().find_map(|line| {
        let mut parts = line.splitn(3, ' ');
        let (schema, key, value) = (parts.next()?, parts.next()?, parts.next()?);
        let taken = desktop.iter().any(|d| schema.starts_with(d)) && texts(value).iter().any(|v| has(v));
        taken.then(|| format!("GNOME ({})", key.replace('-', " ")))
    })
}

/// What GNOME should run for the program at `exe`.
fn command(exe: &Path) -> String {
    let path = exe.to_string_lossy();
    if path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        return path.into_owned();
    }
    format!("'{}'", path.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_the_texts_of_gsettings() {
        assert_eq!(texts("@as []"), [""; 0]);
        assert_eq!(texts("['/a/', '/b/']"), ["/a/", "/b/"]);
        assert_eq!(texts(r#"["it's", 'a \'b\' \\ c']"#), ["it's", r"a 'b' \ c"]);
        assert_eq!(texts("'open"), [""; 0]);
        for text in ["", "plain", "it's", r"C:\n", r#"both ' and ""#] {
            assert_eq!(texts(&quoted(text)), [text]);
        }
    }

    #[test]
    fn the_same_keys_in_every_spelling() {
        let own = keys(KEYS);
        assert!(own.is_some());
        for same in ["<Primary><Shift>Escape", "<Shift><Control>Escape", "<shift><ctrl>escape", "<Shift><Ctl>Escape"] {
            assert_eq!(keys(same), own, "{same}");
        }
        for other in ["<Super><Shift>Escape", "<Control><Shift><Alt>Escape", "<Control>Escape", "Escape", "<Control><Shift>e"] {
            assert_ne!(keys(other), own, "{other}");
        }
        assert_eq!([keys(""), keys("disabled"), keys("<Control>"), keys("<Contr")], [const { None }; 4]);
    }

    #[test]
    fn finds_who_has_the_keys() {
        let usual = "org.gnome.desktop.wm.keybindings cycle-windows ['<Alt>Escape']\n\
                     org.gnome.mutter.keybindings cancel-input-capture ['<Super><Shift>Escape']\n\
                     org.gnome.desktop.interface font-name 'Ubuntu Sans 11'\n\
                     org.gnome.desktop.wm.keybindings maximize @as []";
        assert_eq!(holder(usual, &[]), None);
        let moved = format!("{usual}\norg.gnome.shell.keybindings toggle-overview ['<Super>s', '<Primary><Shift>Escape']");
        assert_eq!(holder(&moved, &[]).as_deref(), Some("GNOME (toggle overview)"));
        // Inside a program, the keys may mean something else.
        let program = format!("{usual}\norg.gnome.TextEditor close ['<Primary><Shift>Escape']");
        assert_eq!(holder(&program, &[]), None);
        let own = |name: &str, keys: &str| (name.to_owned(), keys.to_owned());
        let monitor = [own("Notes", "<Super>n"), own("System Monitor", "<Primary><Shift>Escape")];
        assert_eq!(holder(usual, &monitor).as_deref(), Some("System Monitor"));
        assert_eq!(holder(usual, &[own("", KEYS)]).as_deref(), Some("Another shortcut"));
    }

    #[test]
    fn the_command_survives_odd_folders() {
        assert_eq!(command(Path::new("/usr/bin/taskwinlu")), "/usr/bin/taskwinlu");
        assert_eq!(command(Path::new("/home/a b/taskwinlu")), "'/home/a b/taskwinlu'");
        assert_eq!(command(Path::new("/home/it's/taskwinlu")), r"'/home/it'\''s/taskwinlu'");
    }

    #[test]
    fn a_build_is_not_installed() {
        let home = Path::new("/home/a");
        let installed = |exe: &str| is_installed(Path::new(exe), Some(home));
        assert!(installed("/usr/bin/taskwinlu") && installed("/home/a/.local/bin/taskwinlu"));
        assert!(!installed("/home/a/task-winlu/target/release/taskwinlu") && !installed("/home/b/.local/bin/taskwinlu"));
        assert!(!is_installed(Path::new("/tmp/taskwinlu"), None));
    }
}
