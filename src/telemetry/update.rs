//! Tells when a newer version is out, and gets it when the user wants it. GitHub is asked for the
//! latest release. Nothing about the user or the computer goes out.

use crate::platform;
use crate::telemetry::model::ActionError;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where people get the newest version.
pub const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");
const ASK: &str = "https://api.github.com/repos/codewithowais7/task-winlu/releases/latest";
/// More than the answer of GitHub, and than a release, will ever have.
const MOST: (usize, usize) = (1_000_000, 100_000_000);

const DAY: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(3600);

/// The answer of GitHub: a version that is newer than this one, or `None`.
pub type Answer = Result<Option<String>, String>;

/// Takes as long as the network does.
pub fn look() -> Answer {
    newer(&ask()?, env!("CARGO_PKG_VERSION"))
}

fn ask() -> Result<Value, String> {
    serde_json::from_slice(&platform::fetch(ASK, MOST.0)?).map_err(|e| e.to_string())
}

/// A slow or busy connection gets three chances.
fn patiently<T>(get: impl Fn() -> Result<T, String>) -> Result<T, String> {
    get().or_else(|_| get()).or_else(|_| get()).map_err(|e| format!("{e}. Please check your internet connection and try again"))
}

/// Downloads the newest version and returns the path of the file. Where this copy cannot replace
/// itself, it opens the page instead and returns nothing.
pub fn get() -> Result<String, ActionError> {
    let file = platform::update_file().filter(|f| can_write(f));
    let Some(file) = file else { return platform::open_page(PAGE).map(|()| String::new()) };
    if let Err(e) = download(&file) {
        std::fs::remove_file(&file).ok();
        return Err(ActionError::Other(e));
    }
    Ok(file.to_string_lossy().into_owned())
}

fn can_write(file: &Path) -> bool {
    file.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) && std::fs::File::create(file).is_ok()
}

fn download(file: &Path) -> Result<(), String> {
    let answer = patiently(ask)?;
    let version = newer(&answer, env!("CARGO_PKG_VERSION"))?.ok_or("there is no newer version")?;
    let (url, sum) = asset(&answer, &format!("taskwinlu_{version}_{}", platform::UPDATE_KIND))?;
    let program = patiently(|| platform::fetch(url, MOST.1))?;
    if platform::sha256(&program)? != sum {
        return Err("the download is damaged. Please try again".into());
    }
    std::fs::write(file, program).map_err(|e| e.to_string())
}

/// Where a file of the release is, and its checksum.
fn asset<'a>(answer: &'a Value, name: &str) -> Result<(&'a str, &'a str), String> {
    let all = answer["assets"].as_array().map_or(&[][..], Vec::as_slice);
    let file = all.iter().find(|a| a["name"] == name).ok_or_else(|| format!("the release has no {name}"))?;
    let sum = file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"));
    file["browser_download_url"].as_str().zip(sum).ok_or_else(|| format!("GitHub gives no checksum for {name}"))
}

fn newer(answer: &Value, own: &str) -> Answer {
    let tag = answer["tag_name"].as_str().ok_or("there is no release")?;
    let name = tag.strip_prefix('v').unwrap_or(tag);
    Ok((version(name) > version(own)).then(|| name.to_owned()))
}

