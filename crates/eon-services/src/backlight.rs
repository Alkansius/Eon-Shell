//! Display backlight reading from `/sys/class/backlight`.

use std::fs;
use std::path::Path;

/// Reads normalized display brightness in `[0.0, 1.0]` from sysfs.
/// Returns `0.65` on systems without a controllable backlight device (e.g. external monitors).
pub fn read_brightness() -> f32 {
    read_brightness_from(Path::new("/sys/class/backlight"))
}

/// Returns `true` when at least one sysfs backlight controller is exposed.
pub fn has_backlight_device() -> bool {
    let Ok(entries) = fs::read_dir(Path::new("/sys/class/backlight")) else {
        return false;
    };
    entries
        .flatten()
        .any(|e| e.path().join("brightness").exists() && e.path().join("max_brightness").exists())
}

pub(crate) fn read_brightness_from(base_dir: &Path) -> f32 {
    let Ok(entries) = fs::read_dir(base_dir) else {
        return 0.65;
    };

    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(|e| e.file_name());

    for entry in dirs {
        let p = entry.path();
        let Ok(cur) = fs::read_to_string(p.join("brightness")) else {
            continue;
        };
        let Ok(max) = fs::read_to_string(p.join("max_brightness")) else {
            continue;
        };
        if let (Ok(c), Ok(m)) = (cur.trim().parse::<f32>(), max.trim().parse::<f32>()) {
            if m > 0.0 {
                return (c / m).clamp(0.05, 1.0);
            }
        }
    }

    0.65
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_backlight_falls_back_to_default() {
        let val = read_brightness_from(Path::new("/nonexistent_eon_backlight"));
        assert!((val - 0.65).abs() < 1e-4);
    }
}
