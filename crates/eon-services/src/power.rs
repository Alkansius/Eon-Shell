//! Battery and AC power telemetry read directly from `/sys/class/power_supply`.

use std::fs;
use std::path::Path;

/// Current battery charge and charging state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryStatus {
    /// Percentage from 0 to 100.
    pub percent: u8,
    /// True when plugged in and charging or full on AC.
    pub charging: bool,
    /// True if a physical battery device was detected in sysfs.
    pub present: bool,
}

impl Default for BatteryStatus {
    fn default() -> Self {
        Self {
            percent: 100,
            charging: true,
            present: false,
        }
    }
}

/// Scans `/sys/class/power_supply/BAT*` and returns the primary battery status.
/// Falls back to an AC-powered desktop default when no battery exists.
pub fn read_battery() -> BatteryStatus {
    read_battery_from(Path::new("/sys/class/power_supply"))
}

pub(crate) fn read_battery_from(base_dir: &Path) -> BatteryStatus {
    let Ok(entries) = fs::read_dir(base_dir) else {
        return BatteryStatus::default();
    };

    let mut dirs: Vec<_> = entries
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .map(|n| n.starts_with("BAT"))
                .unwrap_or(false)
        })
        .collect();
    dirs.sort_by_key(|e| e.file_name());

    for entry in dirs {
        let p = entry.path();
        let cap_str = match fs::read_to_string(p.join("capacity")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let percent = cap_str.trim().parse::<u8>().unwrap_or(100).min(100);
        let status = fs::read_to_string(p.join("status"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let charging = matches!(status.as_str(), "charging" | "full" | "not charging");
        return BatteryStatus {
            percent,
            charging,
            present: true,
        };
    }

    BatteryStatus::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_sysfs_returns_ac_default() {
        let st = read_battery_from(Path::new("/nonexistent_eon_power_supply"));
        assert!(!st.present);
        assert_eq!(st.percent, 100);
        assert!(st.charging);
    }
}
