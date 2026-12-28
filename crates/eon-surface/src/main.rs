//! EON Surface: standalone Wayland `Layer::Background` wallpaper daemon
//! + live GNOME Settings (`GSettings`/`dconf`) bridge for EON Frame (`labwc`).
//!
//! Synchronizes in real time:
//!   - `org.gnome.desktop.background` (picture-uri-dark / picture-uri) -> live wallpaper + lock screen
//!   - `org.gnome.desktop.peripherals.touchpad` / `mouse` -> `<libinput>` in `labwc/rc.xml` + reconfigure
//!   - `org.gnome.desktop.input-sources` -> `XKB_DEFAULT_LAYOUT/VARIANT/OPTIONS` in `labwc/environment` + reconfigure
//!   - `org.gnome.desktop.interface` (cursor-theme / cursor-size) -> `labwc/environment` + reconfigure

mod desktop;
mod drives;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use gtk4::gio::prelude::SettingsExt;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{ContentFit, EventSequenceState, GestureClick, Overlay, Picture, Window, gio};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;

const APP_ID: &str = "org.eonos.Surface";
const SURFACE_CSS: &str = include_str!("../style.css");

const WALLPAPER_CANDIDATES: &[&str] = &[
    "/workspace/assets/wallpapers/default.png",
    "/usr/share/backgrounds/eon-os/default.png",
    "/usr/share/backgrounds/eon-os/1.png",
    "/usr/share/backgrounds/eon/1.png",
];

fn xdg_config_home() -> PathBuf {
    if let Ok(cfg) = std::env::var("XDG_CONFIG_HOME")
        && !cfg.trim().is_empty()
    {
        return PathBuf::from(cfg);
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".config");
    }
    PathBuf::from("/tmp")
}

fn schema_exists(schema_id: &str) -> bool {
    gio::SettingsSchemaSource::default()
        .and_then(|src| src.lookup(schema_id, true))
        .is_some()
}

fn open_settings(schema_id: &str) -> Option<gio::Settings> {
    if schema_exists(schema_id) {
        Some(gio::Settings::new(schema_id))
    } else {
        None
    }
}

fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8(out).ok()?;
    let path = PathBuf::from(decoded);
    if path.is_file() { Some(path) } else { None }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn resolve_wallpaper(bg_settings: Option<&gio::Settings>) -> Option<PathBuf> {
    if let Some(gs) = bg_settings {
        for key in ["picture-uri-dark", "picture-uri"] {
            if let Some(path) = decode_file_uri(gs.string(key).as_str()) {
                return Some(path);
            }
        }
    }
    let saved_file = xdg_config_home().join("eon-de").join("wallpaper");
    if let Ok(text) = fs::read_to_string(&saved_file)
        && let Some(path) = decode_file_uri(&text)
    {
        return Some(path);
    }
    if let Ok(env_path) = std::env::var("EON_WALLPAPER") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }
    WALLPAPER_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| Path::new(p).is_file())
}

fn persist_wallpaper_hint(path: &Path) {
    let dest = xdg_config_home().join("eon-de").join("wallpaper");
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(dest, format!("{}\n", path.display()));
}

