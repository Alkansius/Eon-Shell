//! System D-Bus integration via `zbus` (`NetworkManager`, `BlueZ`,
//! `UPower.PowerProfiles`, and `systemd-logind`).

use crate::audio::AudioStatus;
use crate::notifications::NotificationEvent;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

/// Live system D-Bus property snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DbusStatus {
    pub system_bus_connected: bool,
    pub wifi_enabled: Option<bool>,
    pub bluetooth_powered: Option<bool>,
    pub bluetooth_adapter_path: Option<String>,
    pub power_profile: Option<String>,
}

/// Commands dispatched from the UI thread to the background D-Bus/audio worker.
#[derive(Debug, Clone)]
pub enum ServiceCommand {
    SetWifi(bool),
    SetBluetooth(bool),
    SetPowerProfile(bool),
    SetBrightness(f32),
    SetVolume(f32),
    SetMute(bool),
    RequestPowerOff,
    RequestReboot,
    RequestLogout,
    RefreshDbus,
}

/// Events delivered back into `calloop` from the background D-Bus/audio worker.
#[derive(Debug, Clone)]
pub enum ServiceEvent {
    Notification(NotificationEvent),
    NotificationBusReady(String),
    DbusUpdated(DbusStatus, AudioStatus),
}

/// Blocking system bus client used exclusively inside the background worker or
/// `--dbus-status` CLI probe (never on the Wayland render thread).
pub struct SystemBusClient {
    conn: Option<Connection>,
}

impl SystemBusClient {
    pub fn connect() -> Self {
        match Connection::system() {
            Ok(c) => Self { conn: Some(c) },
            Err(e) => {
                log::warn!("System D-Bus unavailable: {e}");
                Self { conn: None }
            }
        }
    }

    pub fn read_status(&self) -> DbusStatus {
        let Some(conn) = self.conn.as_ref() else {
            return DbusStatus::default();
        };

        let wifi_enabled = read_nm_wifi(conn);
        let bluetooth_adapter_path = find_bluez_adapter(conn);
        let bluetooth_powered = bluetooth_adapter_path
            .as_deref()
            .and_then(|path| read_bluez_powered(conn, path));
        let power_profile = read_power_profile(conn);

        DbusStatus {
            system_bus_connected: true,
            wifi_enabled,
            bluetooth_powered,
            bluetooth_adapter_path,
            power_profile,
        }
    }

