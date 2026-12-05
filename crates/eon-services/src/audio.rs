//! PipeWire / WirePlumber audio sink volume & mute control via `wpctl`.

use std::process::Command;

/// Current default audio sink volume (`0.0..=1.0`) and mute state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioStatus {
    pub volume: f32,
    pub muted: bool,
}

impl Default for AudioStatus {
    fn default() -> Self {
        Self {
            volume: 0.80,
            muted: false,
        }
    }
}

/// Reads volume and mute status from `@DEFAULT_AUDIO_SINK@` via `wpctl`.
pub fn read_audio() -> AudioStatus {
    let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    else {
        return AudioStatus::default();
    };
    if !out.status.success() {
        return AudioStatus::default();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_wpctl_volume(&text).unwrap_or_default()
}

/// Parses output such as `"Volume: 0.52\n"` or `"Volume: 0.35 [MUTED]\n"`.
pub(crate) fn parse_wpctl_volume(output: &str) -> Option<AudioStatus> {
    let line = output.lines().next()?.trim();
    let rest = line.strip_prefix("Volume:")?.trim();
    let muted = rest.contains("[MUTED]");
    let num_str = rest.split_whitespace().next()?;
    let volume = num_str.parse::<f32>().ok()?.clamp(0.0, 1.0);
    Some(AudioStatus { volume, muted })
}

/// Sets `@DEFAULT_AUDIO_SINK@` volume (`0.0..=1.0`), capped at 100%.
pub fn set_volume(volume: f32) -> Result<(), String> {
    let clamped = volume.clamp(0.0, 1.0);
    let arg = format!("{clamped:.2}");
    run_wpctl(&["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &arg])
}

/// Sets `@DEFAULT_AUDIO_SINK@` mute state.
pub fn set_mute(muted: bool) -> Result<(), String> {
    let flag = if muted { "1" } else { "0" };
    run_wpctl(&["set-mute", "@DEFAULT_AUDIO_SINK@", flag])
}

fn run_wpctl(args: &[&str]) -> Result<(), String> {
    let out = Command::new("wpctl")
        .args(args)
        .output()
        .map_err(|e| format!("failed to run wpctl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "wpctl failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_volume_and_muted_flags() {
        assert_eq!(
            parse_wpctl_volume("Volume: 0.52\n"),
            Some(AudioStatus {
                volume: 0.52,
                muted: false
            })
        );
        assert_eq!(
            parse_wpctl_volume("Volume: 0.35 [MUTED]\n"),
            Some(AudioStatus {
                volume: 0.35,
                muted: true
            })
        );
    }
}
