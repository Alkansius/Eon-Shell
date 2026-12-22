//! Desktop removable drives overlay for EON Surface.
//!
//! Displays connected USB flash drives, external disks, SD cards, phones (MTP/SFTP),
//! and removable media vertically starting from the top-right corner of the desktop
//! going downward (wrapping into additional columns to the left when >6 drives).

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

use gtk4::gio::prelude::{
    DriveExt, FileExt, MountExt, VolumeExt, VolumeMonitorExt,
};
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, EventSequenceState, GestureClick, Image, Label, Orientation,
    PositionType, gio,
};

use eon_core::menu::{ContextMenuItem, show_context_menu};

const MAX_ITEMS_PER_COLUMN: usize = 6;

#[derive(Clone)]
enum DriveSource {
    Mounted {
        mount: gio::Mount,
        uri: String,
        local_path: Option<PathBuf>,
        can_eject: bool,
        can_unmount: bool,
    },
    Unmounted {
        volume: gio::Volume,
    },
    PathFallback {
        path: PathBuf,
    },
}

#[derive(Clone)]
struct DriveEntry {
    key: String,
    name: String,
    subtitle: String,
    icon: gio::Icon,
    is_sailfish: bool,
    mounted: bool,
    source: DriveSource,
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1000.0;
    const MB: f64 = KB * 1000.0;
    const GB: f64 = MB * 1000.0;
    const TB: f64 = GB * 1000.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        let g = b / GB;
        if g >= 100.0 {
            format!("{:.0} GB", g)
        } else {
            format!("{:.1} GB", g)
        }
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn query_fs_size(file: &gio::File) -> Option<String> {
    let info = file
        .query_filesystem_info("filesystem::size", gio::Cancellable::NONE)
        .ok()?;
    let size = info.attribute_uint64("filesystem::size");
    if size > 0 {
        Some(format_bytes(size))
    } else {
        None
    }
}

fn is_system_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    matches!(
        s.as_ref(),
        "/" | "/boot"
            | "/boot/efi"
            | "/home"
            | "/usr"
            | "/var"
            | "/tmp"
            | "/proc"
            | "/sys"
            | "/dev"
            | "/run"
            | "/nix"
            | "/opt"
            | "/etc"
    ) || s.starts_with("/proc/")
        || s.starts_with("/sys/")
        || s.starts_with("/dev/")
        || s.starts_with("/var/")
        || s.starts_with("/usr/")
        || s.starts_with("/snap/")
}

fn is_network_uri(uri_lower: &str) -> bool {
    uri_lower.starts_with("sftp://")
        || uri_lower.starts_with("smb://")
        || uri_lower.starts_with("dav://")
        || uri_lower.starts_with("davs://")
        || uri_lower.starts_with("ftp://")
        || uri_lower.starts_with("ftps://")
        || uri_lower.starts_with("nfs://")
        || uri_lower.starts_with("ssh://")
        || uri_lower.starts_with("afp://")
        || uri_lower.starts_with("google-drive://")
        || uri_lower.starts_with("onedrive://")
        || uri_lower.starts_with("network://")
}

fn is_network_gvfs_path(path: &Path) -> bool {
    let s = path.to_string_lossy().to_ascii_lowercase();
    s.contains("/gvfs/sftp:")
        || s.contains("/gvfs/smb-")
        || s.contains("/gvfs/dav:")
        || s.contains("/gvfs/dav+")
        || s.contains("/gvfs/ftp:")
        || s.contains("/gvfs/nfs:")
        || s.contains("/gvfs/afp-")
        || s.contains("/gvfs/google-drive:")
        || s.contains("/gvfs/onedrive:")
}