/// Save an unblurred downsampled wallpaper copy at `$XDG_RUNTIME_DIR/eon-wallpaper-thumb.png`
/// so `eon-frame` can render crisp live workspace tiles inside the Unity 2x2 Expo canvas.
fn save_wallpaper_thumb(raw: &[u8], sw: usize, sh: usize, runtime: &str) {
    let src_stride = sw * 4;
    let max_w: usize = 1280;
    let (tw, th) = if sw > max_w {
        let h = ((sh as f64) * (max_w as f64) / (sw as f64)).round().max(1.0) as usize;
        (max_w, h)
    } else {
        (sw, sh)
    };
    let stride = tw * 4;
    let mut out = vec![0u8; stride * th];
    if tw == sw && th == sh {
        out.copy_from_slice(raw);
        for px in out.chunks_exact_mut(4) {
            px[3] = 255;
        }
    } else {
        for y in 0..th {
            let y0 = y * sh / th;
            let y1 = ((y + 1) * sh / th).max(y0 + 1).min(sh);
            let out_row = y * stride;
            for x in 0..tw {
                let x0 = x * sw / tw;
                let x1 = ((x + 1) * sw / tw).max(x0 + 1).min(sw);
                let mut b = 0u32;
                let mut g = 0u32;
                let mut r = 0u32;
                let mut cnt = 0u32;
                for sy in y0..y1 {
                    let row = sy * src_stride;
                    for sx in x0..x1 {
                        let idx = row + sx * 4;
                        b += raw[idx] as u32;
                        g += raw[idx + 1] as u32;
                        r += raw[idx + 2] as u32;
                        cnt += 1;
                    }
                }
                let oidx = out_row + x * 4;
                out[oidx] = (b / cnt) as u8;
                out[oidx + 1] = (g / cnt) as u8;
                out[oidx + 2] = (r / cnt) as u8;
                out[oidx + 3] = 255;
            }
        }
    }
    let bytes = glib::Bytes::from_owned(out);
    let out_tex = gtk4::gdk::MemoryTexture::new(
        tw as i32,
        th as i32,
        gtk4::gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        stride,
    );
    let tmp_path = Path::new(runtime).join("eon-wallpaper-thumb.png.tmp");
    let dst_path = Path::new(runtime).join("eon-wallpaper-thumb.png");
    if out_tex.save_to_png(&tmp_path).is_ok() {
        let _ = fs::rename(&tmp_path, &dst_path);
    }
}