    pub fn set_wifi_enabled(&self, enabled: bool) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.NetworkManager",
            "/org/freedesktop/NetworkManager",
            "org.freedesktop.NetworkManager",
        )
        .map_err(|e| format!("NetworkManager proxy error: {e}"))?;
        proxy
            .set_property("WirelessEnabled", enabled)
            .map_err(|e| format!("failed to set WirelessEnabled={enabled}: {e}"))
    }

    pub fn set_bluetooth_powered(&self, powered: bool) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let path = find_bluez_adapter(conn).ok_or("no BlueZ adapter found")?;
        let proxy = Proxy::new(conn, "org.bluez", path.as_str(), "org.bluez.Adapter1")
            .map_err(|e| format!("BlueZ proxy error: {e}"))?;
        proxy
            .set_property("Powered", powered)
            .map_err(|e| format!("failed to set BlueZ Powered={powered}: {e}"))
    }

    pub fn set_power_profile(&self, performance: bool) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
            "org.freedesktop.UPower.PowerProfiles",
        )
        .map_err(|e| format!("PowerProfiles proxy error: {e}"))?;
        let profile = if performance { "performance" } else { "balanced" };
        proxy
            .set_property("ActiveProfile", profile)
            .map_err(|e| format!("failed to set ActiveProfile={profile}: {e}"))
    }

    pub fn set_brightness(&self, ratio: f32) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let (device, max) = find_backlight_device()
            .ok_or_else(|| "no /sys/class/backlight device available".to_string())?;
        let target = ((max as f32) * ratio.clamp(0.05, 1.0)).round() as u32;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
        )
        .map_err(|e| format!("login1 session proxy error: {e}"))?;
        proxy
            .call::<_, _, ()>("SetBrightness", &("backlight", device.as_str(), target))
            .map_err(|e| format!("SetBrightness failed: {e}"))
    }

    pub fn request_power_off(&self) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .map_err(|e| format!("login1 manager proxy error: {e}"))?;
        proxy
            .call::<_, _, ()>("PowerOff", &(true,))
            .map_err(|e| format!("login1 PowerOff failed: {e}"))
    }

    pub fn request_reboot(&self) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .map_err(|e| format!("login1 manager proxy error: {e}"))?;
        proxy
            .call::<_, _, ()>("Reboot", &(true,))
            .map_err(|e| format!("login1 Reboot failed: {e}"))
    }

    pub fn request_suspend(&self) -> Result<(), String> {
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .map_err(|e| format!("login1 manager proxy error: {e}"))?;
        proxy
            .call::<_, _, ()>("Suspend", &(true,))
            .map_err(|e| format!("login1 Suspend failed: {e}"))
    }

    pub fn request_logout(&self) -> Result<(), String> {
        if let Ok(pid) = std::env::var("LABWC_PID") {
            let trimmed = pid.trim();
            if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                let status = std::process::Command::new("kill")
                    .args(["-TERM", trimmed])
                    .status()
                    .map_err(|e| format!("failed to signal compositor pid {trimmed}: {e}"))?;
                if status.success() {
                    return Ok(());
                }
            }
        }
        if let Ok(session_id) = std::env::var("XDG_SESSION_ID") {
            let trimmed = session_id.trim();
            if !trimmed.is_empty() {
                let status = std::process::Command::new("loginctl")
                    .args(["terminate-session", trimmed])
                    .status()
                    .map_err(|e| format!("failed to terminate session {trimmed}: {e}"))?;
                if status.success() {
                    return Ok(());
                }
            }
        }
        let conn = self.conn.as_ref().ok_or("system D-Bus not connected")?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
        )
        .map_err(|e| format!("login1 session proxy error: {e}"))?;
        proxy
            .call::<_, _, ()>("Terminate", &())
            .map_err(|e| format!("login1 Terminate failed: {e}"))
    }
}

fn read_nm_wifi(conn: &Connection) -> Option<bool> {
    let proxy = Proxy::new(
        conn,
        "org.freedesktop.NetworkManager",
        "/org/freedesktop/NetworkManager",
        "org.freedesktop.NetworkManager",
    )
    .ok()?;
    proxy.get_property::<bool>("WirelessEnabled").ok()
}

fn find_bluez_adapter(conn: &Connection) -> Option<String> {
    if read_bluez_powered(conn, "/org/bluez/hci0").is_some() {
        return Some("/org/bluez/hci0".to_string());
    }
    let proxy = Proxy::new(
        conn,
        "org.bluez",
        "/",
        "org.freedesktop.DBus.ObjectManager",
    )
    .ok()?;
    type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let objects: ManagedObjects = proxy.call("GetManagedObjects", &()).ok()?;
    objects
        .into_iter()
        .find(|(_, ifaces)| ifaces.contains_key("org.bluez.Adapter1"))
        .map(|(path, _)| path.as_str().to_string())
}

fn read_bluez_powered(conn: &Connection, path: &str) -> Option<bool> {
    let proxy = Proxy::new(conn, "org.bluez", path, "org.bluez.Adapter1").ok()?;
    proxy.get_property::<bool>("Powered").ok()
}

fn read_power_profile(conn: &Connection) -> Option<String> {
    let proxy = Proxy::new(
        conn,
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
        "org.freedesktop.UPower.PowerProfiles",
    )
    .ok()?;
    proxy.get_property::<String>("ActiveProfile").ok()
}

fn find_backlight_device() -> Option<(String, u32)> {
    let entries = fs::read_dir(Path::new("/sys/class/backlight")).ok()?;
    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(|e| e.file_name());
    for entry in dirs {
        let max_str = fs::read_to_string(entry.path().join("max_brightness")).ok()?;
        if let Ok(max) = max_str.trim().parse::<u32>() {
            if max > 0 {
                return Some((entry.file_name().to_string_lossy().into_owned(), max));
            }
        }
    }
    None
}
