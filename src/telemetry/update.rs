//! Tells when a newer version is out. GitHub is asked for the name of the latest release. Nothing
//! about the user or the computer goes out, and nothing is downloaded or installed.

use crate::platform;
use std::time::{Duration, Instant};

/// Where people get the newest version.
pub const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");
const ASK: &str = "https://api.github.com/repos/codewithowais7/task-winlu/releases/latest";

const DAY: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(3600);

/// The answer of GitHub: a version that is newer than this one, or `None`.
pub type Answer = Result<Option<String>, String>;

/// Takes as long as the network does.
pub fn look() -> Answer {
    newer(&platform::fetch(ASK)?, env!("CARGO_PKG_VERSION"))
}

fn newer(answer: &str, own: &str) -> Answer {
    let answer: serde_json::Value = serde_json::from_str(answer).map_err(|e| e.to_string())?;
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
        newer(&format!(r#"{{"name":"x","tag_name":"{tag}","draft":false}}"#), own).unwrap()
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
        for odd in ["", "<html>", "{}", r#"{"message":"Not Found"}"#, r#"{"tag_name":3}"#] {
            assert!(newer(odd, "0.1.0").is_err(), "{odd}");
        }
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