fn is_external_mount(mount: &gio::Mount) -> bool {
    if mount.is_shadowed() {
        return false;
    }
    let root = mount.root();
    let uri = root.uri();
    let uri_lower = uri.to_ascii_lowercase();

    // Hide all network / remote drives from the desktop (keep them in Files sidebar only).
    if is_network_uri(&uri_lower) {
        return false;
    }

    // Show USB-connected phones & cameras (MTP / PTP / AFC).
    if uri_lower.starts_with("mtp://")
        || uri_lower.starts_with("gphoto2://")
        || uri_lower.starts_with("afc://")
    {
        return true;
    }

    if let Some(path) = root.path() {
        if is_system_path(&path) || is_network_gvfs_path(&path) {
            return false;
        }
        let s = path.to_string_lossy();
        if s.starts_with("/run/media/") || s.starts_with("/media/") {
            return true;
        }
    }

    if let Some(drive) = mount.drive() {
        if drive.is_removable() || drive.is_media_removable() || drive.can_eject() {
            return true;
        }
    }

    false
}

fn is_sailfish_device(name: &str, uri: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let u = uri.to_ascii_lowercase();
    n.contains("sailfish")
        || n.contains("xperia")
        || n.contains("jolla")
        || u.contains("defaultuser@")
        || u.contains("nemo@")
}

fn read_proc_mount_points() -> HashSet<PathBuf> {
    let mut set = HashSet::new();
    let Ok(content) = fs::read_to_string("/proc/mounts") else {
        return set;
    };
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let _dev = parts.next();
        if let Some(mp) = parts.next() {
            let decoded = mp.replace("\\040", " ");
            set.insert(PathBuf::from(decoded));
        }
    }
    set
}