/// `None` for what is not three plain numbers. That is older than any version.
fn version(name: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = name.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// When to look again, and what the last look found.
#[derive(Default)]
pub struct Updates {
    next: Option<Instant>,
    pub newest: Option<String>,
    pub failed: bool,
    pub loading: bool,
    /// The downloaded file of a newer version.
    pub ready: Option<PathBuf>,
}

impl Updates {
    /// Whether it is time to look. That counts as a look.
    pub fn due(&mut self, now: Instant) -> bool {
        let due = self.next.is_none_or(|t| now >= t);
        if due {
            self.next = Some(now + DAY);
        }
        due
    }

    /// Returns a version that has not been announced yet.
    pub fn receive(&mut self, answer: Answer, now: Instant) -> Option<String> {
        self.failed = answer.is_err();
        match answer {
            Ok(newest) => {
                let news = newest.clone().filter(|_| newest != self.newest);
                self.newest = newest;
                news
            }
            Err(_) => {
                self.next = Some(now + RETRY);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(tag: &str, own: &str) -> Option<String> {
        newer(&serde_json::json!({"name": "x", "tag_name": tag, "draft": false}), own).unwrap()
    }

    #[test]
    fn only_a_higher_version_is_new() {
        assert_eq!(found("v0.2.0", "0.1.0").as_deref(), Some("0.2.0"));
        assert_eq!(found("v0.10.0", "0.9.3").as_deref(), Some("0.10.0"), "numbers, not letters");
        assert_eq!(found("v1.0.0", "0.9.3").as_deref(), Some("1.0.0"));
        for old in ["v0.1.0", "v0.0.9", "0.1.0"] {
            assert_eq!(found(old, "0.1.0"), None, "{old}");
        }
        for odd in ["v0.2.0-beta.1", "v0.2", "nightly", "v9.9.9.9", "v-1.0.0", ""] {
            assert_eq!(found(odd, "0.1.0"), None, "{odd}");
        }
    }

    #[test]
    fn an_answer_without_a_release_is_a_failure() {
        for odd in ["null", "{}", r#"{"message":"Not Found"}"#, r#"{"tag_name":3}"#] {
            assert!(newer(&serde_json::from_str(odd).unwrap(), "0.1.0").is_err(), "{odd}");
        }
    }

    #[test]
    fn a_download_gets_three_chances() {
        let tries = std::cell::Cell::new(0);
        let works_at = |n: u32| {
            tries.set(0);
            patiently(|| {
                tries.set(tries.get() + 1);
                if tries.get() == n { Ok(n) } else { Err("too slow".into()) }
            })
        };
        assert_eq!((works_at(1), tries.get()), (Ok(1), 1));
        assert_eq!((works_at(3), tries.get()), (Ok(3), 3));
        assert!(works_at(4).unwrap_err().starts_with("too slow. ") && tries.get() == 3);
    }

    #[test]
    fn a_file_without_a_checksum_is_refused() {
        let answer = serde_json::json!({"assets": [
            {"name": "a.exe", "digest": "sha256:12ab", "browser_download_url": "https://x/a.exe"},
            {"name": "b.exe", "digest": null, "browser_download_url": "https://x/b.exe"},
            {"name": "c.exe", "digest": "md5:12ab", "browser_download_url": "https://x/c.exe"},
        ]});
        assert_eq!(asset(&answer, "a.exe"), Ok(("https://x/a.exe", "12ab")));
        for name in ["b.exe", "c.exe", "d.exe"] {
            assert!(asset(&answer, name).is_err(), "{name}");
        }
        assert!(asset(&Value::Null, "a.exe").is_err());
    }

    #[test]
    fn a_checksum_is_the_one_everybody_else_gets() {
        let sum = platform::sha256(b"abc").unwrap();
        assert_eq!(sum, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // More than fits into a pipe at once.
        assert_ne!(platform::sha256(&vec![7; 3_000_000]).unwrap(), sum);
    }

    #[test]
    fn it_asks_about_this_program() {
        let repository = PAGE.strip_prefix("https://github.com/").unwrap();
        assert_eq!(ASK, format!("https://api.github.com/repos/{repository}"));
    }

    #[test]
    fn it_looks_at_once_then_daily_and_sooner_after_a_failure() {
        let (mut u, start) = (Updates::default(), Instant::now());
        assert!(u.due(start));
        assert!(!u.due(start), "one look at a time");
        u.receive(Ok(None), start);
        assert!(!u.due(start + DAY / 2));
        assert!(u.due(start + DAY));
        u.receive(Err("offline".into()), start + DAY);
        assert!(u.failed);
        assert!(!u.due(start + DAY + RETRY / 2));
        assert!(u.due(start + DAY + RETRY));
        u.receive(Ok(None), start + DAY + RETRY);
        assert!(!u.failed);
    }

    #[test]
    fn a_version_is_announced_once() {
        let (mut u, now) = (Updates::default(), Instant::now());
        let new = |v: &str| Ok(Some(v.to_owned()));
        assert_eq!(u.receive(new("0.2.0"), now).as_deref(), Some("0.2.0"));
        assert_eq!(u.receive(new("0.2.0"), now), None);
        // Being offline later does not make it old.
        assert_eq!(u.receive(Err("offline".into()), now), None);
        assert_eq!(u.newest.as_deref(), Some("0.2.0"));
        assert_eq!(u.receive(new("0.3.0"), now).as_deref(), Some("0.3.0"));
    }
}