/// Generate a Sailfish OS Ambience-inspired deeply Gaussian-blurred, color-harmonized
/// wallpaper texture at `$XDG_RUNTIME_DIR/eon-ambience-blur.png` so `eon-frame` can render
/// zero-overhead, pixel-aligned frosted glass behind every window at full frame rate.
fn generate_ambience_blur(path: &Path) {
    let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") else {
        return;
    };
    let Ok(tex) = gtk4::gdk::Texture::from_filename(path) else {
        return;
    };
    let sw = tex.width() as usize;
    let sh = tex.height() as usize;
    if sw == 0 || sh == 0 {
        return;
    }

    // Download ARGB32 (BGRA little-endian premultiplied) pixels from GDK texture
    let src_stride = sw * 4;
    let mut raw = vec![0u8; src_stride * sh];
    tex.download(&mut raw, src_stride);

    // Export unblurred wallpaper thumbnail for the 2x2 Expo workspace canvas
    save_wallpaper_thumb(&raw, sw, sh, &runtime);

    // Downsample to <= 640px wide while keeping exact aspect ratio
    let max_w: usize = 640;
    let (dw, dh) = if sw > max_w {
        let h = ((sh as f64) * (max_w as f64) / (sw as f64)).round().max(1.0) as usize;
        (max_w, h)
    } else {
        (sw, sh)
    };

    let mut cur = vec![[0.0f32; 3]; dw * dh];
    for y in 0..dh {
        let y0 = y * sh / dh;
        let y1 = ((y + 1) * sh / dh).max(y0 + 1).min(sh);
        for x in 0..dw {
            let x0 = x * sw / dw;
            let x1 = ((x + 1) * sw / dw).max(x0 + 1).min(sw);
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut cnt = 0.0f32;
            for sy in y0..y1 {
                let row = sy * src_stride;
                for sx in x0..x1 {
                    let idx = row + sx * 4;
                    b += raw[idx] as f32;
                    g += raw[idx + 1] as f32;
                    r += raw[idx + 2] as f32;
                    cnt += 1.0;
                }
            }
            cur[y * dw + x] = [r / cnt, g / cnt, b / cnt];
        }
    }

    // 3-pass separable box blur (radius 20 on 640px ~= ~60px Sailfish Ambience Gaussian blur)
    let radius: isize = 20;
    let win = (radius * 2 + 1) as f32;
    let mut tmp = vec![[0.0f32; 3]; dw * dh];

    for _ in 0..3 {
        // Horizontal pass
        for y in 0..dh {
            let row = y * dw;
            let mut sr = 0.0f32;
            let mut sg = 0.0f32;
            let mut sb = 0.0f32;
            for k in -radius..=radius {
                let cx = k.clamp(0, (dw as isize) - 1) as usize;
                let p = cur[row + cx];
                sr += p[0];
                sg += p[1];
                sb += p[2];
            }
            for x in 0..dw {
                tmp[row + x] = [sr / win, sg / win, sb / win];
                let old_x = ((x as isize) - radius).clamp(0, (dw as isize) - 1) as usize;
                let new_x = ((x as isize) + radius + 1).clamp(0, (dw as isize) - 1) as usize;
                let po = cur[row + old_x];
                let pn = cur[row + new_x];
                sr += pn[0] - po[0];
                sg += pn[1] - po[1];
                sb += pn[2] - po[2];
            }
        }
        // Vertical pass
        for x in 0..dw {
            let mut sr = 0.0f32;
            let mut sg = 0.0f32;
            let mut sb = 0.0f32;
            for k in -radius..=radius {
                let cy = k.clamp(0, (dh as isize) - 1) as usize;
                let p = tmp[cy * dw + x];
                sr += p[0];
                sg += p[1];
                sb += p[2];
            }
            for y in 0..dh {
                cur[y * dw + x] = [sr / win, sg / win, sb / win];
                let old_y = ((y as isize) - radius).clamp(0, (dh as isize) - 1) as usize;
                let new_y = ((y as isize) + radius + 1).clamp(0, (dh as isize) - 1) as usize;
                let po = tmp[old_y * dw + x];
                let pn = tmp[new_y * dw + x];
                sr += pn[0] - po[0];
                sg += pn[1] - po[1];
                sb += pn[2] - po[2];
            }
        }
    }

    // Write Sailfish Ambience color-harmonized blurred PNG via GDK4 MemoryTexture::save_to_png
    let stride = dw * 4;
    let mut data = vec![0u8; stride * dh];
    for y in 0..dh {
        let row = y * stride;
        for x in 0..dw {
            let [r, g, b] = cur[y * dw + x];
            // Subtle Sailfish Ambience vibrancy lift (+18% sat) + deep obsidian glaze
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            let sat = 1.18f32;
            let r_s = (luma + (r - luma) * sat).clamp(0.0, 255.0);
            let g_s = (luma + (g - luma) * sat).clamp(0.0, 255.0);
            let b_s = (luma + (b - luma) * sat).clamp(0.0, 255.0);

            // Blend gently with deep obsidian (#0b1017) so blurred glass stays harmonic & legible
            let mix = 0.72f32;
            let ro = (r_s * mix + 11.0 * (1.0 - mix)).clamp(0.0, 255.0) as u8;
            let go = (g_s * mix + 16.0 * (1.0 - mix)).clamp(0.0, 255.0) as u8;
            let bo = (b_s * mix + 23.0 * (1.0 - mix)).clamp(0.0, 255.0) as u8;

            let idx = row + x * 4;
            data[idx] = bo;
            data[idx + 1] = go;
            data[idx + 2] = ro;
            data[idx + 3] = 255;
        }
    }

    let bytes = glib::Bytes::from_owned(data);
    let out_tex = gtk4::gdk::MemoryTexture::new(
        dw as i32,
        dh as i32,
        gtk4::gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        stride,
    );
    let tmp_path = Path::new(&runtime).join("eon-ambience-blur.png.tmp");
    let dst_path = Path::new(&runtime).join("eon-ambience-blur.png");
    if out_tex.save_to_png(&tmp_path).is_ok() {
        let _ = fs::rename(&tmp_path, &dst_path);
        reconfigure_eon_frame();
        eon_core::ipc::send(eon_core::ipc::SOCK_DOCK, "ambience:reload");
        eon_core::ipc::send(eon_core::ipc::SOCK_CONTROL, "ambience:reload");
    }
}

fn reconfigure_eon_frame() {
    for bin in ["eon-frame", "labwc", "/workspace/build/bin/eon-frame"] {
        if Command::new(bin)
            .arg("--reconfigure")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return;
        }
    }
}

