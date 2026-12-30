use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gtk4::gdk;
use gtk4::gdk_pixbuf::{InterpType, Pixbuf};
use gtk4::{gio, glib};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DropDown, FileDialog, FileFilter, Label, MediaFile, MediaStream,
    Orientation, Overflow, StringList, Video,
};
use libadwaita as adw;

use crate::i18n::tr;
use super::{
    gsettings_get, gsettings_set, make_card, make_group_title, make_info_row, make_page_container,
    make_row_with_widget, make_switch_row, run_cmd, run_cmd_status, spawn_detached,
};

pub fn build_datetime_panel() -> GtkBox {
    let page = make_page_container();

    page.append(&make_group_title("Clock & Format"));

    let now_str = glib::DateTime::now_local()
        .and_then(|dt| dt.format("%H:%M:%S · %A, %d %B %Y"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "—".to_string());
    let clock_pill = Label::new(Some(&now_str));
    clock_pill.add_css_class("eon-pill-accent");

    let clock_fmt = gsettings_get("org.gnome.desktop.interface", "clock-format")
        .unwrap_or_else(|| "24h".to_string());
    let show_sec = gsettings_get("org.gnome.desktop.interface", "clock-show-seconds")
        .map(|v| v == "true")
        .unwrap_or(false);

    let tz_list = [
        "Europe/Kyiv",
        "Europe/Warsaw",
        "Europe/Berlin",
        "Europe/London",
        "Europe/Paris",
        "Europe/Stockholm",
        "Europe/Helsinki",
        "Europe/Bucharest",
        "Europe/Budapest",
        "America/New_York",
        "UTC",
    ];
    let cur_tz = fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| p.to_str().map(|s| s.to_string()))
        .and_then(|s| s.split("zoneinfo/").nth(1).map(|z| z.to_string()))
        .or_else(|| std::env::var("TZ").ok())
        .unwrap_or_else(|| "Europe/Kyiv".to_string());
    let tz_idx = tz_list.iter().position(|&z| z == cur_tz).unwrap_or(0) as u32;

    let tz_dd = DropDown::new(Some(StringList::new(&tz_list)), gtk4::Expression::NONE);
    tz_dd.set_selected(tz_idx);

    let status_lbl = Label::new(None);
    status_lbl.set_halign(Align::Start);
    status_lbl.set_margin_top(6);

    let st_tz = status_lbl.clone();
    tz_dd.connect_selected_notify(move |dd| {
        if let Some(&tz) = tz_list.get(dd.selected() as usize) {
            match run_cmd_status("timedatectl", &["set-timezone", tz]) {
                Ok(_) => {
                    st_tz.remove_css_class("eon-status-err");
                    st_tz.add_css_class("eon-status-ok");
                    st_tz.set_text(&format!("Timezone set to {tz}."));
                }
                Err(_) => {
                    st_tz.remove_css_class("eon-status-ok");
                    st_tz.add_css_class("eon-status-err");
                    st_tz.set_text(&format!("Timezone change ({tz}) requires active timedated service."));
                }
            }
        }
    });

    let rows = vec![
        make_row_with_widget("Current Local Time", None, &clock_pill),
        make_switch_row("24-Hour Clock", None, clock_fmt != "12h", |is_24| {
            gsettings_set(
                "org.gnome.desktop.interface",
                "clock-format",
                if is_24 { "'24h'" } else { "'12h'" },
            );
        }),
        make_switch_row("Show Seconds", None, show_sec, |on| {
            gsettings_set(
                "org.gnome.desktop.interface",
                "clock-show-seconds",
                if on { "true" } else { "false" },
            );
        }),
        make_row_with_widget("Time Zone", Some(&format!("Active: {cur_tz}")), &tz_dd),
    ];

    page.append(&make_card(rows));
    page.append(&status_lbl);
    page
}

