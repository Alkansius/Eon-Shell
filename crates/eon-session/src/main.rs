//! Thin Wayland session orchestrator for Eon-Shell (`systemd --user` + compositor).

use std::env;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};

const COMPOSITOR_CANDIDATES: &[&str] = &["eon-compositor", "labwc", "niri", "sway", "hyprland"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionConfig {
    compositor: Option<String>,
    dry_run: bool,
    no_systemd: bool,
}

fn parse_args_from<I: IntoIterator<Item = String>>(args: I) -> Result<SessionConfig, String> {
    let mut cfg = SessionConfig {
        compositor: None,
        dry_run: false,
        no_systemd: false,
    };

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                process::exit(0);
            }
            "--dry-run" => cfg.dry_run = true,
            "--no-systemd" => cfg.no_systemd = true,
            "--compositor" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--compositor requires a binary name or path".to_string())?;
                cfg.compositor = Some(val);
            }
            other => return Err(format!("unknown argument '{other}' (try --help)")),
        }
    }
    Ok(cfg)
}

fn print_help() {
    println!(
        "\
Eon-Session (Wayland + systemd --user session launcher for Eon-Shell)

USAGE:
    eon-session [OPTIONS]

OPTIONS:
    --compositor <CMD>    Explicit Wayland compositor (default: auto-detect labwc/niri/sway/hyprland)
    --no-systemd          Launch eon-shell directly instead of starting eon-session.target
    --dry-run             Print session plan and exported environment without launching
    -h, --help            Print this help message"
    );
}

fn build_session_env() -> Vec<(&'static str, &'static str)> {
    vec![
        ("XDG_CURRENT_DESKTOP", "Eon"),
        ("XDG_SESSION_DESKTOP", "eon"),
        ("XDG_SESSION_TYPE", "wayland"),
        ("MOZ_ENABLE_WAYLAND", "1"),
        ("QT_QPA_PLATFORM", "wayland"),
    ]
}

fn is_software_drm_uevent(uevent: &str) -> bool {
    uevent.lines().any(|line| {
        matches!(
            line.trim(),
            "DRIVER=qxl" | "DRIVER=bochs-drm" | "DRIVER=cirrus" | "DRIVER=simpledrm"
        )
    })
}

fn detect_software_drm() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("card") || name_str.contains('-') {
            continue;
        }
        if let Ok(uevent) = std::fs::read_to_string(entry.path().join("device/uevent")) {
            if is_software_drm_uevent(&uevent) {
                return true;
            }
        }
    }
    false
}

fn find_in_path(bin: &str, path_var: &str) -> Option<PathBuf> {
    let candidate = Path::new(bin);
    if candidate.is_absolute() && candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    for dir in env::split_paths(path_var) {
        let full = dir.join(bin);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

fn resolve_compositor(override_cmd: Option<&str>, path_var: &str) -> Option<String> {
    if let Some(cmd) = override_cmd {
        return Some(cmd.to_string());
    }
    for &candidate in COMPOSITOR_CANDIDATES {
        if let Some(found) = find_in_path(candidate, path_var) {
            return Some(found.to_string_lossy().into_owned());
        }
    }
    None
}

fn compositor_launch_args(compositor: &str, startup_cmd: &str) -> Vec<String> {
    let base = Path::new(compositor)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(compositor);

    match base {
        "labwc" => vec!["-s".into(), startup_cmd.into()],
        _ => Vec::new(),
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cfg = match parse_args_from(env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(2);
        }
    };

    let path_var = env::var("PATH").unwrap_or_default();
    let resolved_compositor = resolve_compositor(cfg.compositor.as_deref(), &path_var);
    let mut session_env = build_session_env();
    let software_drm = detect_software_drm();
    if software_drm {
        if env::var_os("WLR_RENDERER").is_none() {
            session_env.push(("WLR_RENDERER", "pixman"));
        }
        if env::var_os("WLR_NO_HARDWARE_CURSORS").is_none() {
            session_env.push(("WLR_NO_HARDWARE_CURSORS", "1"));
        }
    }

    let startup_cmd = if cfg.no_systemd {
        "eon-shell --layer-shell"
    } else {
        "dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP XDG_SESSION_TYPE && systemctl --user start --wait eon-session.target"
    };

    if cfg.dry_run {
        println!("Eon-Session Dry Run:");
        println!(
            "  Compositor:  {}",
            resolved_compositor
                .as_deref()
                .unwrap_or("none found in PATH (install labwc, niri, sway, or pass --compositor)")
        );
        println!(
            "  Mode:        {}",
            if cfg.no_systemd {
                "direct (no systemd --user)"
            } else {
                "systemd --user (eon-session.target)"
            }
        );
        println!("  Startup:     {startup_cmd}");
        println!("  Environment:");
        for (k, v) in &session_env {
            println!("    {k}={v}");
        }
        return;
    }

    let Some(compositor) = resolved_compositor else {
        eprintln!(
            "error: no Wayland compositor found in PATH (checked: {}). Install labwc/niri/sway or pass --compositor.",
            COMPOSITOR_CANDIDATES.join(", ")
        );
        process::exit(1);
    };

    for (k, v) in &session_env {
        env::set_var(k, v);
    }

    if software_drm {
        log::info!("Software/QXL DRM device detected; defaulting WLR_RENDERER=pixman");
    }

    let args = compositor_launch_args(&compositor, startup_cmd);
    log::info!("Starting compositor '{compositor}' with args {args:?}");

    let status = Command::new(&compositor)
        .args(&args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();

    if !cfg.no_systemd {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", "eon-session.target"])
            .status();
    }

    match status {
        Ok(code) => process::exit(code.code().unwrap_or(0)),
        Err(e) => {
            eprintln!("failed to launch compositor '{compositor}': {e}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_cleanly() {
        let cfg = parse_args_from([
            "--compositor".into(),
            "labwc".into(),
            "--no-systemd".into(),
            "--dry-run".into(),
        ])
        .unwrap();
        assert_eq!(cfg.compositor.as_deref(), Some("labwc"));
        assert!(cfg.no_systemd);
        assert!(cfg.dry_run);
    }

    #[test]
    fn session_env_sets_eon_desktop_variables() {
        let vars = build_session_env();
        assert!(vars.contains(&("XDG_CURRENT_DESKTOP", "Eon")));
        assert!(vars.contains(&("XDG_SESSION_TYPE", "wayland")));
    }

    #[test]
    fn compositor_override_is_respected() {
        assert_eq!(
            resolve_compositor(Some("/usr/bin/labwc"), "/bin"),
            Some("/usr/bin/labwc".to_string())
        );
        assert_eq!(resolve_compositor(None, ""), None);
    }

    #[test]
    fn detects_qxl_in_drm_uevent() {
        assert!(is_software_drm_uevent("DRIVER=qxl\nPCI_CLASS=30000\n"));
        assert!(!is_software_drm_uevent("DRIVER=amdgpu\nPCI_CLASS=30000\n"));
    }
}