fn sync_labwc_libinput(touchpad: Option<&gio::Settings>, mouse: Option<&gio::Settings>) {
    let rc_path = xdg_config_home().join("labwc").join("rc.xml");
    let Ok(xml) = fs::read_to_string(&rc_path) else {
        return;
    };

    let tp_natural = touchpad
        .map(|s| s.boolean("natural-scroll"))
        .unwrap_or(true);
    let tp_tap = touchpad.map(|s| s.boolean("tap-to-click")).unwrap_or(true);
    let tp_speed = touchpad
        .map(|s| s.double("speed").clamp(-1.0, 1.0))
        .unwrap_or(0.0);
    let tp_left = touchpad
        .map(|s| s.string("left-handed").as_str() == "yes")
        .unwrap_or(false);

    let m_natural = mouse.map(|s| s.boolean("natural-scroll")).unwrap_or(false);
    let m_speed = mouse
        .map(|s| s.double("speed").clamp(-1.0, 1.0))
        .unwrap_or(0.0);
    let m_left = mouse.map(|s| s.boolean("left-handed")).unwrap_or(false);

    let yn = |b: bool| if b { "yes" } else { "no" };
    let new_block = format!(
        "<libinput>\n\
         \x20   <device category=\"touchpad\">\n\
         \x20     <naturalScroll>{}</naturalScroll>\n\
         \x20     <tap>{}</tap>\n\
         \x20     <pointerSpeed>{:.2}</pointerSpeed>\n\
         \x20     <leftHanded>{}</leftHanded>\n\
         \x20   </device>\n\
         \x20   <device category=\"non-touch\">\n\
         \x20     <naturalScroll>{}</naturalScroll>\n\
         \x20     <pointerSpeed>{:.2}</pointerSpeed>\n\
         \x20     <leftHanded>{}</leftHanded>\n\
         \x20   </device>\n\
         \x20 </libinput>",
        yn(tp_natural),
        yn(tp_tap),
        tp_speed,
        yn(tp_left),
        yn(m_natural),
        m_speed,
        yn(m_left),
    );

    let updated = if let (Some(start), Some(end_rel)) =
        (xml.find("<libinput>"), xml.find("</libinput>"))
    {
        let end = end_rel + "</libinput>".len();
        format!("{}{}{}", &xml[..start], new_block, &xml[end..])
    } else if let Some(close_idx) = xml.rfind("</labwc_config>") {
        format!("{}  {}\n{}", &xml[..close_idx], new_block, &xml[close_idx..])
    } else {
        return;
    };

    if updated != xml && fs::write(&rc_path, updated).is_ok() {
        reconfigure_eon_frame();
    }
}

fn sync_labwc_environment(
    input_sources: Option<&gio::Settings>,
    interface: Option<&gio::Settings>,
) {
    let env_path = xdg_config_home().join("labwc").join("environment");
    if let Some(parent) = env_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let mut layouts: Vec<String> = Vec::new();
    let mut variants: Vec<String> = Vec::new();
    let mut xkb_opts: Vec<String> = Vec::new();

    if let Some(gs) = input_sources {
        let val = gs.value("sources");
        if let Some(entries) = val.get::<Vec<(String, String)>>() {
            for (kind, id) in entries {
                if kind != "xkb" {
                    continue;
                }
                if let Some((lay, var)) = id.split_once('+') {
                    layouts.push(lay.to_string());
                    variants.push(var.to_string());
                } else {
                    layouts.push(id);
                    variants.push(String::new());
                }
            }
        }
        for opt in gs.strv("xkb-options") {
            let s = opt.trim();
            if !s.is_empty() {
                xkb_opts.push(s.to_string());
            }
        }
    }

    if layouts.is_empty() {
        layouts.push("us".to_string());
        layouts.push("ua".to_string());
        variants.push(String::new());
        variants.push(String::new());
    }
    if xkb_opts.is_empty() {
        xkb_opts.push("grp:win_space_toggle".to_string());
    }

    let cursor_theme = interface
        .map(|s| s.string("cursor-theme").to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "breeze_cursors".to_string());
    let cursor_size = interface
        .map(|s| s.int("cursor-size").clamp(16, 64))
        .unwrap_or(20);

    let mut content = String::from("# Auto-synced by EON Surface from GNOME Settings\n");
    content.push_str(&format!("XKB_DEFAULT_LAYOUT={}\n", layouts.join(",")));
    if variants.iter().any(|v| !v.is_empty()) {
        content.push_str(&format!("XKB_DEFAULT_VARIANT={}\n", variants.join(",")));
    }
    content.push_str(&format!("XKB_DEFAULT_OPTIONS={}\n", xkb_opts.join(",")));
    content.push_str(&format!("XCURSOR_THEME={cursor_theme}\n"));
    content.push_str(&format!("XCURSOR_SIZE={cursor_size}\n"));

    let existing = fs::read_to_string(&env_path).unwrap_or_default();
    if existing != content && fs::write(&env_path, content).is_ok() {
        reconfigure_eon_frame();
    }
}