fn resolve_current_avatar(user: &str, home: &str) -> Option<PathBuf> {
    let candidates = [
        PathBuf::from(home).join(".face"),
        PathBuf::from("/var/lib/AccountsService/icons").join(user),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn load_avatar_texture(path: &Path) -> Option<gdk::Texture> {
    gdk::Texture::from_filename(path).ok()
}

fn save_user_avatar(src: &Path, home: &str) -> Result<PathBuf, String> {
    let pb = Pixbuf::from_file(src).map_err(|e| format!("Failed to read image: {e}"))?;
    let w = pb.width();
    let h = pb.height();
    let side = w.min(h).max(1);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    let cropped = pb.new_subpixbuf(x, y, side, side);
    let scaled = cropped
        .scale_simple(256, 256, InterpType::Bilinear)
        .ok_or_else(|| "Failed to scale avatar".to_string())?;

    let face_path = PathBuf::from(home).join(".face");
    scaled
        .savev(&face_path, "png", &[])
        .map_err(|e| format!("Failed to write ~/.face: {e}"))?;
    let _ = fs::set_permissions(&face_path, fs::Permissions::from_mode(0o644));

    // Notify AccountsService over system D-Bus so eon-greeter shows the new avatar on login/lock.
    let uid = run_cmd("id", &["-u"]).unwrap_or_default().trim().to_string();
    if !uid.is_empty() {
        let obj_path = format!("/org/freedesktop/Accounts/User{uid}");
        let face_str = face_path.to_string_lossy().to_string();
        let _ = Command::new("gdbus")
            .args([
                "call",
                "--system",
                "--dest",
                "org.freedesktop.Accounts",
                "--object-path",
                &obj_path,
                "--method",
                "org.freedesktop.Accounts.User.SetIconFile",
                &face_str,
            ])
            .status();
    }

    Ok(face_path)
}

fn remove_user_avatar(home: &str) {
    let face_path = PathBuf::from(home).join(".face");
    let _ = fs::remove_file(&face_path);
    let uid = run_cmd("id", &["-u"]).unwrap_or_default().trim().to_string();
    if !uid.is_empty() {
        let obj_path = format!("/org/freedesktop/Accounts/User{uid}");
        let _ = Command::new("gdbus")
            .args([
                "call",
                "--system",
                "--dest",
                "org.freedesktop.Accounts",
                "--object-path",
                &obj_path,
                "--method",
                "org.freedesktop.Accounts.User.SetIconFile",
                "",
            ])
            .status();
    }
}

pub fn build_users_panel() -> GtkBox {
    let page = make_page_container();
    page.append(&make_group_title("Current Account"));

    let user = std::env::var("USER").unwrap_or_else(|_| "eon".to_string());
    let home = std::env::var("HOME").unwrap_or_else(|_| format!("/home/{user}"));
    let groups = run_cmd("id", &["-Gn"]).unwrap_or_default().trim().to_string();
    let hostname = fs::read_to_string("/etc/hostname")
        .unwrap_or_else(|_| "eon-os".to_string())
        .trim()
        .to_string();

    let avatar = adw::Avatar::new(64, Some(&user), true);
    if let Some(existing) = resolve_current_avatar(&user, &home)
        && let Some(tex) = load_avatar_texture(&existing)
    {
        avatar.set_custom_image(Some(&tex));
    }

    let status_lbl = Label::new(None);
    status_lbl.set_halign(Align::Start);
    status_lbl.set_margin_top(6);

    let actions = GtkBox::new(Orientation::Horizontal, 10);
    let change_btn = Button::with_label(tr("Change Avatar…"));
    change_btn.add_css_class("eon-btn-primary");

    let remove_btn = Button::with_label(tr("Remove"));
    remove_btn.add_css_class("eon-btn");
    remove_btn.set_sensitive(resolve_current_avatar(&user, &home).is_some());

    {
        let av = avatar.clone();
        let st = status_lbl.clone();
        let rm = remove_btn.clone();
        let home_c = home.clone();
        change_btn.connect_clicked(move |btn| {
            let filter = FileFilter::new();
            filter.set_name(Some(tr("Images")));
            filter.add_mime_type("image/png");
            filter.add_mime_type("image/jpeg");
            filter.add_mime_type("image/webp");
            filter.add_mime_type("image/svg+xml");

            let filters = gio::ListStore::new::<FileFilter>();
            filters.append(&filter);

            let dialog = FileDialog::builder()
                .title(tr("Change Avatar…"))
                .modal(true)
                .filters(&filters)
                .default_filter(&filter)
                .build();

            let parent = btn.root().and_then(|r| r.downcast::<gtk4::Window>().ok());
            let av_c = av.clone();
            let st_c = st.clone();
            let rm_c = rm.clone();
            let home_inner = home_c.clone();
            dialog.open(parent.as_ref(), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res
                    && let Some(src_path) = file.path()
                {
                    match save_user_avatar(&src_path, &home_inner) {
                        Ok(saved) => {
                            if let Some(tex) = load_avatar_texture(&saved) {
                                av_c.set_custom_image(Some(&tex));
                            }
                            rm_c.set_sensitive(true);
                            st_c.remove_css_class("eon-status-err");
                            st_c.add_css_class("eon-status-ok");
                            st_c.set_text(tr("Avatar updated."));
                        }
                        Err(err) => {
                            st_c.remove_css_class("eon-status-ok");
                            st_c.add_css_class("eon-status-err");
                            st_c.set_text(&err);
                        }
                    }
                }
            });
        });
    }

    {
        let av = avatar.clone();
        let st = status_lbl.clone();
        let rm = remove_btn.clone();
        let home_c = home.clone();
        remove_btn.connect_clicked(move |_| {
            remove_user_avatar(&home_c);
            av.set_custom_image(None::<&gdk::Paintable>);
            rm.set_sensitive(false);
            st.remove_css_class("eon-status-err");
            st.add_css_class("eon-status-ok");
            st.set_text(tr("Avatar removed."));
        });
    }

    actions.append(&remove_btn);
    actions.append(&change_btn);

    let profile_row = make_row_with_widget(&user, Some(&format!("Home: {home}")), &avatar);
    let avatar_row = make_row_with_widget(
        "Profile Picture",
        Some("Shown on the lock screen and login screen"),
        &actions,
    );

    let rows = vec![
        profile_row,
        avatar_row,
        make_info_row("Hostname", &hostname),
        make_info_row("Groups", if groups.is_empty() { "users" } else { &groups }),
    ];
    page.append(&make_card(rows));
    page.append(&status_lbl);

    page
}

fn read_os_name() -> String {
    if let Ok(raw) = fs::read_to_string("/etc/os-release") {
        for line in raw.lines() {
            if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                let clean = val.trim().trim_matches('"');
                if !clean.is_empty() && !clean.to_ascii_lowercase().starts_with("alpine") {
                    return clean.to_string();
                }
            }
        }
    }
    "EON OS".to_string()
}

fn read_cpu_model() -> String {
    if let Ok(raw) = fs::read_to_string("/proc/cpuinfo") {
        let mut model = String::new();
        let mut cores = 0usize;
        for line in raw.lines() {
            if line.starts_with("model name")
                && let Some((_, v)) = line.split_once(':')
            {
                if model.is_empty() {
                    model = v.trim().to_string();
                }
                cores += 1;
            }
        }
        if !model.is_empty() {
            return format!("{model} ({cores} threads)");
        }
    }
    "Unknown CPU".to_string()
}

