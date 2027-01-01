//! User settings, stored as JSON in the platform's config directory.

use crate::telemetry::history::Window;
use crate::telemetry::persist::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    Grouped,
    Tree,
    Flat,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub accent: usize,
    pub zoom: f32,
    pub interval_ms: u64,
    pub always_on_top: bool,
    pub keep_in_tray: bool,
    pub start_minimized: bool,
    pub persist_history: bool,
    pub confirm: bool,
    /// Whether to ask GitHub for a newer version.
    pub updates: bool,
    /// The shortcut was set up or offered once. From then on only the user changes it.
    pub shortcut_known: bool,
    /// The temperature was offered once, on a computer where it needs a permission.
    pub temperature_known: bool,
    pub view: View,
    pub window: Window,
    pub per_core: bool,
    pub page: usize,
    /// Whether the names of the pages stand beside their icons.
    pub names: bool,
    /// The columns of Details by their titles, in order. Empty means all of them.
    pub columns: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: 0,
            zoom: 1.0,
            interval_ms: 1000,
            always_on_top: false,
            keep_in_tray: false,
            start_minimized: false,
            persist_history: true,
            confirm: true,
            updates: true,
            shortcut_known: false,
            temperature_known: false,
            view: View::Grouped,
            window: Window::S60,
            per_core: false,
            page: 0,
            names: true,
            columns: Vec::new(),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(directories::ProjectDirs::from("", "", "Task Winlu")?.config_dir().join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        let text = path().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        serde_json::from_slice::<Self>(&text).unwrap_or_default().checked()
    }

    fn checked(mut self) -> Self {
        self.zoom = if self.zoom.is_finite() { self.zoom.clamp(0.7, 2.0) } else { 1.0 };
        self.interval_ms = self.interval_ms.clamp(500, 10_000);
        self
    }

    pub fn save(&self) {
        let (Some(p), Ok(json)) = (path(), serde_json::to_vec_pretty(self)) else { return };
        if let Err(e) = write_atomic(&p, &json) {
            eprintln!("taskwinlu: cannot save settings: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_missing_and_wild_values_are_tolerated() {
        let c: Config = serde_json::from_str(r#"{"theme":"Light","zoom":99,"interval_ms":1,"old_key":1}"#).unwrap();
        let c = c.checked();
        assert_eq!((c.theme, c.zoom, c.interval_ms, c.persist_history), (Theme::Light, 2.0, 500, true));
    }
}
