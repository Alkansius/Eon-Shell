//! Eon-Shell 2D UI renderer (`tiny-skia` + `cosmic-text` + `taffy`), state machine,
//! and pointer hit-testing.

pub mod app_menu;
pub mod control_center;
pub mod dock;
pub mod draw;
pub mod status_ring;
pub mod text;

use app_menu::render_app_menu;
use control_center::render_control_center;
use dock::{render_dock, FAVORITE_NAMES};
use draw::Rect;
use eon_services::{
    AppEntry, AudioStatus, DbusStatus, NotificationItem, NotificationStore, SystemSnapshot,
};
use eon_theme::Theme;
use text::TextEngine;
use tiny_skia::Pixmap;

/// Active panel configuration for the Eon-Shell desktop surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePanel {
    DockOnly,
    ControlCenter,
    AppMenu,
}

/// Interactive element hit target recorded during frame layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HitTarget {
    ToggleControlCenter,
    ToggleAppMenu,
    LaunchFavorite(usize),
    LaunchApp(usize),
    QuickToggle(usize),
    BrightnessSlider(Rect),
    VolumeSlider(Rect),
    ToggleMute,
    DismissNotification(u32),
    ClearNotifications,
    RebootAction,
    PowerAction,
    SearchBar,
}

/// Action emitted back to the Wayland host loop after a click or drag.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellAction {
    PanelChanged(ActivePanel),
    LaunchExec(String),
    ToggleChanged(usize, bool),
    SetBrightness(f32),
    SetVolume(f32),
    ToggleMute(bool),
    DismissNotification(u32),
    ClearNotifications,
    PowerPrompted,
    RequestPowerOff,
    RequestReboot,
}

/// Complete mutable UI state of Eon-Shell.
pub struct ShellState {
    pub active_panel: ActivePanel,
    pub snapshot: SystemSnapshot,
    pub apps: Vec<AppEntry>,
    pub notifications: NotificationStore,
    /// `[Wi-Fi, Bluetooth, DND, Night Light, Performance]`
    pub toggles: [bool; 5],
    pub muted: bool,
    pub power_confirm_armed: bool,
    pub hovered: Option<HitTarget>,
    pub dirty: bool,
}

impl ShellState {
    pub fn new(active_panel: ActivePanel, snapshot: SystemSnapshot, apps: Vec<AppEntry>) -> Self {
        let wifi_on = snapshot.wifi_enabled;
        let bt_on = snapshot.devices.bluetooth_on;
        let perf_on = snapshot.performance_mode;
        let muted = snapshot.muted;
        Self {
            active_panel,
            snapshot,
            apps,
            notifications: NotificationStore::default(),
            toggles: [wifi_on, bt_on, false, false, perf_on],
            muted,
            power_confirm_armed: false,
            hovered: None,
            dirty: true,
        }
    }

    pub fn push_notification(&mut self, item: NotificationItem) {
        self.notifications.push(item);
        self.dirty = true;
    }

    pub fn dismiss_notification(&mut self, id: u32) {
        self.notifications.dismiss(id);
        self.dirty = true;
    }

    pub fn clear_notifications(&mut self) {
        self.notifications.clear();
        self.dirty = true;
    }

    pub fn sync_dbus_and_audio(&mut self, dbus: &DbusStatus, audio: &AudioStatus) {
        self.snapshot.apply_dbus_status(dbus);
        self.snapshot.volume = audio.volume;
        self.snapshot.muted = audio.muted;
        self.toggles[0] = self.snapshot.wifi_enabled;
        self.toggles[1] = self.snapshot.devices.bluetooth_on;
        self.toggles[4] = self.snapshot.performance_mode;
        self.muted = audio.muted;
        self.dirty = true;
    }

    /// Populates realistic sample notifications for `--demo-notifications` previewing.
    pub fn with_demo_notifications(&mut self) {
        let samples = [
            NotificationItem {
                id: 1,
                app_name: "NetworkManager".into(),
                summary: "Connected to Eon-5G".into(),
                body: "IPv4 & IPv6 link ready (signal 84%)".into(),
                timestamp: "14:52".into(),
            },
            NotificationItem {
                id: 2,
                app_name: "Telegram".into(),
                summary: "Andrii".into(),
                body: "Перевіряємо сповіщення в Eon-Shell через D-Bus!".into(),
                timestamp: "14:55".into(),
            },
            NotificationItem {
                id: 3,
                app_name: "System Updates".into(),
                summary: "Rust 1.100.1 toolchain ready".into(),
                body: "All 4 workspace crates compiled cleanly.".into(),
                timestamp: "14:58".into(),
            },
        ];
        for item in samples {
            self.notifications.push(item);
        }
        self.dirty = true;
    }
}