fn read_memory_gb() -> String {
    if let Ok(raw) = fs::read_to_string("/proc/meminfo") {
        for line in raw.lines() {
            if line.starts_with("MemTotal:")
                && let Some(kb) = line.split_whitespace().nth(1).and_then(|s| s.parse::<f64>().ok())
            {
                return format!("{:.1} GiB", kb / (1024.0 * 1024.0));
            }
        }
    }
    "Unknown".to_string()
}

fn read_disk_root() -> String {
    run_cmd("df", &["-h", "/"])
        .and_then(|s| {
            let line = s.lines().nth(1)?;
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() >= 5 {
                Some(format!("{} used of {} ({})", p[2], p[1], p[4]))
            } else {
                None
            }
        })
        .unwrap_or_else(|| "Unknown".to_string())
}

fn read_last_ota_sync() -> String {
    if let Ok(raw) = fs::read_to_string("/var/lib/eon-update/state") {
        for line in raw.lines() {
            if let Some(val) = line.strip_prefix("EON_LAST_SYNC=") {
                let clean = val.trim().trim_matches('\'').trim_matches('"');
                if !clean.is_empty() && clean != "unknown" {
                    return clean.replace('T', " ").trim_end_matches('Z').to_string();
                }
            }
        }
    }
    tr("Monthly update schedule").to_string()
}

#[derive(Debug, PartialEq, Eq)]
enum UpdateCheckResult {
    UpToDate,
    UpdatesAvailable(Vec<String>),
    Offline,
}

fn parse_update_check_output(out: &str) -> UpdateCheckResult {
    let mut items: Vec<String> = Vec::new();
    let mut section = "";
    let mut saw_offline = false;

    for raw_line in out.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("Alpine apk pending updates:") {
            section = "apk";
            continue;
        }
        if line.starts_with("Flatpak pending updates:") {
            section = "flatpak";
            continue;
        }
        if line.contains("unreachable (offline)") {
            saw_offline = true;
            continue;
        }
        if line.contains("UPDATE AVAILABLE") {
            let label = if line.contains("EONos") {
                "EON OS"
            } else if line.contains("EON Shell") {
                "EON Shell"
            } else if line.contains("EON Connect") {
                "EON Connect"
            } else if line.contains("EON Music") {
                "EON Music"
            } else {
                "EON OS"
            };
            if !items.iter().any(|s| s == label) {
                items.push(label.to_string());
            }
            continue;
        }
        match section {
            "apk" => {
                if (line.contains("Upgrading ") || line.contains("Installing "))
                    && !items.iter().any(|s| s == "Alpine")
                {
                    items.push("Alpine".to_string());
                }
            }
            "flatpak" => {
                if !line.starts_with("Press Enter")
                    && !line.starts_with("[eon-update]")
                    && !items.iter().any(|s| s == "Flatpak")
                {
                    items.push("Flatpak".to_string());
                }
            }
            _ => {}
        }
    }

    if !items.is_empty() {
        UpdateCheckResult::UpdatesAvailable(items)
    } else if saw_offline {
        UpdateCheckResult::Offline
    } else {
        UpdateCheckResult::UpToDate
    }
}

fn resolve_overview_video_from(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
}

pub fn find_overview_video_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(val) = std::env::var_os("EON_OVERVIEW_VIDEO")
        && !val.is_empty()
    {
        candidates.push(PathBuf::from(val));
    }
    candidates.push(PathBuf::from("/usr/share/eon/videos/eon-shell-overview.mp4"));
    candidates.push(PathBuf::from("/workspace/assets/eon-shell-overview.mp4"));
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..4 {
            let Some(dir) = cur else {
                break;
            };
            candidates.push(dir.join("assets/eon-shell-overview.mp4"));
            cur = dir.parent();
        }
    }
    candidates.push(PathBuf::from("assets/eon-shell-overview.mp4"));
    resolve_overview_video_from(&candidates)
}

fn open_overview_video(path: &Path) {
    let path_str = path.to_string_lossy().to_string();
    if Command::new("showtime")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_err()
    {
        spawn_detached("xdg-open", &[&path_str]);
    }
}

fn build_overview_video_card(video_path: &Path) -> GtkBox {
    let video_wrap = GtkBox::new(Orientation::Vertical, 0);
    video_wrap.add_css_class("eon-overview-video-wrap");

    let frame = GtkBox::new(Orientation::Vertical, 0);
    frame.add_css_class("eon-overview-video-frame");
    frame.set_overflow(Overflow::Hidden);
    frame.set_hexpand(true);

    let media = MediaFile::for_filename(video_path);
    media.set_muted(true);
    media.set_loop(true);

    let video = Video::new();
    video.add_css_class("eon-overview-video");
    video.set_media_stream(Some(&media));
    video.set_autoplay(true);
    video.set_loop(true);
    video.set_hexpand(true);
    video.set_vexpand(false);
    video.set_size_request(-1, 378);

    {
        let m_play = media.clone();
        video.connect_map(move |_| m_play.play());
    }
    {
        let m_pause = media.clone();
        video.connect_unmap(move |_| m_pause.pause());
    }
    video.connect_destroy(|v| {
        v.set_media_stream(None::<&MediaStream>);
    });

    frame.append(&video);
    video_wrap.append(&frame);

    let open_btn = Button::with_label(tr("Open in Player"));
    open_btn.add_css_class("eon-btn");
    let path_owned = video_path.to_path_buf();
    open_btn.connect_clicked(move |_| open_overview_video(&path_owned));

    let action_row = make_row_with_widget(
        "Interactive Shell Tour",
        Some("Dock, app launcher, control center, smart window corners, tiling, and workspaces"),
        &open_btn,
    );

    make_card(vec![video_wrap, action_row])
}