fn collect_drives(monitor: &gio::VolumeMonitor) -> Vec<DriveEntry> {
    let mut entries = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    // 1. Mounted external/removable volumes from GIO/GVfs/udisks2
    for mount in monitor.mounts() {
        if !is_external_mount(&mount) {
            continue;
        }
        let root = mount.root();
        let uri = root.uri().to_string();
        let local_path = root.path();
        if let Some(ref p) = local_path {
            seen_paths.insert(p.clone());
        }
        let name = mount.name().to_string();
        let is_sf = is_sailfish_device(&name, &uri);
        let subtitle = if uri.starts_with("sftp://") {
            if is_sf {
                "Sailfish SFTP".to_string()
            } else {
                "SFTP".to_string()
            }
        } else if uri.starts_with("mtp://") || uri.starts_with("gphoto2://") {
            "Phone".to_string()
        } else {
            query_fs_size(&root).unwrap_or_else(|| "Mounted".to_string())
        };

        let key = format!("mount:{uri}");
        if seen_keys.insert(key.clone()) {
            entries.push(DriveEntry {
                key,
                name,
                subtitle,
                icon: mount.icon(),
                is_sailfish: is_sf,
                mounted: true,
                source: DriveSource::Mounted {
                    can_eject: mount.can_eject(),
                    can_unmount: mount.can_unmount(),
                    mount,
                    uri,
                    local_path,
                },
            });
        }
    }

    // 2. Unmounted removable volumes (so plugged-in USB drives still appear even before auto-mount)
    for vol in monitor.volumes() {
        if vol.get_mount().is_some() || !vol.can_mount() {
            continue;
        }
        let removable = vol
            .drive()
            .is_some_and(|d| d.is_removable() || d.is_media_removable() || d.can_eject());
        if !removable && !vol.can_eject() {
            continue;
        }
        let name = vol.name().to_string();
        let id = vol
            .uuid()
            .or_else(|| vol.identifier("unix-device"))
            .map(|s| s.to_string())
            .unwrap_or_else(|| name.clone());
        let key = format!("vol:{id}");
        if seen_keys.insert(key.clone()) {
            entries.push(DriveEntry {
                key,
                name,
                subtitle: "Click to mount".to_string(),
                icon: vol.icon(),
                is_sailfish: false,
                mounted: false,
                source: DriveSource::Unmounted { volume: vol },
            });
        }
    }

    // 3. Fallback scan of /run/media/$USER/* and /media/* mounted via udiskie/kernel without GVfs
    let active_mounts = read_proc_mount_points();
    let mut scan_roots = vec![PathBuf::from("/media")];
    if let Ok(user) = std::env::var("USER") {
        if !user.trim().is_empty() {
            scan_roots.push(PathBuf::from("/run/media").join(user));
        }
    }
    for dir in scan_roots {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for ent in rd.flatten() {
            let path = ent.path();
            if !path.is_dir() || seen_paths.contains(&path) || !active_mounts.contains(&path) {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "External Drive".to_string());
            let file = gio::File::for_path(&path);
            let subtitle = query_fs_size(&file).unwrap_or_else(|| "USB Drive".to_string());
            let key = format!("path:{}", path.display());
            if seen_keys.insert(key.clone()) {
                seen_paths.insert(path.clone());
                entries.push(DriveEntry {
                    key,
                    name,
                    subtitle,
                    icon: gio::ThemedIcon::from_names(&[
                        "drive-removable-media-usb",
                        "drive-removable-media",
                        "drive-removable-media-usb-symbolic",
                        "drive-harddisk-symbolic",
                    ])
                    .upcast(),
                    is_sailfish: false,
                    mounted: true,
                    source: DriveSource::PathFallback { path },
                });
            }
        }
    }

    // 4. Optional test fixture directory for automated/headless visual verification
    if let Ok(test_dir) = std::env::var("EON_TEST_DRIVES_DIR") {
        let dir = PathBuf::from(test_dir);
        if let Ok(rd) = fs::read_dir(&dir) {
            let mut test_paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            test_paths.sort();
            for path in test_paths {
                if !path.is_dir() {
                    continue;
                }
                let raw = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if raw.is_empty() || raw.starts_with('.') {
                    continue;
                }
                let is_sf = is_sailfish_device(&raw, "");
                let icon: gio::Icon = if is_sf {
                    gio::ThemedIcon::new("eon-sailfish").upcast()
                } else if raw.to_ascii_lowercase().contains("sd") {
                    gio::ThemedIcon::from_names(&[
                        "media-flash-sd-mmc",
                        "media-flash",
                        "media-flash-symbolic",
                    ])
                    .upcast()
                } else if raw.to_ascii_lowercase().contains("ssd")
                    || raw.to_ascii_lowercase().contains("hdd")
                    || raw.to_ascii_lowercase().contains("backup")
                {
                    gio::ThemedIcon::from_names(&[
                        "drive-harddisk-usb",
                        "drive-harddisk",
                        "drive-harddisk-symbolic",
                    ])
                    .upcast()
                } else {
                    gio::ThemedIcon::from_names(&[
                        "drive-removable-media-usb",
                        "drive-removable-media",
                        "drive-removable-media-usb-symbolic",
                        "drive-harddisk-symbolic",
                    ])
                    .upcast()
                };
                let subtitle = fs::read_to_string(path.join(".eon-size"))
                    .map(|s| s.trim().to_string())
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if is_sf {
                            "Sailfish SFTP".to_string()
                        } else {
                            "USB Drive".to_string()
                        }
                    });
                let key = format!("test:{}", path.display());
                entries.push(DriveEntry {
                    key,
                    name: raw,
                    subtitle,
                    icon,
                    is_sailfish: is_sf,
                    mounted: true,
                    source: DriveSource::PathFallback { path },
                });
            }
        }
    }

    entries
}

