//! Persistent user-pinned Dock applications (`~/.config/eon-shell/dock.json`).
//! Starts empty by default — no hardcoded stub icons.

use crate::apps::AppEntry;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// A user-pinned application saved in `~/.config/eon-shell/dock.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PinnedApp {
    pub name: String,
    pub exec: String,
    pub app_id: String,
    #[serde(default)]
    pub terminal: bool,
    pub badge_text: String,
    pub accent_rgb: [u8; 3],
}

impl PinnedApp {
    pub fn from_app_entry(app: &AppEntry) -> Self {
        Self {
            name: app.name.clone(),
            exec: app.exec.clone(),
            app_id: app.desktop_id.to_ascii_lowercase(),
            terminal: app.terminal,
            badge_text: app.badge_text.clone(),
            accent_rgb: app.accent_rgb,
        }
    }

    pub fn matches_app(&self, app: &AppEntry) -> bool {
        let app_id = app.desktop_id.to_ascii_lowercase();
        (!self.app_id.is_empty() && !app_id.is_empty() && self.app_id.eq_ignore_ascii_case(&app_id))
            || self.exec == app.exec
    }

    pub fn matches_window(&self, win_app_id: &str, win_title: &str) -> bool {
        let wid = win_app_id.trim().to_ascii_lowercase();
        let pid = self.app_id.trim().to_ascii_lowercase();
        if !wid.is_empty() && !pid.is_empty() {
            if wid == pid || wid.ends_with(&format!(".{pid}")) || pid.ends_with(&format!(".{wid}")) {
                return true;
            }
        }
        // Check if executable name matches `app_id` (e.g. `/usr/bin/foot` -> `foot`).
        if let Some(bin) = self
            .exec
            .split_whitespace()
            .next()
            .and_then(|p| Path::new(p).file_name())
            .and_then(|n| n.to_str())
        {
            if !wid.is_empty() && wid.eq_ignore_ascii_case(bin) {
                return true;
            }
            // Terminal-hosted apps (e.g. htop/vim) often run inside `foot` with app name in title.
            if self.terminal && !win_title.is_empty() {
                let lower_title = win_title.to_ascii_lowercase();
                if lower_title == bin.to_ascii_lowercase()
                    || lower_title.contains(&self.name.to_ascii_lowercase())
                {
                    return true;
                }
            }
        }
        false
    }
}

/// Returns `$XDG_CONFIG_HOME/eon-shell/dock.json` or `~/.config/eon-shell/dock.json`.
pub fn dock_config_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("eon-shell/dock.json"));
        }
    }
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".config/eon-shell/dock.json"))
}

/// Loads pinned dock apps from disk, defaulting cleanly to an empty list when absent.
pub fn load_pinned_apps() -> Vec<PinnedApp> {
    let Some(path) = dock_config_path() else {
        return Vec::new();
    };
    load_pinned_apps_from(&path)
}

pub(crate) fn load_pinned_apps_from(path: &Path) -> Vec<PinnedApp> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<PinnedApp>>(&raw).unwrap_or_default()
}

/// Persists pinned dock apps atomically to disk.
pub fn save_pinned_apps(apps: &[PinnedApp]) -> std::io::Result<()> {
    let Some(path) = dock_config_path() else {
        return Ok(());
    };
    save_pinned_apps_to(&path, apps)
}

pub(crate) fn save_pinned_apps_to(path: &Path, apps: &[PinnedApp]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(apps)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_dock_config_returns_empty_without_stubs() {
        let list = load_pinned_apps_from(Path::new("/nonexistent_eon_dock/dock.json"));
        assert!(list.is_empty());
    }

    #[test]
    fn saves_and_reloads_pinned_apps_roundtrip() {
        let tmp = std::env::temp_dir().join("eon_dock_config_test.json");
        let _ = fs::remove_file(&tmp);
        let apps = vec![PinnedApp {
            name: "Foot".into(),
            exec: "foot".into(),
            app_id: "foot".into(),
            terminal: false,
            badge_text: "FO".into(),
            accent_rgb: [64, 174, 181],
        }];
        save_pinned_apps_to(&tmp, &apps).unwrap();
        let loaded = load_pinned_apps_from(&tmp);
        assert_eq!(loaded, apps);
        let _ = fs::remove_file(&tmp);
    }
}
