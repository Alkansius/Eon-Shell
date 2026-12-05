//! Eon-Shell Wayland client entrypoint (`layer-shell` with `--preview` xdg fallback,
//! `--dbus-status` diagnostics, and `--render-png` headless verification mode).

mod wayland;

use eon_services::{
    discover_applications, load_pinned_apps, read_audio, start_notification_server,
    SystemBusClient, SystemSnapshot,
};
use eon_theme::Theme;
use eon_ui::{ActivePanel, ShellRenderer, ShellState};
use std::path::PathBuf;
use std::process;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMode {
    Auto,
    LayerShell,
    Preview,
}

#[derive(Debug)]
struct CliConfig {
    mode: SurfaceMode,
    panel: ActivePanel,
    height: Option<u32>,
    render_png: Option<PathBuf>,
    dbus_status: bool,
    demo_notifications: bool,
}

fn parse_args() -> Result<CliConfig, String> {
    let mut cfg = CliConfig {
        mode: SurfaceMode::Auto,
        panel: ActivePanel::DockOnly,
        height: None,
        render_png: None,
        dbus_status: false,
        demo_notifications: false,
    };

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                process::exit(0);
            }
            "--preview" => cfg.mode = SurfaceMode::Preview,
            "--layer-shell" => cfg.mode = SurfaceMode::LayerShell,
            "--dbus-status" => cfg.dbus_status = true,
            "--demo-notifications" => cfg.demo_notifications = true,
            "--panel" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--panel requires one of: dock, control, apps".to_string())?;
                cfg.panel = match val.as_str() {
                    "dock" => ActivePanel::DockOnly,
                    "control" => ActivePanel::ControlCenter,
                    "apps" => ActivePanel::AppMenu,
                    other => {
                        return Err(format!(
                            "unknown panel '{other}' (expected: dock, control, apps)"
                        ));
                    }
                };
            }
            "--height" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--height requires a pixel integer".to_string())?;
                let h: u32 = val
                    .parse()
                    .map_err(|_| format!("invalid --height value '{val}'"))?;
                cfg.height = Some(h.clamp(360, 4320));
            }
            "--render-png" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--render-png requires an output file path".to_string())?;
                cfg.render_png = Some(PathBuf::from(val));
            }
            other => return Err(format!("unknown argument '{other}' (try --help)")),
        }
    }

    Ok(cfg)
}

fn print_help() {
    println!(
        "\
Eon-Shell Desktop (minimalist Rust / wl_shm / tiny-skia / zbus Wayland shell)

USAGE:
    eon-shell [OPTIONS]

OPTIONS:
    --preview               Force regular xdg-shell window (for GNOME/Mutter testing)
    --layer-shell           Require zwlr_layer_shell_v1 (for Labwc/Niri/Sway/Hyprland)
    --panel <NAME>          Initial panel: dock | control | apps (default: dock)
    --height <PX>           Override shell height in pixels
    --dbus-status           Query live system D-Bus, audio & notification bus and exit
    --demo-notifications    Populate sample notifications in Control Center
    --render-png <PATH>     Render one frame offline to a PNG file and exit
    -h, --help              Print this help message"
    );
}

fn print_dbus_status() {
    let client = SystemBusClient::connect();
    let status = client.read_status();
    let audio = read_audio();
    let notif_probe = start_notification_server(Arc::new(|_| {}));

    println!("Eon-Shell D-Bus & Audio Status:");
    println!("  System D-Bus connected:  {}", status.system_bus_connected);
    println!(
        "  NetworkManager Wi-Fi:    {}",
        status
            .wifi_enabled
            .map(|v| v.to_string())
            .unwrap_or_else(|| "unavailable".into())
    );
    println!(
        "  BlueZ adapter:           {} (powered={})",
        status
            .bluetooth_adapter_path
            .as_deref()
            .unwrap_or("none"),
        status
            .bluetooth_powered
            .map(|v| v.to_string())
            .unwrap_or_else(|| "unavailable".into())
    );
    println!(
        "  UPower PowerProfile:     {}",
        status
            .power_profile
            .as_deref()
            .unwrap_or("unavailable")
    );
    println!(
        "  PipeWire Audio (wpctl):  {:.0}% (muted={})",
        audio.volume * 100.0,
        audio.muted
    );
    match notif_probe {
        Ok((_conn, name)) => println!("  Session Notifications:   claimed '{name}'"),
        Err(e) => println!("  Session Notifications:   error ({e})"),
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cfg = match parse_args() {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("error: {msg}");
            process::exit(2);
        }
    };

    if cfg.dbus_status {
        print_dbus_status();
        return;
    }

    let snapshot = SystemSnapshot::capture();
    let apps = discover_applications(25);
    let pinned_apps = load_pinned_apps();
    let mut state = ShellState::new(cfg.panel, snapshot, apps, pinned_apps);
    if cfg.demo_notifications {
        state.with_demo_notifications();
    }
    let mut renderer = ShellRenderer::new(Theme::eon_dark());

    if let Some(out_path) = cfg.render_png {
        let height = cfg.height.unwrap_or(1080);
        let (width, height) = renderer.preferred_size(&state, height);
        let pixmap = renderer.render(&state, width, height);
        if let Some(parent) = out_path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    eprintln!("failed to create parent directory: {e}");
                    process::exit(1);
                }
            }
        }
        if let Err(e) = pixmap.save_png(&out_path) {
            eprintln!("failed to save PNG to {}: {e}", out_path.display());
            process::exit(1);
        }
        log::info!("Rendered {}x{} frame to {}", width, height, out_path.display());
        return;
    }

    if let Err(e) = wayland::run_wayland(cfg.mode, cfg.height, state, renderer) {
        eprintln!("eon-shell exited with error: {e}");
        process::exit(1);
    }
}