fn sync_labwc_accent(p: eon_core::accent::AccentPalette) {
    let cfg = xdg_config_home();
    let override_path = cfg.join("labwc").join("themerc-override");
    if let Some(parent) = override_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let content = format!(
        "# Auto-synced by EON Surface from Settings accent-color ({})\n\
         menu.items.active.bg.color: {}\n\
         osd.window-switcher.style-thumbnail.item.active.border.color: {}\n",
        p.name, p.hover, p.primary
    );
    let existing = fs::read_to_string(&override_path).unwrap_or_default();
    if existing != content && fs::write(&override_path, content).is_ok() {
        reconfigure_eon_frame();
    }

    // Also sync GTK4/Libadwaita accent CSS so apps pick up all 9 GNOME accent colors
    // even when xdg-desktop-portal-gtk does not publish org.freedesktop.appearance accent-color.
    let gtk4_accent = cfg.join("gtk-4.0").join("accent.css");
    if let Some(parent) = gtk4_accent.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let css = format!(
        "/* Auto-synced by EON Surface from GNOME Settings accent-color ({}) */\n\
         :root {{\n\
             --accent-bg-color: {};\n\
             --accent-fg-color: #ffffff;\n\
         }}\n",
        p.name, p.primary
    );
    let existing_css = fs::read_to_string(&gtk4_accent).unwrap_or_default();
    if existing_css != css {
        let _ = fs::write(&gtk4_accent, css);
    }
}