/// Software 2D renderer holding the theme, font cache, and last-frame hit regions.
pub struct ShellRenderer {
    pub theme: Theme,
    text: TextEngine,
    hit_regions: Vec<(Rect, HitTarget)>,
}

impl ShellRenderer {
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            text: TextEngine::new(),
            hit_regions: Vec::with_capacity(48),
        }
    }

    /// Computes desired `(width, height)` in pixels for the active panel at `height`.
    pub fn preferred_size(&self, state: &ShellState, height: u32) -> (u32, u32) {
        let h = height.max(320);
        let scale = Theme::scale_for_height(h);
        let base_w = match state.active_panel {
            ActivePanel::DockOnly => Theme::DOCK_WIDTH,
            ActivePanel::ControlCenter => Theme::CONTROL_TOTAL_WIDTH,
            ActivePanel::AppMenu => Theme::APPS_TOTAL_WIDTH,
        };
        ((base_w * scale).round() as u32, h)
    }

    /// Renders a complete frame into an RGBA `Pixmap` and updates `hit_regions`.
    pub fn render(&mut self, state: &ShellState, width: u32, height: u32) -> Pixmap {
        let w = width.max(1);
        let h = height.max(1);
        let mut pixmap = Pixmap::new(w, h).expect("valid pixmap dimensions");
        self.hit_regions.clear();

        let scale = Theme::scale_for_height(h);
        let fw = w as f32;
        let fh = h as f32;

        match state.active_panel {
            ActivePanel::DockOnly => {
                let dock_rect = Rect::new(0.0, 0.0, fw, fh);
                render_dock(
                    &mut pixmap,
                    &mut self.text,
                    &self.theme,
                    state,
                    dock_rect,
                    scale,
                    &mut self.hit_regions,
                );
            }
            ActivePanel::ControlCenter => {
                let dock_w = (Theme::DOCK_WIDTH * scale).min(fw * 0.35);
                let drawer_w = (fw - dock_w).max(200.0);
                let drawer_rect = Rect::new(0.0, 0.0, drawer_w, fh);
                let dock_rect = Rect::new(drawer_w, 0.0, fw - drawer_w, fh);

                render_control_center(
                    &mut pixmap,
                    &mut self.text,
                    &self.theme,
                    state,
                    drawer_rect,
                    scale,
                    &mut self.hit_regions,
                );
                render_dock(
                    &mut pixmap,
                    &mut self.text,
                    &self.theme,
                    state,
                    dock_rect,
                    scale,
                    &mut self.hit_regions,
                );
            }
            ActivePanel::AppMenu => {
                let dock_w = (Theme::DOCK_WIDTH * scale).min(fw * 0.35);
                let dock_rect = Rect::new(0.0, 0.0, dock_w, fh);
                let drawer_rect = Rect::new(dock_w, 0.0, (fw - dock_w).max(200.0), fh);

                render_dock(
                    &mut pixmap,
                    &mut self.text,
                    &self.theme,
                    state,
                    dock_rect,
                    scale,
                    &mut self.hit_regions,
                );
                render_app_menu(
                    &mut pixmap,
                    &mut self.text,
                    &self.theme,
                    state,
                    drawer_rect,
                    scale,
                    &mut self.hit_regions,
                );
            }
        }

        pixmap
    }

    /// Updates hover state and returns `true` only if a visual redraw is required.
    pub fn handle_hover(&self, state: &mut ShellState, x: f32, y: f32) -> bool {
        let next = self.hit_test(x, y);
        if next != state.hovered {
            state.hovered = next;
            state.dirty = true;
            true
        } else {
            false
        }
    }

    /// Dispatches a pointer click at `(x, y)` against the latest hit map.
    pub fn handle_click(&self, state: &mut ShellState, x: f32, y: f32) -> Option<ShellAction> {
        let target = self.hit_test(x, y)?;
        if target != HitTarget::PowerAction {
            state.power_confirm_armed = false;
        }
        state.dirty = true;

        match target {
            HitTarget::ToggleControlCenter => {
                state.active_panel = match state.active_panel {
                    ActivePanel::ControlCenter => ActivePanel::DockOnly,
                    _ => ActivePanel::ControlCenter,
                };
                Some(ShellAction::PanelChanged(state.active_panel))
            }
            HitTarget::ToggleAppMenu => {
                state.active_panel = match state.active_panel {
                    ActivePanel::AppMenu => ActivePanel::DockOnly,
                    _ => ActivePanel::AppMenu,
                };
                Some(ShellAction::PanelChanged(state.active_panel))
            }
            HitTarget::LaunchFavorite(idx) => FAVORITE_NAMES
                .get(idx)
                .map(|cmd| ShellAction::LaunchExec((*cmd).to_string())),
            HitTarget::LaunchApp(idx) => state
                .apps
                .get(idx)
                .map(|app| ShellAction::LaunchExec(app.exec.clone())),
            HitTarget::QuickToggle(idx) => {
                if idx < state.toggles.len() {
                    state.toggles[idx] = !state.toggles[idx];
                    if idx == 0 {
                        state.snapshot.wifi_enabled = state.toggles[idx];
                    } else if idx == 1 {
                        state.snapshot.devices.bluetooth_on = state.toggles[idx];
                    } else if idx == 4 {
                        state.snapshot.performance_mode = state.toggles[idx];
                    }
                    Some(ShellAction::ToggleChanged(idx, state.toggles[idx]))
                } else {
                    None
                }
            }
            HitTarget::BrightnessSlider(rect) => {
                let val = ((x - rect.x) / rect.w).clamp(0.05, 1.0);
                state.snapshot.brightness = val;
                Some(ShellAction::SetBrightness(val))
            }
            HitTarget::VolumeSlider(rect) => {
                let val = ((x - rect.x) / rect.w).clamp(0.0, 1.0);
                state.muted = val <= 0.01;
                state.snapshot.volume = val;
                Some(ShellAction::SetVolume(val))
            }
            HitTarget::ToggleMute => {
                state.muted = !state.muted;
                Some(ShellAction::ToggleMute(state.muted))
            }
            HitTarget::DismissNotification(id) => {
                state.dismiss_notification(id);
                Some(ShellAction::DismissNotification(id))
            }
            HitTarget::ClearNotifications => {
                state.clear_notifications();
                Some(ShellAction::ClearNotifications)
            }
            HitTarget::RebootAction => Some(ShellAction::RequestReboot),
            HitTarget::PowerAction => {
                if state.power_confirm_armed {
                    state.power_confirm_armed = false;
                    Some(ShellAction::RequestPowerOff)
                } else {
                    state.power_confirm_armed = true;
                    Some(ShellAction::PowerPrompted)
                }
            }
            HitTarget::SearchBar => None,
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<HitTarget> {
        self.hit_regions
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, target)| *target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::rgba_to_bgra_into;

    fn sample_state(panel: ActivePanel) -> ShellState {
        let snap = SystemSnapshot::capture();
        let apps = eon_services::discover_applications(20);
        ShellState::new(panel, snap, apps)
    }

    #[test]
    fn renders_all_panels_and_toggles_hit_targets() {
        let mut renderer = ShellRenderer::new(Theme::eon_dark());

        for panel in [ActivePanel::DockOnly, ActivePanel::ControlCenter, ActivePanel::AppMenu] {
            let mut state = sample_state(panel);
            let (w, h) = renderer.preferred_size(&state, 1080);
            let pixmap = renderer.render(&state, w, h);
            assert_eq!(pixmap.width(), w);
            assert_eq!(pixmap.height(), h);
            assert!(pixmap.data().iter().any(|&b| b != 0));

            let mut bgra = vec![0u8; (w * h * 4) as usize];
            rgba_to_bgra_into(&pixmap, &mut bgra);
            assert_eq!(bgra.len(), pixmap.data().len());

            if panel == ActivePanel::DockOnly {
                let action = renderer.handle_click(&mut state, 46.0, 46.0);
                assert_eq!(action, Some(ShellAction::PanelChanged(ActivePanel::ControlCenter)));
                let back = renderer.handle_click(&mut state, 46.0, 1034.0);
                assert_eq!(back, Some(ShellAction::PanelChanged(ActivePanel::AppMenu)));
            }
        }
    }

    #[test]
    fn renders_notifications_and_handles_dismiss_and_clear() {
        let mut renderer = ShellRenderer::new(Theme::eon_dark());
        let mut state = sample_state(ActivePanel::ControlCenter);
        state.with_demo_notifications();
        let (w, h) = renderer.preferred_size(&state, 1080);
        let _ = renderer.render(&state, w, h);

        let clear_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::ClearNotifications)
            .map(|(r, _)| *r)
            .expect("clear button hit region");

        let dismiss_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| matches!(t, HitTarget::DismissNotification(_)))
            .map(|(r, _)| *r)
            .expect("dismiss button hit region");

        let (dx, dy) = dismiss_rect.center();
        let dismissed = renderer.handle_click(&mut state, dx, dy);
        assert!(matches!(dismissed, Some(ShellAction::DismissNotification(_))));
        assert_eq!(state.notifications.items.len(), 2);

        let (cx, cy) = clear_rect.center();
        let cleared = renderer.handle_click(&mut state, cx, cy);
        assert_eq!(cleared, Some(ShellAction::ClearNotifications));
        assert!(state.notifications.items.is_empty());
    }
}
