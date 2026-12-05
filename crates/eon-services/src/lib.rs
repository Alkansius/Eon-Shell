//! Lightweight Linux system telemetry, application discovery, PipeWire audio,
//! and D-Bus integration (`NetworkManager`, `BlueZ`, `PowerProfiles`, `logind`,
//! and `org.freedesktop.Notifications`).

pub mod apps;
pub mod audio;
pub mod backlight;
pub mod dbus_client;
pub mod dock_config;
pub mod network;
pub mod notifications;
pub mod power;

pub use apps::{discover_applications, launch_app, launch_app_entry, launch_command, AppEntry};
pub use audio::{read_audio, set_mute, set_volume, AudioStatus};
pub use backlight::{has_backlight_device, read_brightness};
pub use dbus_client::{DbusStatus, ServiceCommand, ServiceEvent, SystemBusClient};
pub use dock_config::{dock_config_path, load_pinned_apps, save_pinned_apps, PinnedApp};
pub use network::{read_network, NetworkKind, NetworkStatus};
pub use notifications::{
    start_notification_server, NotificationEvent, NotificationItem, NotificationStore,
};
pub use power::{read_battery, BatteryStatus};

use chrono::Local;

/// Active privacy and hardware peripheral flags rendered on the status ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceIndicators {
    pub bluetooth_on: bool,
    pub camera_active: bool,
    pub mic_active: bool,
}

impl Default for DeviceIndicators {
    fn default() -> Self {
        Self {
            bluetooth_on: false,
            camera_active: false,
            mic_active: false,
        }
    }
}

/// Complete telemetry snapshot consumed by `eon-ui`.
#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub time_hhmm: String,
    pub date_dmy: String,
    pub keyboard_layout: String,
    pub battery: BatteryStatus,
    pub network: NetworkStatus,
    pub brightness: f32,
    pub volume: f32,
    pub muted: bool,
    pub wifi_enabled: bool,
    pub performance_mode: bool,
    pub wifi_available: bool,
    pub bluetooth_available: bool,
    pub backlight_available: bool,
    pub power_profile_available: bool,
    pub notification_bus_name: Option<String>,
    pub devices: DeviceIndicators,
}

impl SystemSnapshot {
    /// Captures an initial snapshot from clock, sysfs, procfs, and WirePlumber.
    pub fn capture() -> Self {
        let mut snap = Self {
            time_hhmm: String::new(),
            date_dmy: String::new(),
            keyboard_layout: detect_keyboard_layout(),
            battery: BatteryStatus::default(),
            network: NetworkStatus::default(),
            brightness: 0.65,
            volume: 0.80,
            muted: false,
            wifi_enabled: false,
            performance_mode: false,
            wifi_available: false,
            bluetooth_available: false,
            backlight_available: false,
            power_profile_available: false,
            notification_bus_name: None,
            devices: DeviceIndicators::default(),
        };
        snap.refresh();
        snap
    }

    /// Refreshes clock, battery, network, display brightness, and PipeWire audio.
    pub fn refresh(&mut self) {
        let now = Local::now();
        self.time_hhmm = now.format("%H:%M").to_string();
        self.date_dmy = now.format("%d.%m.%Y").to_string();
        self.battery = read_battery();
        self.network = read_network();
        if !self.wifi_available {
            self.wifi_enabled = self.network.kind == NetworkKind::Wifi;
        }
        self.backlight_available = has_backlight_device();
        self.brightness = read_brightness();
        let audio = read_audio();
        self.volume = audio.volume;
        self.muted = audio.muted;
    }

    /// Applies live system D-Bus property updates into this snapshot.
    pub fn apply_dbus_status(&mut self, dbus: &DbusStatus) {
        self.wifi_available = dbus.wifi_enabled.is_some();
        if let Some(wifi) = dbus.wifi_enabled {
            self.wifi_enabled = wifi;
        }
        self.bluetooth_available = dbus.bluetooth_powered.is_some();
        self.devices.bluetooth_on = dbus.bluetooth_powered.unwrap_or(false);
        self.power_profile_available = dbus.power_profile.is_some();
        if let Some(profile) = dbus.power_profile.as_deref() {
            self.performance_mode = profile == "performance";
        }
    }
}

fn detect_keyboard_layout() -> String {
    if let Ok(lang) = std::env::var("LANG") {
        let code = lang.split('_').next().unwrap_or("en");
        if code.len() >= 2 {
            let mut chars = code.chars();
            if let (Some(first), Some(second)) = (chars.next(), chars.next()) {
                return format!("{}{}", first.to_ascii_uppercase(), second.to_ascii_lowercase());
            }
        }
    }
    "En".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_captures_non_empty_time_and_date() {
        let snap = SystemSnapshot::capture();
        assert_eq!(snap.time_hhmm.len(), 5);
        assert!(snap.time_hhmm.contains(':'));
        assert_eq!(snap.date_dmy.len(), 10);
        assert!(!snap.keyboard_layout.is_empty());
        assert!((0.0..=1.0).contains(&snap.brightness));
        assert!((0.0..=1.0).contains(&snap.volume));
    }

    #[test]
    fn apply_dbus_status_updates_flags() {
        let mut snap = SystemSnapshot::capture();
        let dbus = DbusStatus {
            system_bus_connected: true,
            wifi_enabled: Some(false),
            bluetooth_powered: Some(false),
            bluetooth_adapter_path: Some("/org/bluez/hci0".into()),
            power_profile: Some("performance".into()),
        };
        snap.apply_dbus_status(&dbus);
        assert!(!snap.wifi_enabled);
        assert!(!snap.devices.bluetooth_on);
        assert!(snap.performance_mode);
    }
}