pub fn build_tutorial_panel() -> GtkBox {
    let page = make_page_container();
    page.append(&make_group_title("EON Shell Overview"));

    if let Some(video_path) = find_overview_video_path() {
        page.append(&build_overview_video_card(&video_path));
    } else {
        let web_btn = Button::with_label(tr("Watch Online"));
        web_btn.add_css_class("eon-btn-primary");
        web_btn.connect_clicked(|_| {
            spawn_detached("xdg-open", &["https://alkansius.github.io/EONos/#tour"]);
        });
        page.append(&make_card(vec![make_row_with_widget(
            "Overview video is not downloaded yet",
            Some("Run Update System to sync the offline EON Shell video walkthrough"),
            &web_btn,
        )]));
    }

    page
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SecureBootState {
    Active,
    ReadyToReboot,
    SetupMode,
    NeedSetupMode,
    BiosOnly,
    LiveSession,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SecureBootInfo {
    state: SecureBootState,
    uki_kver: String,
    last_signed: String,
    keys_enrolled: bool,
    can_reboot_uefi: bool,
}

fn parse_secureboot_kv(raw: &str) -> SecureBootInfo {
    let mut state_str = "";
    let mut uki_kver = String::new();
    let mut last_signed = String::new();
    let mut keys_enrolled = false;
    let mut can_reboot_uefi = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "STATE" => state_str = v.trim(),
                "UKI_KVER" => uki_kver = v.trim().to_string(),
                "LAST_SIGNED" => last_signed = v.trim().to_string(),
                "KEYS_ENROLLED" => keys_enrolled = v.trim() == "1",
                "CAN_REBOOT_UEFI" => can_reboot_uefi = v.trim() == "1",
                _ => {}
            }
        }
    }

    let state = match state_str {
        "active" => SecureBootState::Active,
        "ready_to_reboot" => SecureBootState::ReadyToReboot,
        "setup_mode" => SecureBootState::SetupMode,
        "bios_only" => SecureBootState::BiosOnly,
        "live_session" => SecureBootState::LiveSession,
        _ => SecureBootState::NeedSetupMode,
    };

    SecureBootInfo {
        state,
        uki_kver,
        last_signed,
        keys_enrolled,
        can_reboot_uefi,
    }
}

fn read_efivar_flag_fs(name: &str) -> bool {
    let path = format!("/sys/firmware/efi/efivars/{name}-8be4df61-93ca-11d2-aa0d-00e098032b8c");
    fs::read(path)
        .ok()
        .and_then(|bytes| bytes.get(4).copied())
        .map(|b| b == 1)
        .unwrap_or(false)
}

fn read_can_reboot_uefi_fs() -> bool {
    let path = "/sys/firmware/efi/efivars/OsIndicationsSupported-8be4df61-93ca-11d2-aa0d-00e098032b8c";
    fs::read(path)
        .ok()
        .and_then(|bytes| bytes.get(4).copied())
        .map(|b| (b & 1) != 0)
        .unwrap_or(false)
}

fn read_secureboot_info() -> SecureBootInfo {
    if let Some(out) = run_cmd("eon-secureboot", &["status", "--kv"])
        && !out.trim().is_empty()
    {
        return parse_secureboot_kv(&out);
    }

    let uefi = Path::new("/sys/firmware/efi").is_dir();
    let installed = Path::new("/etc/eon-installed").is_file()
        || (Path::new("/etc/alpine-release").is_file()
            && !Path::new("/usr/share/applications/eon-installer.desktop").is_file());
    let sb = if uefi { read_efivar_flag_fs("SecureBoot") } else { false };
    let setup = if uefi { read_efivar_flag_fs("SetupMode") } else { false };
    let can_reboot_uefi = if uefi { read_can_reboot_uefi_fs() } else { false };

    let mut configured = false;
    let mut keys_enrolled = false;
    let mut uki_kver = String::new();
    let mut last_signed = String::new();

    if let Ok(raw) = fs::read_to_string("/var/lib/eon-secureboot/state") {
        for line in raw.lines() {
            if let Some((k, v)) = line.trim().split_once('=') {
                match k.trim() {
                    "EON_SB_ENABLED" => configured = v.trim() == "1",
                    "EON_SB_KEYS_ENROLLED" => keys_enrolled = v.trim() == "1",
                    "EON_SB_UKI_KVER" => uki_kver = v.trim().to_string(),
                    "EON_SB_LAST_SIGNED" => last_signed = v.trim().to_string(),
                    _ => {}
                }
            }
        }
    }

    let state = if !uefi {
        SecureBootState::BiosOnly
    } else if !installed {
        SecureBootState::LiveSession
    } else if sb && configured {
        SecureBootState::Active
    } else if configured && keys_enrolled && !sb {
        SecureBootState::ReadyToReboot
    } else if setup {
        SecureBootState::SetupMode
    } else {
        SecureBootState::NeedSetupMode
    };

    SecureBootInfo {
        state,
        uki_kver,
        last_signed,
        keys_enrolled,
        can_reboot_uefi,
    }
}