fn build_ui(app: &adw::Application) {
    if !app.windows().is_empty() {
        return;
    }
    eon_core::init_dark_theme(SURFACE_CSS);
    if let Some(display) = gtk4::gdk::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        theme.add_search_path("/workspace/share/icons");
    }

    let win = Window::builder()
        .application(app)
        .decorated(false)
        .build();
    win.add_css_class("eon-wallpaper-window");

    if gtk4_layer_shell::is_supported() {
        win.init_layer_shell();
        win.set_namespace(Some("eon-surface"));
        win.set_layer(Layer::Background);
        win.set_anchor(Edge::Top, true);
        win.set_anchor(Edge::Bottom, true);
        win.set_anchor(Edge::Left, true);
        win.set_anchor(Edge::Right, true);
        win.set_exclusive_zone(-1);
        win.set_keyboard_mode(KeyboardMode::None);
    }

    let picture = Picture::new();
    picture.set_content_fit(ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_can_target(true);

    let (items_overlay, refresh_items, desktop_monitor) = desktop::build_desktop_items_overlay(app);
    let (drives_overlay, vol_monitor) = drives::build_desktop_drives_overlay();

    // Left-click on empty desktop dismisses open Control Center & Applications Drawer.
    let desktop_click = GestureClick::new();
    desktop_click.set_button(1);
    desktop_click.connect_pressed(|_, _, _, _| {
        eon_core::ipc::send(eon_core::ipc::SOCK_CONTROL, "close");
        eon_core::ipc::send(eon_core::ipc::SOCK_DRAWER, "close");
    });
    picture.add_controller(desktop_click);

    // Right-click on empty desktop opens the EON Obsidian desktop context menu.
    let desktop_rclick = GestureClick::new();
    desktop_rclick.set_button(3);
    let app_ctx = app.clone();
    let pic_ctx = picture.clone();
    let refresh_ctx = Rc::clone(&refresh_items);
    desktop_rclick.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(EventSequenceState::Claimed);
        eon_core::ipc::send(eon_core::ipc::SOCK_CONTROL, "close");
        eon_core::ipc::send(eon_core::ipc::SOCK_DRAWER, "close");
        desktop::show_desktop_context_menu(
            &app_ctx,
            &pic_ctx,
            x.round() as i32,
            y.round() as i32,
            Rc::clone(&refresh_ctx),
        );
    });
    picture.add_controller(desktop_rclick);

    // Event-driven IPC for live desktop refresh and deterministic context menu triggering.
    let app_ipc = app.clone();
    let pic_ipc = picture.clone();
    let refresh_ipc = Rc::clone(&refresh_items);
    eon_core::ipc::listen(eon_core::ipc::SOCK_SURFACE, move |msg| {
        if msg == "refresh" {
            refresh_ipc();
        } else if let Some(coords) = msg.strip_prefix("menu:") {
            let mut parts = coords.split(':');
            let x = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(520);
            let y = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(280);
            desktop::show_desktop_context_menu(&app_ipc, &pic_ipc, x, y, Rc::clone(&refresh_ipc));
        }
    });

    let overlay = Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    overlay.set_child(Some(&picture));
    overlay.add_overlay(&items_overlay);
    overlay.add_overlay(&drives_overlay);
    win.set_child(Some(&overlay));

    // Keep live GSettings handles alive for the lifetime of `eon-surface`.
    let bg_gs = open_settings("org.gnome.desktop.background");
    let tp_gs = open_settings("org.gnome.desktop.peripherals.touchpad");
    let mouse_gs = open_settings("org.gnome.desktop.peripherals.mouse");
    let input_gs = open_settings("org.gnome.desktop.input-sources");
    let iface_gs = open_settings("org.gnome.desktop.interface");

    let apply_wallpaper = {
        let pic = picture.clone();
        let bg_ref = bg_gs.clone();
        move || {
            if let Some(path) = resolve_wallpaper(bg_ref.as_ref()) {
                pic.set_filename(Some(&path));
                persist_wallpaper_hint(&path);
                generate_ambience_blur(&path);
            }
        }
    };
    apply_wallpaper();

    // Live wallpaper updates from GNOME Settings -> Appearance
    if let Some(ref gs) = bg_gs {
        let apply_bg = apply_wallpaper.clone();
        gs.connect_changed(None, move |_, key| {
            if matches!(key, "picture-uri" | "picture-uri-dark") {
                apply_bg();
            }
        });
    }

    // Live Touchpad & Mouse updates from GNOME Settings -> Mouse & Touchpad
    if let Some(ref gs) = tp_gs {
        let tp_c = tp_gs.clone();
        let m_c = mouse_gs.clone();
        gs.connect_changed(None, move |_, key| {
            if matches!(
                key,
                "natural-scroll" | "tap-to-click" | "speed" | "left-handed"
            ) {
                sync_labwc_libinput(tp_c.as_ref(), m_c.as_ref());
            }
        });
    }
    if let Some(ref gs) = mouse_gs {
        let tp_c = tp_gs.clone();
        let m_c = mouse_gs.clone();
        gs.connect_changed(None, move |_, key| {
            if matches!(key, "natural-scroll" | "speed" | "left-handed") {
                sync_labwc_libinput(tp_c.as_ref(), m_c.as_ref());
            }
        });
    }

    // Live Keyboard layouts & Cursor updates from GNOME Settings -> Keyboard / Appearance
    if let Some(ref gs) = input_gs {
        let in_c = input_gs.clone();
        let if_c = iface_gs.clone();
        gs.connect_changed(None, move |_, key| {
            if matches!(key, "sources" | "xkb-options") {
                sync_labwc_environment(in_c.as_ref(), if_c.as_ref());
            }
        });
    }
    if let Some(ref gs) = iface_gs {
        let in_c = input_gs.clone();
        let if_c = iface_gs.clone();
        gs.connect_changed(None, move |s, key| {
            if matches!(key, "cursor-theme" | "cursor-size") {
                sync_labwc_environment(in_c.as_ref(), if_c.as_ref());
            } else if key == "accent-color" {
                let pal = eon_core::accent::palette_for(s.string("accent-color").as_str());
                sync_labwc_accent(pal);
            }
        });
    }

    // Keep settings & volume monitor objects rooted so signal handlers remain connected.
    let keepers: Rc<RefCell<Vec<gio::Settings>>> = Rc::new(RefCell::new(
        [bg_gs, tp_gs, mouse_gs, input_gs, iface_gs]
            .into_iter()
            .flatten()
            .collect(),
    ));
    let vol_keeper: Rc<RefCell<Option<gio::VolumeMonitor>>> = Rc::new(RefCell::new(Some(vol_monitor)));
    let dir_keeper: Rc<RefCell<Option<gio::FileMonitor>>> = Rc::new(RefCell::new(desktop_monitor));
    win.connect_destroy(move |_| {
        keepers.borrow_mut().clear();
        vol_keeper.borrow_mut().take();
        dir_keeper.borrow_mut().take();
    });

    win.present();
}

fn main() -> glib::ExitCode {
    let Some(_instance_lock) = eon_core::ipc::acquire_single_instance("eon-surface") else {
        return glib::ExitCode::SUCCESS;
    };

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
