//! The icon of a program, from its file or from its app package.

use super::super::picture::Picture;
use super::wide;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Enough for the largest place an icon is shown at 150% scaling.
const SIZE: i32 = 48;

/// `key` is the path of an executable.
pub fn icon(key: &str) -> Option<Picture> {
    let path = expand(key);
    from_file(&path).or_else(|| from_package(Path::new(&path)))
}

/// The program that a startup command runs.
pub fn icon_key(command: &str) -> String {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or_default().to_owned();
    }
    // Lowercasing ASCII only keeps every byte where it was.
    let end = c.to_ascii_lowercase().find(".exe").map_or(c.len(), |i| i + 4);
    c[..end].to_owned()
}

/// Startup entries may begin with a variable, such as `%windir%`.
fn expand(path: &str) -> String {
    let parts = path.strip_prefix('%').and_then(|r| r.split_once('%'));
    match parts.and_then(|(name, rest)| Some((std::env::var(name).ok()?, rest))) {
        Some((value, rest)) => value + rest,
        None => path.to_owned(),
    }
}

fn from_file(path: &str) -> Option<Picture> {
    let name = wide(path);
    if name.len() > 260 {
        return None;
    }
    // SAFETY: the path is terminated and within the length the call allows. The icon and
    // both of its bitmaps are freed here.
    unsafe {
        let (mut icon, mut id) = (std::ptr::null_mut(), 0);
        let n = PrivateExtractIconsW(name.as_ptr(), 0, SIZE, SIZE, &raw mut icon, &raw mut id, 1, 0);
        if n != 1 || icon.is_null() {
            return None;
        }
        let mut info = ICONINFO::default();
        let known = GetIconInfo(icon, &raw mut info) != 0;
        let picture = known.then(|| read(&info)).flatten();
        if known {
            DeleteObject(info.hbmColor);
            DeleteObject(info.hbmMask);
        }
        DestroyIcon(icon);
        picture
    }
}

/// # Safety
/// The bitmaps in `info` must be valid.
unsafe fn read(info: &ICONINFO) -> Option<Picture> {
    if info.hbmColor.is_null() {
        return None; // two colours only
    }
    // SAFETY: the caller guarantees the bitmaps, and the buffer has the size the header describes.
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(info.hbmColor, size_of::<BITMAP>() as i32, (&raw mut b).cast()) == 0 || b.bmWidth <= 0 || b.bmHeight <= 0 {
            return None;
        }
        let (w, h) = (b.bmWidth, b.bmHeight);
        let screen = GetDC(std::ptr::null_mut());
        let pixels = |bitmap: HBITMAP| {
            let mut head = BITMAPINFO::default();
            head.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            head.bmiHeader.biWidth = w;
            head.bmiHeader.biHeight = -h; // top row first
            head.bmiHeader.biPlanes = 1;
            head.bmiHeader.biBitCount = 32;
            let mut out = vec![0u8; (w * h * 4) as usize];
            let n = GetDIBits(screen, bitmap, 0, h as u32, out.as_mut_ptr().cast(), &raw mut head, DIB_RGB_COLORS);
            (n == h).then_some(out)
        };
        let (color, mask) = (pixels(info.hbmColor), pixels(info.hbmMask));
        ReleaseDC(std::ptr::null_mut(), screen);
        let mut rgba = color?;
        // Old icons have no opacity of their own, only a mask that is black where they show.
        if rgba.chunks(4).all(|p| p[3] == 0) {
            let mask = mask?;
            rgba.chunks_mut(4).zip(mask.chunks(4)).for_each(|(p, m)| p[3] = if m[0] == 0 { 255 } else { 0 });
        }
        rgba.chunks_mut(4).for_each(|p| p.swap(0, 2));
        Some(Picture { width: w as usize, height: h as usize, rgba })
    }
}

/// Store apps often keep their icon beside the program instead of inside it.
fn from_package(exe: &Path) -> Option<Picture> {
    let dir = exe.ancestors().skip(1).take(4).find(|d| d.join("AppxManifest.xml").is_file())?;
    let manifest = std::fs::read_to_string(dir.join("AppxManifest.xml")).ok()?;
    let logo = dir.join(logo(&manifest, &exe.file_name()?.to_string_lossy())?);
    let stem = logo.file_stem()?.to_string_lossy().to_lowercase();
    let files = std::fs::read_dir(logo.parent()?).ok()?.flatten().map(|e| e.path());
    let best = files.filter_map(|f| Some((rank(&stem, &f.file_name()?.to_string_lossy())?, f))).min_by_key(|x| x.0)?;
    Picture::png(&best.1)
}

/// The small logo of the application that runs `exe`, or else the first one.
fn logo(manifest: &str, exe: &str) -> Option<PathBuf> {
    let after = manifest.find(&format!("{exe}\"")).unwrap_or(0);
    let value = |text: &str| Some(text.split_once("Square44x44Logo=\"")?.1.split('"').next()?.to_owned());
    value(&manifest[after..]).or_else(|| value(manifest)).map(PathBuf::from)
}

/// Orders the variants of a logo, best first. `None` for other files.
fn rank(stem: &str, file: &str) -> Option<usize> {
    let file = file.to_lowercase();
    let variant = file.strip_prefix(stem)?.strip_suffix(".png")?;
    if !(variant.is_empty() || variant.starts_with('.')) || variant.contains("contrast") {
        return None;
    }
    let sizes = ["targetsize-48", "targetsize-64", "targetsize-32", "targetsize-256", "scale-200", "scale-150", "scale-100"];
    let size = sizes.iter().position(|s| variant.contains(s)).unwrap_or(sizes.len());
    // "Unplated" has no coloured square behind it.
    Some(size * 2 + usize::from(!variant.contains("unplated")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_has_an_icon_and_a_missing_file_has_none() {
        let p = icon(r"%windir%\explorer.exe").unwrap();
        assert_eq!((p.width, p.height, p.rgba.len()), (48, 48, 48 * 48 * 4));
        assert!(p.rgba.chunks(4).any(|p| p[3] == 255) && p.rgba.chunks(4).any(|p| p[3] == 0));
        assert_eq!(icon(r"C:\no such folder\nothing.exe"), None);
        assert_eq!(icon(""), None);
    }

    #[test]
    fn commands_name_their_program() {
        assert_eq!(icon_key(r#""C:\Program Files\A b\a.exe" --hidden"#), r"C:\Program Files\A b\a.exe");
        assert_eq!(icon_key(r"C:\Program Files\A b\a.EXE /tray"), r"C:\Program Files\A b\a.EXE");
        assert_eq!(icon_key("rundll32"), "rundll32");
    }

    #[test]
    fn package_logos() {
        let m = r#"<Application Executable="x\A.exe"><V Square44x44Logo="Assets\A.png"/></Application>
                   <Application Executable="B.exe"><V Square44x44Logo="Assets\B.png"/></Application>"#;
        assert_eq!(logo(m, "B.exe"), Some(r"Assets\B.png".into()));
        assert_eq!(logo(m, "other.exe"), Some(r"Assets\A.png".into()));
        let mut files = ["a.png", "a.targetsize-48.png", "a.targetsize-48_altform-unplated.png", "a.scale-200.png"];
        files.sort_by_key(|f| rank("a", f));
        assert_eq!(files, ["a.targetsize-48_altform-unplated.png", "a.targetsize-48.png", "a.scale-200.png", "a.png"]);
        assert_eq!((rank("a", "ab.png"), rank("a", "a.contrast-black_scale-200.png")), (None, None));
    }
}