fn sb_pill_label(state: SecureBootState) -> (&'static str, bool) {
    match state {
        SecureBootState::Active => (tr("Active"), true),
        SecureBootState::ReadyToReboot => (tr("Ready"), true),
        SecureBootState::SetupMode => (tr("Setup Mode"), true),
        SecureBootState::NeedSetupMode => (tr("Disabled"), false),
        SecureBootState::BiosOnly => (tr("BIOS Mode"), false),
        SecureBootState::LiveSession => (tr("Live USB"), false),
    }
}

fn sb_status_subtitle(state: SecureBootState) -> &'static str {
    match state {
        SecureBootState::Active => {
            tr("UEFI Secure Boot is enforced with your EON OS keys and signed UKI")
        }
        SecureBootState::ReadyToReboot => {
            tr("Keys enrolled and UKI signed — reboot and enable Secure Boot in UEFI")
        }
        SecureBootState::SetupMode => {
            tr("UEFI is in Setup Mode — click Enable to create keys, sign UKI, and enroll")
        }
        SecureBootState::NeedSetupMode => {
            tr("Clear Secure Boot keys in UEFI/BIOS (Setup Mode), then click Enable")
        }
        SecureBootState::BiosOnly => {
            tr("Legacy BIOS detected — Secure Boot requires UEFI firmware")
        }
        SecureBootState::LiveSession => {
            tr("Install EON OS to disk first to configure Secure Boot")
        }
    }
}

fn sb_keys_subtitle(info: &SecureBootInfo) -> String {
    if matches!(
        info.state,
        SecureBootState::Active | SecureBootState::ReadyToReboot
    ) && !info.uki_kver.is_empty()
    {
        if !info.last_signed.is_empty() {
            format!("{} · {}", info.uki_kver, info.last_signed)
        } else {
            info.uki_kver.clone()
        }
    } else {
        tr("Automatic UKI & Limine signing with sbctl on every kernel update").to_string()
    }
}

