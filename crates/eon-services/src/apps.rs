//! Lightweight `.desktop` application discovery and launching.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Application descriptor shown in the dock favorites and `Menu Apps` grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub exec: String,
    pub icon_name: String,
    pub badge_text: String,
    pub accent_rgb: [u8; 3],
}

/// Discovers installed Linux desktop applications from standard XDG directories,
/// deduplicating by display name and falling back to curated entries when needed.
pub fn discover_applications(limit: usize) -> Vec<AppEntry> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));

    let mut seen = HashSet::new();
    let mut apps = Vec::new();

    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            if let Some(app) = parse_desktop_file(&path) {
                if seen.insert(app.name.to_ascii_lowercase()) {
                    apps.push(app);
                }
            }
        }
    }

    apps.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

    if apps.len() < 5 {
        for fallback in fallback_apps() {
            if seen.insert(fallback.name.to_ascii_lowercase()) {
                apps.push(fallback);
            }
        }
    }

    apps.truncate(limit);
    apps
}

/// Parses a single `.desktop` file `[Desktop Entry]` section.
pub(crate) fn parse_desktop_file(path: &Path) -> Option<AppEntry> {
    let content = fs::read_to_string(path).ok()?;
    parse_desktop_str(&content)
}

pub(crate) fn parse_desktop_str(content: &str) -> Option<AppEntry> {
    let mut in_entry = false;
    let mut entry_type = None;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut icon: Option<String> = None;
    let mut no_display = false;
    let mut hidden = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => entry_type = Some(value.to_string()),
            "Name" if name.is_none() => name = Some(value.to_string()),
            "Exec" if exec.is_none() => exec = Some(value.to_string()),
            "Icon" if icon.is_none() => icon = Some(value.to_string()),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if no_display || hidden || entry_type.as_deref() != Some("Application") {
        return None;
    }

    let name = name?;
    let exec = exec?;
    let icon_name = icon.unwrap_or_default();
    let badge_text = make_badge(&name);
    let accent_rgb = pick_accent(&name);

    Some(AppEntry {
        name,
        exec,
        icon_name,
        badge_text,
        accent_rgb,
    })
}

/// Strips freedesktop field codes (`%u`, `%U`, `%f`, `%F`, etc.) and spawns the
/// command detached from the shell's stdio.
pub fn launch_app(exec: &str) -> std::io::Result<()> {
    let tokens = split_exec_tokens(exec);
    let Some((program, args)) = tokens.split_first() else {
        return Ok(());
    };

    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

pub(crate) fn split_exec_tokens(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut quote_char = '"';

    for ch in exec.chars() {
        if in_quotes {
            if ch == quote_char {
                in_quotes = false;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            in_quotes = true;
            quote_char = ch;
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                if !is_field_code(&current) {
                    tokens.push(current.clone());
                }
                current.clear();
            }
        } else {
            current.push(ch);
        }
    }

    if !current.is_empty() && !is_field_code(&current) {
        tokens.push(current);
    }
    tokens
}

fn is_field_code(tok: &str) -> bool {
    tok.starts_with('%') && tok.len() == 2
}

fn make_badge(name: &str) -> String {
    let mut chars = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>();
    if chars.len() < 2 {
        chars = name.chars().take(2).collect();
    }
    chars.to_uppercase()
}

fn pick_accent(name: &str) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 6] = [
        [64, 174, 181],  // Eon Teal
        [66, 133, 244],  // Cobalt Blue
        [77, 196, 99],   // Emerald
        [232, 138, 62],  // Warm Amber
        [156, 114, 232], // Soft Violet
        [224, 92, 116],  // Coral Rose
    ];
    let hash: usize = name.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    PALETTE[hash % PALETTE.len()]
}

fn fallback_apps() -> Vec<AppEntry> {
    let specs = [
        ("Calendar", "gnome-calendar", [66, 133, 244]),
        ("Clock", "gnome-clocks", [224, 92, 116]),
        ("Weather", "gnome-weather", [232, 178, 62]),
        ("Maps", "gnome-maps", [77, 196, 99]),
        ("Stickers", "xpad", [64, 174, 181]),
        ("Docs", "evince", [219, 86, 72]),
        ("Translate", "dialect", [66, 133, 244]),
        ("Notes", "kwrite", [156, 114, 232]),
        ("Calculator", "gnome-calculator", [130, 120, 210]),
        ("Printer", "system-config-printer", [120, 145, 160]),
        ("Mail", "thunderbird", [58, 152, 224]),
        ("Slack", "slack", [214, 86, 146]),
        ("Discord", "discord", [108, 120, 236]),
        ("Telegram", "telegram-desktop", [56, 168, 224]),
        ("Resources", "gnome-system-monitor", [77, 196, 99]),
        ("Camera", "snapshot", [92, 124, 148]),
        ("Album", "eog", [66, 133, 244]),
        ("Videos", "celluloid", [219, 78, 78]),
        ("Music", "rhythmbox", [232, 138, 62]),
        ("Storage", "gparted", [120, 145, 160]),
        ("Terminal", "x-terminal-emulator", [77, 196, 99]),
        ("Settings", "gnome-control-center", [64, 174, 181]),
    ];

    specs
        .into_iter()
        .map(|(name, exec, accent_rgb)| AppEntry {
            name: name.to_string(),
            exec: exec.to_string(),
            icon_name: exec.to_string(),
            badge_text: make_badge(name),
            accent_rgb,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_desktop_entry_and_skips_hidden() {
        let valid = "\
[Desktop Entry]
Type=Application
Name=Eon Terminal
Exec=alacritty %u
Icon=utilities-terminal
";
        let app = parse_desktop_str(valid).expect("valid desktop entry");
        assert_eq!(app.name, "Eon Terminal");
        assert_eq!(app.badge_text, "ET");

        let hidden = "\
[Desktop Entry]
Type=Application
Name=Hidden App
Exec=true
NoDisplay=true
";
        assert!(parse_desktop_str(hidden).is_none());
    }

    #[test]
    fn strips_field_codes_and_preserves_quoted_paths() {
        let tokens = split_exec_tokens("\"/usr/bin/my app\" --new-window %U");
        assert_eq!(tokens, vec!["/usr/bin/my app", "--new-window"]);
    }
}
