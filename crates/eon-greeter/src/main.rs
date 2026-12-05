//! Eon-Greeter (`greetd` Wayland login screen) entrypoint.

mod greetd_ipc;
mod keymap;
mod render;
mod wayland;

use eon_services::SystemSnapshot;
use eon_theme::Theme;
use render::{GreeterRenderer, GreeterState};
use std::path::PathBuf;
use std::process;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMode {
    Auto,
    LayerShell,
    Preview,
}

struct CliConfig {
    mode: SurfaceMode,
    width: Option<u32>,
    height: Option<u32>,
    demo_typing: bool,
    wallpaper: Option<PathBuf>,
    render_png: Option<PathBuf>,
}

fn parse_args() -> Result<CliConfig, String> {
    let mut cfg = CliConfig {
        mode: SurfaceMode::Auto,
        width: None,
        height: None,
        demo_typing: false,
        wallpaper: None,
        render_png: None,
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
            "--demo-typing" => cfg.demo_typing = true,
            "--wallpaper" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--wallpaper requires a PNG file path".to_string())?;
                cfg.wallpaper = Some(PathBuf::from(val));
            }
            "--width" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--width requires a pixel integer".to_string())?;
                let w: u32 = val
                    .parse()
                    .map_err(|_| format!("invalid --width value '{val}'"))?;
                cfg.width = Some(w.clamp(640, 7680));
            }
            "--height" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--height requires a pixel integer".to_string())?;
                let h: u32 = val
                    .parse()
                    .map_err(|_| format!("invalid --height value '{val}'"))?;
                cfg.height = Some(h.clamp(480, 4320));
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
Eon-Greeter (minimalist Rust / wl_shm / tiny-skia login screen for greetd)

USAGE:
    eon-greeter [OPTIONS]

OPTIONS:
    --preview              Force regular xdg-shell window (default 1280x720)
    --layer-shell          Require fullscreen zwlr_layer_shell_v1 (for greetd + cage/labwc)
    --wallpaper <PATH>     Optional PNG background image
    --width <PX>           Override surface width in pixels
    --height <PX>          Override surface height in pixels
    --demo-typing          Pre-fill sample password dots
    --render-png <PATH>    Render one frame offline to a PNG file and exit
    -h, --help             Print this help message"
    );
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            process::exit(2);
        }
    };

    let snapshot = SystemSnapshot::capture();
    let mut state = GreeterState::new(snapshot);
    if cfg.demo_typing {
        state.apply_demo_typing();
    }
    let mut renderer = GreeterRenderer::new(Theme::eon_dark());
    if let Some(wp_path) = cfg.wallpaper.as_ref() {
        if let Err(e) = renderer.load_wallpaper_png(wp_path) {
            eprintln!("error: {e}");
            process::exit(1);
        }
    }

    if let Some(out_path) = cfg.render_png {
        let width = cfg.width.unwrap_or(1920);
        let height = cfg.height.unwrap_or(1080);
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
        log::info!(
            "Rendered {}x{} greeter frame to {}",
            width,
            height,
            out_path.display()
        );
        return;
    }

    let width = cfg.width.unwrap_or(1280);
    let height = cfg.height.unwrap_or(720);
    if let Err(e) = wayland::run_wayland(cfg.mode, width, height, state, renderer) {
        eprintln!("eon-greeter exited with error: {e}");
        process::exit(1);
    }
}