fn make_dynamic_row(title: &str, subtitle: &str, trailing: &impl IsA<gtk4::Widget>) -> (GtkBox, Label) {
    let row = GtkBox::new(Orientation::Horizontal, 14);
    row.add_css_class("eon-row");
    row.set_valign(Align::Center);

    let text_col = GtkBox::new(Orientation::Vertical, 2);
    text_col.set_hexpand(true);
    text_col.set_valign(Align::Center);

    let t = Label::new(Some(tr(title)));
    t.add_css_class("eon-row-title");
    t.set_halign(Align::Start);
    t.set_wrap(true);
    text_col.append(&t);

    let s = Label::new(Some(subtitle));
    s.add_css_class("eon-row-sub");
    s.set_halign(Align::Start);
    s.set_wrap(true);
    text_col.append(&s);

    row.append(&text_col);
    trailing.set_valign(Align::Center);
    row.append(trailing);
    (row, s)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepPhase {
    Done,
    Active,
    Pending,
}

fn sb_step_phase(state: SecureBootState, step: u8) -> StepPhase {
    match state {
        SecureBootState::Active => StepPhase::Done,
        SecureBootState::ReadyToReboot => match step {
            1..=3 => StepPhase::Done,
            4 => StepPhase::Active,
            _ => StepPhase::Pending,
        },
        SecureBootState::SetupMode => match step {
            1..=2 => StepPhase::Done,
            3 => StepPhase::Active,
            _ => StepPhase::Pending,
        },
        SecureBootState::NeedSetupMode => match step {
            1..=2 => StepPhase::Active,
            _ => StepPhase::Pending,
        },
        SecureBootState::BiosOnly | SecureBootState::LiveSession => StepPhase::Pending,
    }
}

const SB_GUIDE_STEPS: &[&str] = &[
    "Reboot into UEFI/BIOS setup (F10, F2, or Del) and open Security → Secure Boot.",
    "Disable Sure Start key protection (if present), clear Secure Boot keys (Setup Mode), save, and boot into EON OS.",
    "Click «Enable Secure Boot» above — EON OS will create keys, sign UKI + Limine, and enroll them.",
    "Reboot into UEFI/BIOS again and turn Secure Boot ON — future kernel updates re-sign automatically.",
];

fn spawn_secureboot_terminal(subcmd: &str) {
    let script = format!(
        "if [ ! -x /usr/bin/eon-secureboot ]; then \
            echo '[EON OS] Installing Secure Boot tools via eon-update...'; \
            eon-update --no-flatpak --no-apk --force || {{ printf '\\nPress Enter to close... '; read -r _ || true; exit 1; }}; \
         fi; \
         exec /usr/bin/eon-secureboot {subcmd} --pause"
    );
    spawn_detached("ptyxis", &["--title=EON OS Secure Boot", "--", "sh", "-c", &script]);
}

fn build_secureboot_section() -> (Label, GtkBox) {
    let title = make_group_title("Secure Boot");
    let info = read_secureboot_info();
    let state_cell = Rc::new(Cell::new(info.state));

    let sb_pill = Label::new(None);
    let (sb_status_row, sb_status_sub) =
        make_dynamic_row("UEFI Secure Boot", sb_status_subtitle(info.state), &sb_pill);

    let sb_actions = GtkBox::new(Orientation::Horizontal, 8);
    let refresh_btn = Button::with_label(tr("Refresh"));
    refresh_btn.add_css_class("eon-btn");

    let uefi_btn = Button::with_label(tr("UEFI Setup"));
    uefi_btn.add_css_class("eon-btn");

    let disable_btn = Button::with_label(tr("Disable"));
    disable_btn.add_css_class("eon-btn-danger");

    let primary_btn = Button::with_label(tr("Enable Secure Boot"));
    primary_btn.add_css_class("eon-btn-primary");

    sb_actions.append(&refresh_btn);
    sb_actions.append(&uefi_btn);
    sb_actions.append(&disable_btn);
    sb_actions.append(&primary_btn);

    let (sb_keys_row, sb_keys_sub) = make_dynamic_row(
        "Keys & Unified Kernel Image",
        &sb_keys_subtitle(&info),
        &sb_actions,
    );

    let sb_guide_row = GtkBox::new(Orientation::Vertical, 6);
    sb_guide_row.add_css_class("eon-sb-guide");

    let guide_title = Label::new(Some(tr("How to Activate Secure Boot")));
    guide_title.add_css_class("eon-sb-guide-title");
    guide_title.set_halign(Align::Start);
    sb_guide_row.append(&guide_title);

    let mut step_widgets: Vec<(u8, Label, Label)> = Vec::with_capacity(SB_GUIDE_STEPS.len());
    for (idx, step_key) in SB_GUIDE_STEPS.iter().enumerate() {
        let step_num = (idx + 1) as u8;
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.set_valign(Align::Start);

        let num_lbl = Label::new(Some(&step_num.to_string()));
        num_lbl.add_css_class("eon-sb-step-num");
        num_lbl.set_halign(Align::Center);
        num_lbl.set_valign(Align::Start);
        num_lbl.set_width_chars(2);
        num_lbl.set_xalign(0.5);

        let text_lbl = Label::new(Some(tr(step_key)));
        text_lbl.add_css_class("eon-sb-step-text");
        text_lbl.set_halign(Align::Start);
        text_lbl.set_xalign(0.0);
        text_lbl.set_valign(Align::Center);
        text_lbl.set_wrap(true);
        text_lbl.set_hexpand(true);

        row.append(&num_lbl);
        row.append(&text_lbl);
        sb_guide_row.append(&row);
        step_widgets.push((step_num, num_lbl, text_lbl));
    }

    let apply_ui = Rc::new({
        let pill = sb_pill.clone();
        let st_sub = sb_status_sub.clone();
        let k_sub = sb_keys_sub.clone();
        let u_btn = uefi_btn.clone();
        let p_btn = primary_btn.clone();
        let d_btn = disable_btn.clone();
        let cell = state_cell.clone();
        move |cur: &SecureBootInfo| {
            cell.set(cur.state);
            let (pill_text, accent) = sb_pill_label(cur.state);
            pill.set_text(pill_text);
            pill.remove_css_class("eon-pill-accent");
            pill.remove_css_class("eon-pill-muted");
            pill.add_css_class(if accent {
                "eon-pill-accent"
            } else {
                "eon-pill-muted"
            });

            st_sub.set_text(sb_status_subtitle(cur.state));
            k_sub.set_text(&sb_keys_subtitle(cur));

            for (step_num, num_lbl, text_lbl) in &step_widgets {
                num_lbl.remove_css_class("eon-sb-step-num-active");
                num_lbl.remove_css_class("eon-sb-step-num-done");
                text_lbl.remove_css_class("eon-sb-step-text-active");
                match sb_step_phase(cur.state, *step_num) {
                    StepPhase::Done => {
                        num_lbl.set_text("✓");
                        num_lbl.add_css_class("eon-sb-step-num-done");
                    }
                    StepPhase::Active => {
                        num_lbl.set_text(&step_num.to_string());
                        num_lbl.add_css_class("eon-sb-step-num-active");
                        text_lbl.add_css_class("eon-sb-step-text-active");
                    }
                    StepPhase::Pending => {
                        num_lbl.set_text(&step_num.to_string());
                    }
                }
            }

            u_btn.set_visible(
                cur.can_reboot_uefi
                    && matches!(
                        cur.state,
                        SecureBootState::NeedSetupMode | SecureBootState::ReadyToReboot
                    ),
            );

            match cur.state {
                SecureBootState::Active | SecureBootState::ReadyToReboot => {
                    p_btn.set_label(tr("Re-sign Bootloader"));
                    p_btn.set_sensitive(true);
                    d_btn.set_visible(true);
                }
                SecureBootState::SetupMode | SecureBootState::NeedSetupMode => {
                    p_btn.set_label(tr("Enable Secure Boot"));
                    p_btn.set_sensitive(true);
                    d_btn.set_visible(false);
                }
                SecureBootState::BiosOnly | SecureBootState::LiveSession => {
                    p_btn.set_label(tr("Enable Secure Boot"));
                    p_btn.set_sensitive(false);
                    d_btn.set_visible(false);
                }
            }
        }
    });
    apply_ui(&info);

    let start_sb_poller = {
        let apply_rc = Rc::clone(&apply_ui);
        let pill_weak = sb_pill.downgrade();
        let cell_c = Rc::clone(&state_cell);
        move || {
            let initial_state = cell_c.get();
            let ticks = Rc::new(Cell::new(0u32));
            let apply_p = Rc::clone(&apply_rc);
            let pw = pill_weak.clone();
            glib::timeout_add_local(Duration::from_secs(2), move || {
                let Some(pill_w) = pw.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if !pill_w.is_mapped() {
                    return glib::ControlFlow::Break;
                }
                let n = ticks.get() + 1;
                ticks.set(n);
                let fresh = read_secureboot_info();
                apply_p(&fresh);
                if fresh.state != initial_state || n >= 45 {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    };

    {
        let apply_c = Rc::clone(&apply_ui);
        refresh_btn.connect_clicked(move |_| {
            let fresh = read_secureboot_info();
            apply_c(&fresh);
        });
    }
    uefi_btn.connect_clicked(|_| {
        spawn_secureboot_terminal("reboot-uefi");
    });
    {
        let cell_c = state_cell;
        let poll_c = start_sb_poller.clone();
        primary_btn.connect_clicked(move |_| {
            let subcmd = match cell_c.get() {
                SecureBootState::Active | SecureBootState::ReadyToReboot => "sync",
                _ => "enable",
            };
            spawn_secureboot_terminal(subcmd);
            poll_c();
        });
    }
    {
        let poll_c = start_sb_poller;
        disable_btn.connect_clicked(move |_| {
            spawn_secureboot_terminal("disable");
            poll_c();
        });
    }

    (title, make_card(vec![sb_status_row, sb_keys_row, sb_guide_row]))
}

pub fn build_system_panel() -> GtkBox {
    let page = make_page_container();

    page.append(&make_group_title("System Updates"));
    let last_sync = read_last_ota_sync();

    let update_btn = Button::with_label(tr("Update System"));
    update_btn.add_css_class("eon-btn-primary");

    let status_lbl = Label::new(None);
    status_lbl.add_css_class("eon-row-sub");
    status_lbl.set_halign(Align::Start);
    status_lbl.set_wrap(true);
    status_lbl.set_margin_top(6);
    status_lbl.set_visible(false);

    {
        let st_c = status_lbl.clone();
        update_btn.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            btn.set_label(tr("Checking…"));
            st_c.remove_css_class("eon-status-err");
            st_c.add_css_class("eon-status-ok");
            st_c.set_text(tr("Checking for updates…"));
            st_c.set_visible(true);

            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let res = run_cmd("eon-update", &["--check"]);
                let _ = tx.send(res);
            });

            let btn_c = btn.clone();
            let st_done = st_c.clone();
            glib::timeout_add_local(Duration::from_millis(120), move || {
                if let Ok(res) = rx.try_recv() {
                    btn_c.set_sensitive(true);
                    btn_c.set_label(tr("Update System"));
                    match res {
                        Some(out) => match parse_update_check_output(&out) {
                            UpdateCheckResult::UpdatesAvailable(items) => {
                                st_done.remove_css_class("eon-status-err");
                                st_done.add_css_class("eon-status-ok");
                                st_done.set_text(&format!(
                                    "{} ({})",
                                    tr("Updates found — installing…"),
                                    items.join(", ")
                                ));
                                spawn_detached(
                                    "ptyxis",
                                    &["--title=EON OS Update", "--", "eon-update", "--pause"],
                                );
                            }
                            UpdateCheckResult::UpToDate => {
                                st_done.remove_css_class("eon-status-err");
                                st_done.add_css_class("eon-status-ok");
                                st_done.set_text(tr("Your system is up to date"));
                            }
                            UpdateCheckResult::Offline => {
                                st_done.remove_css_class("eon-status-ok");
                                st_done.add_css_class("eon-status-err");
                                st_done.set_text(tr("Unable to check for updates (offline)"));
                            }
                        },
                        None => {
                            st_done.remove_css_class("eon-status-ok");
                            st_done.add_css_class("eon-status-err");
                            st_done.set_text(tr("Unable to check for updates"));
                        }
                    }
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        });
    }

    page.append(&make_card(vec![
        make_info_row("Last Sync", &last_sync),
        make_row_with_widget(
            "EON OS OTA Update",
            Some("Manual & monthly full updates for EON Shell, Alpine packages, and Flatpak apps"),
            &update_btn,
        ),
    ]));
    page.append(&status_lbl);

    let (sb_title, sb_card) = build_secureboot_section();
    page.append(&sb_title);
    page.append(&sb_card);

    page.append(&make_group_title("About This Device"));
    let os_name = read_os_name();
    let kernel = run_cmd("uname", &["-sr"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "Linux".to_string());
    let cpu = read_cpu_model();
    let mem = read_memory_gb();
    let disk = read_disk_root();

    let rows = vec![
        make_info_row("Operating System", &os_name),
        make_info_row("Desktop Environment", "EON Shell (EON Frame / Wayland)"),
        make_info_row("Kernel", &kernel),
        make_info_row("Processor", &cpu),
        make_info_row("Memory", &mem),
        make_info_row("Storage (/)", &disk),
    ];
    page.append(&make_card(rows));

    page.append(&make_group_title("System Tools"));
    let tools = GtkBox::new(Orientation::Horizontal, 10);

    let disks_btn = Button::with_label(tr("Disks"));
    disks_btn.add_css_class("eon-btn");
    disks_btn.connect_clicked(|_| spawn_detached("gnome-disks", &[]));

    let usage_btn = Button::with_label(tr("Disk Usage"));
    usage_btn.add_css_class("eon-btn");
    usage_btn.connect_clicked(|_| spawn_detached("baobab", &[]));

    let store_btn = Button::with_label(tr("App Store"));
    store_btn.add_css_class("eon-btn-primary");
    store_btn.connect_clicked(|_| spawn_detached("gnome-software", &[]));

    tools.append(&disks_btn);
    tools.append(&usage_btn);
    tools.append(&store_btn);

    page.append(&make_card(vec![make_row_with_widget(
        "Utilities",
        Some("Manage drives, storage usage, and Flatpak apps"),
        &tools,
    )]));

    page
}

#[cfg(test)]
mod tests {
    use super::{
        SecureBootState, StepPhase, UpdateCheckResult, parse_secureboot_kv,
        parse_update_check_output, resolve_overview_video_from, sb_step_phase,
    };
    use std::fs;

    #[test]
    fn parses_up_to_date_output() {
        let out = "\
EON OS edition            : EON Shell (EON OS-Edge)
Installed EONos commit    : 9dd0908
GitHub EONos commit       : 9dd0908 (up to date)
Installed EON Shell commit: 2737958
GitHub EON Shell commit   : 2737958 (up to date)
Installed EON Connect     : f5d93ee
GitHub EON Connect        : f5d93ee (up to date)
Installed EON Music       : b3abdd3
GitHub EON Music          : b3abdd3 (up to date)

Alpine apk pending updates:
OK: 2541 MiB in 612 packages

Flatpak pending updates:
";
        assert_eq!(parse_update_check_output(out), UpdateCheckResult::UpToDate);
    }

    #[test]
    fn parses_updates_available_across_sources() {
        let out = "\
Installed EONos commit    : aaa
GitHub EONos commit       : bbb (UPDATE AVAILABLE)
Installed EON Shell commit: ccc
GitHub EON Shell commit   : ddd (UPDATE AVAILABLE)
Installed EON Connect     : eee
GitHub EON Connect        : fff (up to date)
Installed EON Music       : ggg
GitHub EON Music          : hhh (UPDATE AVAILABLE)

Alpine apk pending updates:
(1/1) Upgrading curl (8.10.0-r0 -> 8.11.0-r0)

Flatpak pending updates:
org.gnome.Calculator\t47.0\tstable\tflathub
";
        assert_eq!(
            parse_update_check_output(out),
            UpdateCheckResult::UpdatesAvailable(vec![
                "EON OS".to_string(),
                "EON Shell".to_string(),
                "EON Music".to_string(),
                "Alpine".to_string(),
                "Flatpak".to_string(),
            ])
        );
    }

    #[test]
    fn parses_offline_when_unreachable() {
        let out = "\
EON OS edition            : EON Shell (EON OS-Edge)
Installed EONos commit    : 9dd0908
GitHub EONos commit       : unreachable (offline)
Installed EON Shell commit: 2737958
GitHub EON Shell commit   : unreachable (offline)
";
        assert_eq!(parse_update_check_output(out), UpdateCheckResult::Offline);
    }

    #[test]
    fn resolves_first_existing_overview_video() {
        let dir = std::env::temp_dir().join(format!("eon-settings-video-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let missing = dir.join("missing.mp4");
        let first = dir.join("first.mp4");
        let second = dir.join("second.mp4");
        assert_eq!(resolve_overview_video_from(&[missing.clone(), first.clone()]), None);

        fs::write(&first, b"v1").unwrap();
        fs::write(&second, b"v2").unwrap();
        assert_eq!(
            resolve_overview_video_from(&[missing, first.clone(), second]),
            Some(first)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_all_secureboot_states() {
        let cases = [
            ("active", SecureBootState::Active),
            ("ready_to_reboot", SecureBootState::ReadyToReboot),
            ("setup_mode", SecureBootState::SetupMode),
            ("need_setup_mode", SecureBootState::NeedSetupMode),
            ("bios_only", SecureBootState::BiosOnly),
            ("live_session", SecureBootState::LiveSession),
        ];
        for (raw_state, expected) in cases {
            let input = format!(
                "STATE={raw_state}\nUEFI=1\nINSTALLED=1\nSECURE_BOOT=0\nSETUP_MODE=0\nCONFIGURED=1\nKEYS_ENROLLED=1\nCAN_REBOOT_UEFI=1\nUKI_KVER=7.3.11-0-lts\nLAST_SIGNED=2026-12-30 10:00 UTC\n"
            );
            let info = parse_secureboot_kv(&input);
            assert_eq!(info.state, expected);
            assert_eq!(info.uki_kver, "7.3.11-0-lts");
            assert_eq!(info.last_signed, "2026-12-30 10:00 UTC");
            assert!(info.keys_enrolled);
            assert!(info.can_reboot_uefi);
        }

        let fallback = parse_secureboot_kv("");
        assert_eq!(fallback.state, SecureBootState::NeedSetupMode);
        assert!(!fallback.keys_enrolled);
        assert!(!fallback.can_reboot_uefi);
        assert!(fallback.uki_kver.is_empty());
    }

    #[test]
    fn secureboot_step_phases_match_state() {
        assert_eq!(
            [1, 2, 3, 4].map(|s| sb_step_phase(SecureBootState::NeedSetupMode, s)),
            [StepPhase::Active, StepPhase::Active, StepPhase::Pending, StepPhase::Pending]
        );
        assert_eq!(
            [1, 2, 3, 4].map(|s| sb_step_phase(SecureBootState::SetupMode, s)),
            [StepPhase::Done, StepPhase::Done, StepPhase::Active, StepPhase::Pending]
        );
        assert_eq!(
            [1, 2, 3, 4].map(|s| sb_step_phase(SecureBootState::ReadyToReboot, s)),
            [StepPhase::Done, StepPhase::Done, StepPhase::Done, StepPhase::Active]
        );
        assert_eq!(
            [1, 2, 3, 4].map(|s| sb_step_phase(SecureBootState::Active, s)),
            [StepPhase::Done, StepPhase::Done, StepPhase::Done, StepPhase::Done]
        );
        assert_eq!(
            [1, 2, 3, 4].map(|s| sb_step_phase(SecureBootState::BiosOnly, s)),
            [StepPhase::Pending, StepPhase::Pending, StepPhase::Pending, StepPhase::Pending]
        );
    }
}
