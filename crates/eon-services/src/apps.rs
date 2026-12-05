//! Lightweight `.desktop` application discovery and launching.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Application descriptor shown in `Menu Apps` and optionally pinned to the Dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub exec: String,
    pub desktop_id: String,
    pub terminal: bool,
    pub icon_name: String,
    pub badge_text: String,
    pub accent_rgb: [u8; 3],
}

/// Discovers installed Linux desktop applications from standard XDG directories,
/// deduplicating by display name and skipping entries whose binary is missing.
pub fn discover_applications(limit: usize) -> Vec<AppEntry> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));

    let path_var = std::env::var("PATH").unwrap_or_default();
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
            if let Some(app) = parse_desktop_file_checked(&path, &path_var) {
                if seen.insert(app.name.to_ascii_lowercase()) {
                    apps.push(app);
                }
            }
        }
    }

    apps.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    apps.truncate(limit);
    apps
}

fn command_exists(cmd: &str, path_var: &str) -> bool {
    let p = Path::new(cmd);
    if p.components().count() > 1 {
        return p.is_file();
    }
    std::env::split_paths(path_var).any(|dir| dir.join(cmd).is_file())
}

fn parse_desktop_file_checked(path: &Path, path_var: &str) -> Option<AppEntry> {
    let content = fs::read_to_string(path).ok()?;
    let (mut app, try_exec) = parse_desktop_raw(&content)?;
    if app.desktop_id.is_empty() {
        app.desktop_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
    }
    if let Some(te) = try_exec.as_deref() {
        if !command_exists(te, path_var) {
            return None;
        }
    }
    let tokens = split_exec_tokens(&app.exec);
    let bin = tokens.first()?;
    if !command_exists(bin, path_var) {
        return None;
    }
    Some(app)
}

/// Parses a single `.desktop` file `[Desktop Entry]` section without PATH filtering.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn parse_desktop_str(content: &str) -> Option<AppEntry> {
    parse_desktop_raw(content).map(|(app, _)| app)
}

fn parse_desktop_raw(content: &str) -> Option<(AppEntry, Option<String>)> {
    let mut in_entry = false;
    let mut entry_type = None;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut try_exec: Option<String> = None;
    let mut icon: Option<String> = None;
    let mut wm_class: Option<String> = None;
    let mut terminal = false;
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
            "TryExec" if try_exec.is_none() => try_exec = Some(value.to_string()),
            "Icon" if icon.is_none() => icon = Some(value.to_string()),
            "StartupWMClass" if wm_class.is_none() => wm_class = Some(value.to_string()),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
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
    let desktop_id = wm_class
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| {
            split_exec_tokens(&exec)
                .first()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        });

    Some((
        AppEntry {
            name,
            exec,
            desktop_id,
            terminal,
            icon_name,
            badge_text,
            accent_rgb,
        },
        try_exec,
    ))
}

/// Strips freedesktop field codes (`%u`, `%U`, `%f`, `%F`, etc.) and spawns the
/// command detached from the shell's stdio.
pub fn launch_app(exec: &str) -> std::io::Result<()> {
    launch_command(exec, false)
}

/// Launches an [`AppEntry`], automatically wrapping `Terminal=true` apps inside
/// the available Wayland terminal emulator (e.g. `foot`).
pub fn launch_app_entry(app: &AppEntry) -> std::io::Result<()> {
    launch_command(&app.exec, app.terminal)
}

pub fn launch_command(exec: &str, terminal: bool) -> std::io::Result<()> {
    let tokens = split_exec_tokens(exec);
    let Some((program, args)) = tokens.split_first() else {
        return Ok(());
    };

    if terminal {
        let path_var = std::env::var("PATH").unwrap_or_default();
        if command_exists("foot", &path_var) {
            let mut cmd = Command::new("foot");
            cmd.arg(program).args(args);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }
        for term in ["x-terminal-emulator", "alacritty", "kitty", "xterm"] {
            if command_exists(term, &path_var) {
                let mut cmd = Command::new(term);
                cmd.arg("-e").arg(program).args(args);
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                return Ok(());
            }
        }
    }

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
        assert!(!app.terminal);

        let tui = "\
[Desktop Entry]
Type=Application
Name=Htop
Exec=htop
Terminal=true
";
        let htop = parse_desktop_str(tui).expect("terminal desktop entry");
        assert!(htop.terminal);
        assert_eq!(htop.desktop_id, "htop");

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