fn open_uri_in_files(uri: &str) {
    let _ = Command::new("nautilus")
        .arg(uri)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn open_path_in_baobab(path: &Path) {
    let _ = Command::new("baobab")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn open_drive_entry(entry: &DriveEntry) {
    match &entry.source {
        DriveSource::Mounted { uri, .. } => open_uri_in_files(uri),
        DriveSource::PathFallback { path } => {
            open_uri_in_files(&path.to_string_lossy());
        }
        DriveSource::Unmounted { volume } => {
            let vol_clone = volume.clone();
            volume.mount(
                gio::MountMountFlags::NONE,
                gio::MountOperation::NONE,
                gio::Cancellable::NONE,
                move |res| {
                    if res.is_ok() {
                        if let Some(m) = vol_clone.get_mount() {
                            open_uri_in_files(m.root().uri().as_str());
                        }
                    }
                },
            );
        }
    }
}

fn eject_drive_entry(entry: &DriveEntry) {
    match &entry.source {
        DriveSource::Mounted {
            mount,
            can_eject,
            can_unmount,
            ..
        } => {
            if *can_eject {
                mount.eject_with_operation(
                    gio::MountUnmountFlags::NONE,
                    gio::MountOperation::NONE,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            } else if *can_unmount {
                mount.unmount_with_operation(
                    gio::MountUnmountFlags::NONE,
                    gio::MountOperation::NONE,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
        }
        DriveSource::PathFallback { path } => {
            let p = path.clone();
            std::thread::spawn(move || {
                let _ = Command::new("udiskie-umount")
                    .arg(&p)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            });
        }
        DriveSource::Unmounted { volume } => {
            if volume.can_eject() {
                volume.eject_with_operation(
                    gio::MountUnmountFlags::NONE,
                    gio::MountOperation::NONE,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
        }
    }
}

fn build_drive_button(entry: &DriveEntry) -> Button {
    let badge = GtkBox::new(Orientation::Vertical, 0);
    badge.add_css_class("eon-desktop-drive-badge");
    badge.set_halign(Align::Center);
    badge.set_valign(Align::Center);

    let img = if entry.is_sailfish {
        Image::from_icon_name("eon-sailfish")
    } else {
        Image::from_gicon(&entry.icon)
    };
    img.set_pixel_size(32);
    img.set_halign(Align::Center);
    img.set_valign(Align::Center);
    img.set_vexpand(true);
    badge.append(&img);

    let name_lbl = Label::new(Some(&entry.name));
    name_lbl.add_css_class("eon-desktop-drive-name");
    name_lbl.set_halign(Align::Center);
    name_lbl.set_justify(gtk4::Justification::Center);
    name_lbl.set_wrap(true);
    name_lbl.set_wrap_mode(pango::WrapMode::WordChar);
    name_lbl.set_lines(2);
    name_lbl.set_max_width_chars(12);
    name_lbl.set_ellipsize(pango::EllipsizeMode::End);

    let sub_lbl = Label::new(Some(&entry.subtitle));
    sub_lbl.add_css_class("eon-desktop-drive-sub");
    sub_lbl.set_halign(Align::Center);
    sub_lbl.set_ellipsize(pango::EllipsizeMode::End);
    sub_lbl.set_max_width_chars(13);

    let inner = GtkBox::new(Orientation::Vertical, 4);
    inner.set_halign(Align::Center);
    inner.append(&badge);
    inner.append(&name_lbl);
    inner.append(&sub_lbl);

    let btn = Button::builder()
        .child(&inner)
        .has_frame(false)
        .tooltip_text(&format!("{} ({})", entry.name, entry.subtitle))
        .build();
    btn.add_css_class("eon-desktop-drive");
    if !entry.mounted {
        btn.add_css_class("eon-desktop-drive-unmounted");
    }

    let entry_click = entry.clone();
    btn.connect_clicked(move |_| {
        open_drive_entry(&entry_click);
    });

    // Right-click context menu: Open / Disk Usage / Eject
    let rclick = GestureClick::new();
    rclick.set_button(3);
    let btn_ctx = btn.clone();
    let entry_ctx = entry.clone();
    rclick.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(EventSequenceState::Claimed);
        let mut items = Vec::new();

        let e_open = entry_ctx.clone();
        let open_label = if entry_ctx.mounted {
            "Open in Files"
        } else {
            "Mount & Open"
        };
        items.push(ContextMenuItem::new(
            open_label,
            "folder-open-symbolic",
            move || open_drive_entry(&e_open),
        ));

        let local_path = match &entry_ctx.source {
            DriveSource::Mounted { local_path, .. } => local_path.clone(),
            DriveSource::PathFallback { path } => Some(path.clone()),
            DriveSource::Unmounted { .. } => None,
        };
        if let Some(lp) = local_path {
            items.push(ContextMenuItem::new(
                "Analyze Disk Usage",
                "drive-harddisk-symbolic",
                move || open_path_in_baobab(&lp),
            ));
        }

        let can_remove = match &entry_ctx.source {
            DriveSource::Mounted {
                can_eject,
                can_unmount,
                ..
            } => *can_eject || *can_unmount,
            DriveSource::PathFallback { .. } => true,
            DriveSource::Unmounted { volume } => volume.can_eject(),
        };
        if can_remove {
            let e_ej = entry_ctx.clone();
            items.push(
                ContextMenuItem::new("Eject / Safely Remove", "media-eject-symbolic", move || {
                    eject_drive_entry(&e_ej)
                })
                .destructive()
                .with_separator(),
            );
        }

        show_context_menu(&btn_ctx, &entry_ctx.name, PositionType::Left, items);
    });
    btn.add_controller(rclick);

    btn
}

/// Build the desktop removable drives overlay widget anchored to the top-right corner.
/// Returns `(widget, VolumeMonitor keeper)` — caller must keep the monitor alive.
pub fn build_desktop_drives_overlay() -> (GtkBox, gio::VolumeMonitor) {
    let grid = GtkBox::new(Orientation::Horizontal, 10);
    grid.add_css_class("eon-desktop-drives-grid");
    grid.set_halign(Align::End);
    grid.set_valign(Align::Start);
    grid.set_margin_top(22);
    grid.set_margin_end(20);

    let monitor = gio::VolumeMonitor::get();
    let last_sig: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    let refresh: Rc<dyn Fn()> = {
        let grid_r = grid.clone();
        let mon_r = monitor.clone();
        let last_r = Rc::clone(&last_sig);
        Rc::new(move || {
            let entries = collect_drives(&mon_r);
            let sig: Vec<String> = entries
                .iter()
                .map(|e| format!("{}|{}|{}|{}", e.key, e.name, e.subtitle, e.mounted))
                .collect();
            if *last_r.borrow() == sig && (entries.is_empty() == !grid_r.is_visible()) {
                return;
            }
            *last_r.borrow_mut() = sig;

            while let Some(child) = grid_r.first_child() {
                grid_r.remove(&child);
            }

            if entries.is_empty() {
                grid_r.set_visible(false);
                return;
            }
            grid_r.set_visible(true);

            // Fill columns from top-right going downward; overflow columns stack to the left
            let chunks: Vec<&[DriveEntry]> = entries.chunks(MAX_ITEMS_PER_COLUMN).collect();
            for chunk in chunks.into_iter().rev() {
                let col = GtkBox::new(Orientation::Vertical, 12);
                col.add_css_class("eon-desktop-drives-col");
                col.set_valign(Align::Start);
                col.set_halign(Align::End);
                for entry in chunk {
                    col.append(&build_drive_button(entry));
                }
                grid_r.append(&col);
            }
        })
    };

    // Initial render
    refresh();

    // Pure event-driven GIO VolumeMonitor signals (zero idle CPU wakeups)
    let connect_sig = |r: Rc<dyn Fn()>| {
        move || {
            let r2 = Rc::clone(&r);
            glib::idle_add_local_once(move || r2());
        }
    };
    {
        let cb = connect_sig(Rc::clone(&refresh));
        monitor.connect_mount_added(move |_, _| cb());
    }
    {
        let cb = connect_sig(Rc::clone(&refresh));
        monitor.connect_mount_removed(move |_, _| cb());
    }
    {
        let cb = connect_sig(Rc::clone(&refresh));
        monitor.connect_mount_changed(move |_, _| cb());
    }
    {
        let cb = connect_sig(Rc::clone(&refresh));
        monitor.connect_volume_added(move |_, _| cb());
    }
    {
        let cb = connect_sig(Rc::clone(&refresh));
        monitor.connect_volume_removed(move |_, _| cb());
    }
    {
        let cb = connect_sig(Rc::clone(&refresh));
        monitor.connect_volume_changed(move |_, _| cb());
    }

    (grid, monitor)
}
