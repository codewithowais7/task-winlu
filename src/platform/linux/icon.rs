//! Finds an app's icon by name in the installed icon themes. PNG only: an icon that exists
//! only as SVG gets the app's own placeholder.

use super::super::picture::Picture;
use std::path::{Path, PathBuf};

const SIZES: [&str; 8] = ["48x48", "64x64", "48x48@2x", "128x128", "32x32@2x", "256x256", "32x32", "512x512"];

/// `key` is what a desktop entry calls `Icon`: a name, or the path of a file.
pub fn icon(key: &str) -> Option<Picture> {
    if key.starts_with('/') {
        return Picture::png(Path::new(key));
    }
    let mut roots = Vec::new();
    if let Some(b) = directories::BaseDirs::new() {
        roots.push(b.data_dir().join("icons"));
        roots.push(b.data_dir().join("flatpak/exports/share/icons"));
    }
    roots.extend(["/usr/local/share/icons", "/usr/share/icons", "/var/lib/flatpak/exports/share/icons"].map(PathBuf::from));
    find(&roots, key).or_else(|| find_flat(Path::new("/usr/share/pixmaps"), key)).and_then(|f| Picture::png(&f))
}

/// The program that a startup command runs, which is usually also the name of its icon.
pub fn icon_key(command: &str) -> String {
    let first = command.split_whitespace().next().unwrap_or_default().trim_matches('"');
    first.rsplit('/').next().unwrap_or_default().to_owned()
}

fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.starts_with('.')
}

fn find(roots: &[PathBuf], name: &str) -> Option<PathBuf> {
    if !plain(name) {
        return None;
    }
    let file = format!("{name}.png");
    ["Yaru", "hicolor", "Adwaita", "Humanity", "breeze"].iter().find_map(|theme| {
        SIZES.iter().find_map(|size| {
            roots.iter().map(|r| r.join(theme).join(size).join("apps").join(&file)).find(|p| p.is_file())
        })
    })
}

fn find_flat(dir: &Path, name: &str) -> Option<PathBuf> {
    // Old entries write the ending as part of the name.
    let file = dir.join(format!("{}.png", name.trim_end_matches(".png")));
    (plain(name) && file.is_file()).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_desktop_theme_and_a_good_size() {
        let root = std::env::temp_dir().join(format!("taskwinlu-icons-{}", std::process::id()));
        let put = |p: &str| {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, b"").unwrap();
            f
        };
        let big = put("hicolor/256x256/apps/a.png");
        assert_eq!(find(std::slice::from_ref(&root), "a"), Some(big));
        let good = put("hicolor/48x48/apps/a.png");
        assert_eq!(find(std::slice::from_ref(&root), "a"), Some(good));
        let theme = put("Yaru/32x32/apps/a.png");
        assert_eq!(find(std::slice::from_ref(&root), "a"), Some(theme));
        let flat = put("b.png");
        assert_eq!(find_flat(&root, "b.png"), Some(flat));
        assert_eq!((find(std::slice::from_ref(&root), "../a"), find_flat(&root, "none")), (None, None));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn commands_name_their_program() {
        assert_eq!(icon_key("/usr/bin/foo --bar %U"), "foo");
        assert_eq!(icon_key(""), "");
    }
}
