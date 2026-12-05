//! Eon-Shell 2D UI renderer (`tiny-skia` + `cosmic-text` + `taffy`), state machine,
//! smooth panel animation, dynamic dock model, and pointer hit-testing.

pub mod app_menu;
pub mod control_center;
pub mod dock;
pub mod draw;
pub mod status_ring;
pub mod text;

use app_menu::render_app_menu;
use control_center::render_control_center;
use dock::render_dock;
use draw::{draw_check_icon, draw_plus_icon, fill_rounded_rect, stroke_rounded_rect, Rect};
use eon_services::{
    AppEntry, AudioStatus, DbusStatus, NotificationItem, NotificationStore, PinnedApp,
    SystemSnapshot,
};
use eon_theme::{Rgba, Theme};
use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;
use text::TextEngine;
use tiny_skia::{Pixmap, PremultipliedColorU8};

const PANEL_ANIM_DURATION_MS: f32 = 220.0;

/// Active panel configuration for the Eon-Shell desktop surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePanel {
    DockOnly,
    ControlCenter,
    AppMenu,
}

/// Live Wayland toplevel window reported by `zwlr_foreign_toplevel_manager_v1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningAppWindow {
    pub handle_id: u64,
    pub app_id: String,
    pub title: String,
    pub activated: bool,
    pub minimized: bool,
}

/// Unified dock slot rendered between the Status Ring and Launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockItemView {
    pub name: String,
    pub exec: Option<String>,
    pub app_id: String,
    pub terminal: bool,
    pub badge_text: String,
    pub accent_rgb: [u8; 3],
    pub pinned: bool,
    pub running_handles: Vec<u64>,
    pub activated: bool,
}

/// Interactive element hit target recorded during frame layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HitTarget {
    ToggleControlCenter,
    ToggleAppMenu,
    DockItem(usize),
    LaunchApp(usize),
    ContextMenuPrimary,
    ContextMenuPin,
    QuickToggle(usize),
    BrightnessSlider(Rect),
    VolumeSlider(Rect),
    ToggleMute,
    DismissNotification(u32),
    ClearNotifications,
    RebootAction,
    LogoutAction,
    PowerAction,
    SearchBar,
}

/// Target item for a floating right-click context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuTarget {
    AppMenuItem(usize),
    DockItem(usize),
}

/// Floating context menu state triggered by right-clicking an app or Dock icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextMenuState {
    pub target: ContextMenuTarget,
    pub anchor_x: f32,
    pub anchor_y: f32,
}

/// Action emitted back to the Wayland host loop after a click, drag, or pin action.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellAction {
    PanelChanged(ActivePanel),
    ContextMenuChanged,
    LaunchAppEntry(AppEntry),
    ActivateToplevel(u64),
    SavePinnedApps(Vec<PinnedApp>),
    ToggleChanged(usize, bool),
    SetBrightness(f32),
    SetVolume(f32),
    ToggleMute(bool),
    DismissNotification(u32),
    ClearNotifications,
    PowerPrompted,
    RequestPowerOff,
    RequestReboot,
    RequestLogout,
}

/// Complete mutable UI state of Eon-Shell.
pub struct ShellState {
    pub active_panel: ActivePanel,
    pub visual_panel: ActivePanel,
    pub anim_progress: f32,
    anim_from: f32,
    anim_target: f32,
    anim_start: Option<Instant>,
    pub context_menu: Option<ContextMenuState>,
    pub snapshot: SystemSnapshot,
    pub apps: Vec<AppEntry>,
    pub pinned_apps: Vec<PinnedApp>,
    pub running_windows: Vec<RunningAppWindow>,
    pub notifications: NotificationStore,
    /// `[Wi-Fi, Bluetooth, DND, Night Light, Performance]`
    pub toggles: [bool; 5],
    pub muted: bool,
    pub power_confirm_armed: bool,
    pub hovered: Option<HitTarget>,
    pub dirty: bool,
}

impl ShellState {
    pub fn new(
        active_panel: ActivePanel,
        snapshot: SystemSnapshot,
        apps: Vec<AppEntry>,
        pinned_apps: Vec<PinnedApp>,
    ) -> Self {
        let wifi_on = snapshot.wifi_available && snapshot.wifi_enabled;
        let bt_on = snapshot.bluetooth_available && snapshot.devices.bluetooth_on;
        let perf_on = snapshot.power_profile_available && snapshot.performance_mode;
        let muted = snapshot.muted;
        let settled = if active_panel == ActivePanel::DockOnly {
            0.0
        } else {
            1.0
        };
        Self {
            active_panel,
            visual_panel: active_panel,
            anim_progress: settled,
            anim_from: settled,
            anim_target: settled,
            anim_start: None,
            context_menu: None,
            snapshot,
            apps,
            pinned_apps,
            running_windows: Vec::new(),
            notifications: NotificationStore::default(),
            toggles: [wifi_on, bt_on, false, false, perf_on],
            muted,
            power_confirm_armed: false,
            hovered: None,
            dirty: true,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.anim_start.is_some()
    }

    /// Returns the drawer panel that should currently occupy compositor geometry during transitions.
    pub fn effective_panel(&self) -> ActivePanel {
        if self.visual_panel != ActivePanel::DockOnly
            && (self.anim_progress > 0.001 || self.is_animating())
        {
            self.visual_panel
        } else {
            self.active_panel
        }
    }

    /// Initiates a smooth 220ms `ease-out cubic` transition to `next`.
    pub fn set_panel(&mut self, next: ActivePanel) {
        self.context_menu = None;
        if next == self.active_panel && !self.is_animating() {
            return;
        }
        if next == ActivePanel::DockOnly {
            self.active_panel = ActivePanel::DockOnly;
            self.anim_from = self.anim_progress;
            self.anim_target = 0.0;
            self.anim_start = Some(Instant::now());
        } else {
            if self.visual_panel != ActivePanel::DockOnly && self.visual_panel != next {
                self.anim_from = 0.15;
            } else {
                self.anim_from = self.anim_progress;
            }
            self.active_panel = next;
            self.visual_panel = next;
            self.anim_target = 1.0;
            self.anim_start = Some(Instant::now());
        }
        self.dirty = true;
    }

    /// Advances active slide animation cleanly. Returns `true` if a redraw is required.
    pub fn step_animation(&mut self, now: Instant) -> bool {
        let Some(start) = self.anim_start else {
            return false;
        };
        let elapsed_ms = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
        let raw = (elapsed_ms / PANEL_ANIM_DURATION_MS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - raw).powi(3);
        self.anim_progress =
            (self.anim_from + (self.anim_target - self.anim_from) * eased).clamp(0.0, 1.0);
        if raw >= 1.0 {
            self.anim_progress = self.anim_target;
            self.anim_start = None;
            if self.active_panel == ActivePanel::DockOnly {
                self.visual_panel = ActivePanel::DockOnly;
            }
        }
        self.dirty = true;
        true
    }

    pub fn set_running_windows(&mut self, windows: Vec<RunningAppWindow>) {
        if self.running_windows != windows {
            self.running_windows = windows;
            self.dirty = true;
        }
    }

    pub fn is_app_pinned(&self, app: &AppEntry) -> bool {
        self.pinned_apps.iter().any(|p| p.matches_app(app))
    }

    /// Computes dynamic Dock entries: user-pinned apps first, followed by live unpinned running apps.
    pub fn dock_items(&self) -> Vec<DockItemView> {
        let mut matched_handles = HashSet::new();
        let mut items = Vec::with_capacity(self.pinned_apps.len() + self.running_windows.len());

        for pinned in &self.pinned_apps {
            let mut running_handles = Vec::new();
            let mut activated = false;
            for win in &self.running_windows {
                if is_internal_eon_window(&win.app_id) || matched_handles.contains(&win.handle_id) {
                    continue;
                }
                if pinned.matches_window(&win.app_id, &win.title) {
                    matched_handles.insert(win.handle_id);
                    running_handles.push(win.handle_id);
                    activated |= win.activated;
                }
            }
            items.push(DockItemView {
                name: pinned.name.clone(),
                exec: Some(pinned.exec.clone()),
                app_id: pinned.app_id.clone(),
                terminal: pinned.terminal,
                badge_text: pinned.badge_text.clone(),
                accent_rgb: pinned.accent_rgb,
                pinned: true,
                running_handles,
                activated,
            });
        }

        // Group remaining unmatched running Wayland windows by app_id/title.
        let mut unpinned_keys: Vec<String> = Vec::new();
        for win in &self.running_windows {
            if is_internal_eon_window(&win.app_id) || matched_handles.contains(&win.handle_id) {
                continue;
            }
            let key = window_group_key(win);
            if let Some(pos) = unpinned_keys.iter().position(|k| *k == key) {
                let target_idx = self.pinned_apps.len() + pos;
                items[target_idx].running_handles.push(win.handle_id);
                items[target_idx].activated |= win.activated;
            } else {
                unpinned_keys.push(key.clone());
                let (name, exec, app_id, terminal, badge_text, accent_rgb) =
                    resolve_window_metadata(&self.apps, win, &key);
                items.push(DockItemView {
                    name,
                    exec,
                    app_id,
                    terminal,
                    badge_text,
                    accent_rgb,
                    pinned: false,
                    running_handles: vec![win.handle_id],
                    activated: win.activated,
                });
            }
        }

        items
    }

    /// Pins or unpins an application from the `Menu Apps` list.
    pub fn toggle_pin_app_entry(&mut self, app_idx: usize) -> Option<Vec<PinnedApp>> {
        let app = self.apps.get(app_idx)?.clone();
        if let Some(pos) = self.pinned_apps.iter().position(|p| p.matches_app(&app)) {
            self.pinned_apps.remove(pos);
        } else {
            self.pinned_apps.push(PinnedApp::from_app_entry(&app));
        }
        self.dirty = true;
        Some(self.pinned_apps.clone())
    }

    /// Pins a currently running Dock item or unpins an already pinned Dock item.
    pub fn toggle_pin_dock_item(&mut self, dock_idx: usize) -> Option<Vec<PinnedApp>> {
        let items = self.dock_items();
        let item = items.get(dock_idx)?;
        if item.pinned {
            self.pinned_apps.retain(|p| {
                !(p.app_id.eq_ignore_ascii_case(&item.app_id)
                    && Some(p.exec.as_str()) == item.exec.as_deref())
            });
            self.dirty = true;
            return Some(self.pinned_apps.clone());
        }

        // Pin running app, enriching exec/terminal from discovered .desktop entries if possible.
        if let Some(app) = find_matching_app(&self.apps, &item.app_id, &item.name) {
            if !self.is_app_pinned(app) {
                self.pinned_apps.push(PinnedApp::from_app_entry(app));
            }
        } else {
            let exec = item
                .exec
                .clone()
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| item.app_id.clone());
            if exec.is_empty() {
                return None;
            }
            self.pinned_apps.push(PinnedApp {
                name: item.name.clone(),
                exec,
                app_id: item.app_id.to_ascii_lowercase(),
                terminal: item.terminal,
                badge_text: item.badge_text.clone(),
                accent_rgb: item.accent_rgb,
            });
        }
        self.dirty = true;
        Some(self.pinned_apps.clone())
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
        self.toggles[0] = self.snapshot.wifi_available && self.snapshot.wifi_enabled;
        self.toggles[1] = self.snapshot.bluetooth_available && self.snapshot.devices.bluetooth_on;
        self.toggles[4] = self.snapshot.power_profile_available && self.snapshot.performance_mode;
        self.muted = audio.muted;
        self.dirty = true;
    }

    /// Populates sample notifications strictly when `--demo-notifications` is passed on CLI.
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
        ];
        for item in samples {
            self.notifications.push(item);
        }
        self.dirty = true;
    }
}

fn is_internal_eon_window(app_id: &str) -> bool {
    let lower = app_id.trim().to_ascii_lowercase();
    lower.starts_with("dev.eon.") || matches!(lower.as_str(), "eon-shell" | "eon-greeter" | "eon-wallpaper")
}

fn window_group_key(win: &RunningAppWindow) -> String {
    let id = win.app_id.trim().to_ascii_lowercase();
    if !id.is_empty() {
        return id;
    }
    let title = win.title.trim().to_ascii_lowercase();
    if !title.is_empty() {
        return title;
    }
    format!("window-{}", win.handle_id)
}

fn find_matching_app<'a>(
    apps: &'a [AppEntry],
    app_id: &str,
    name_or_title: &str,
) -> Option<&'a AppEntry> {
    let wid = app_id.trim().to_ascii_lowercase();
    if !wid.is_empty() {
        if let Some(found) = apps.iter().find(|a| {
            a.desktop_id.eq_ignore_ascii_case(&wid)
                || a.exec
                    .split_whitespace()
                    .next()
                    .and_then(|p| Path::new(p).file_name())
                    .and_then(|n| n.to_str())
                    .is_some_and(|bin| bin.eq_ignore_ascii_case(&wid))
        }) {
            return Some(found);
        }
    }
    let low_title = name_or_title.trim().to_ascii_lowercase();
    if !low_title.is_empty() {
        return apps.iter().find(|a| a.name.eq_ignore_ascii_case(&low_title));
    }
    None
}

fn resolve_window_metadata(
    apps: &[AppEntry],
    win: &RunningAppWindow,
    key: &str,
) -> (String, Option<String>, String, bool, String, [u8; 3]) {
    if let Some(app) = find_matching_app(apps, &win.app_id, &win.title) {
        return (
            app.name.clone(),
            Some(app.exec.clone()),
            app.desktop_id.clone(),
            app.terminal,
            app.badge_text.clone(),
            app.accent_rgb,
        );
    }

    let display = if !win.app_id.trim().is_empty() {
        win.app_id
            .split('.')
            .next_back()
            .unwrap_or(&win.app_id)
            .to_string()
    } else if !win.title.trim().is_empty() {
        win.title.clone()
    } else {
        "App".to_string()
    };

    let mut badge: String = display
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|part| part.chars().next())
        .take(2)
        .collect();
    if badge.len() < 2 {
        badge = display.chars().take(2).collect();
    }
    badge = badge.to_uppercase();

    const PALETTE: [[u8; 3]; 6] = [
        [64, 174, 181],
        [66, 133, 244],
        [77, 196, 99],
        [232, 138, 62],
        [156, 114, 232],
        [224, 92, 116],
    ];
    let hash: usize = key.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    let accent_rgb = PALETTE[hash % PALETTE.len()];

    let exec = (!win.app_id.trim().is_empty()).then(|| win.app_id.trim().to_string());
    (display, exec, key.to_string(), false, badge, accent_rgb)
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

    /// Computes desired `(width, height)` in pixels for the current shell geometry.
    pub fn preferred_size(&self, state: &ShellState, height: u32) -> (u32, u32) {
        let h = height.max(320);
        let scale = Theme::scale_for_height(h);
        let base_w = match state.effective_panel() {
            ActivePanel::DockOnly => {
                if state.context_menu.is_some() {
                    Theme::DOCK_WIDTH + 190.0
                } else {
                    Theme::DOCK_WIDTH
                }
            }
            ActivePanel::ControlCenter => Theme::CONTROL_TOTAL_WIDTH,
            ActivePanel::AppMenu => Theme::APPS_TOTAL_WIDTH,
        };
        ((base_w * scale).round() as u32, h)
    }

    /// Renders a complete frame (including active slide animation) into an RGBA `Pixmap`.
    pub fn render(&mut self, state: &ShellState, width: u32, height: u32) -> Pixmap {
        let w = width.max(1);
        let h = height.max(1);
        let mut pixmap = Pixmap::new(w, h).expect("valid pixmap dimensions");
        self.hit_regions.clear();

        let scale = Theme::scale_for_height(h);
        let fw = w as f32;
        let fh = h as f32;
        let p = state.anim_progress.clamp(0.0, 1.0);
        let mut dock_x = 0.0_f32;
        let mut dock_w = (Theme::DOCK_WIDTH * scale).min(fw);

        match state.effective_panel() {
            ActivePanel::DockOnly => {
                let dock_rect = Rect::new(0.0, 0.0, dock_w, fh);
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
                dock_w = (Theme::DOCK_WIDTH * scale).min(fw * 0.35);
                let full_drawer_w = (fw - dock_w).max(200.0);
                let slide_x = full_drawer_w * (p - 1.0);
                dock_x = slide_x + full_drawer_w;
                let drawer_rect = Rect::new(slide_x, 0.0, full_drawer_w, fh);
                let dock_rect = Rect::new(dock_x, 0.0, dock_w, fh);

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
                dock_w = (Theme::DOCK_WIDTH * scale).min(fw * 0.35);
                let full_drawer_w = (fw - dock_w).max(200.0);
                let dock_rect = Rect::new(0.0, 0.0, dock_w, fh);
                let drawer_x = dock_w - full_drawer_w * (1.0 - p);
                let drawer_rect = Rect::new(drawer_x, 0.0, full_drawer_w, fh);

                render_app_menu(
                    &mut pixmap,
                    &mut self.text,
                    &self.theme,
                    state,
                    drawer_rect,
                    scale,
                    &mut self.hit_regions,
                );

                // Clip sliding App Menu cleanly behind the Dock rail.
                self.hit_regions.retain(|(rect, _)| rect.center().0 >= dock_w);
                let clip_w = (dock_w.floor() as usize).min(w as usize);
                if clip_w > 0 {
                    let stride = w as usize;
                    let pixels = pixmap.pixels_mut();
                    for row in 0..(h as usize) {
                        let start = row * stride;
                        pixels[start..(start + clip_w)].fill(PremultipliedColorU8::TRANSPARENT);
                    }
                }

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
        }

        if let Some(menu) = state.context_menu {
            render_context_menu(
                &mut pixmap,
                &mut self.text,
                &self.theme,
                state,
                menu,
                dock_x,
                dock_w,
                fw,
                fh,
                scale,
                &mut self.hit_regions,
            );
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

    /// Dispatches a left pointer click at `(x, y)` against the latest hit map.
    pub fn handle_click(&self, state: &mut ShellState, x: f32, y: f32) -> Option<ShellAction> {
        let hit = self.hit_test(x, y);

        if let Some(menu) = state.context_menu {
            state.context_menu = None;
            state.dirty = true;
            return match hit {
                Some(HitTarget::ContextMenuPin) => match menu.target {
                    ContextMenuTarget::AppMenuItem(idx) => state
                        .toggle_pin_app_entry(idx)
                        .map(ShellAction::SavePinnedApps)
                        .or(Some(ShellAction::ContextMenuChanged)),
                    ContextMenuTarget::DockItem(idx) => state
                        .toggle_pin_dock_item(idx)
                        .map(ShellAction::SavePinnedApps)
                        .or(Some(ShellAction::ContextMenuChanged)),
                },
                Some(HitTarget::ContextMenuPrimary) => match menu.target {
                    ContextMenuTarget::AppMenuItem(idx) => {
                        let Some(app) = state.apps.get(idx).cloned() else {
                            return Some(ShellAction::ContextMenuChanged);
                        };
                        state.set_panel(ActivePanel::DockOnly);
                        Some(ShellAction::LaunchAppEntry(app))
                    }
                    ContextMenuTarget::DockItem(idx) => {
                        let items = state.dock_items();
                        let Some(item) = items.get(idx).cloned() else {
                            return Some(ShellAction::ContextMenuChanged);
                        };
                        if let Some(&handle_id) = item.running_handles.first() {
                            Some(ShellAction::ActivateToplevel(handle_id))
                        } else if let Some(exec) = item.exec {
                            Some(ShellAction::LaunchAppEntry(AppEntry {
                                name: item.name,
                                exec,
                                desktop_id: item.app_id,
                                terminal: item.terminal,
                                icon_name: String::new(),
                                badge_text: item.badge_text,
                                accent_rgb: item.accent_rgb,
                            }))
                        } else {
                            Some(ShellAction::ContextMenuChanged)
                        }
                    }
                },
                _ => Some(ShellAction::ContextMenuChanged),
            };
        }

        let target = hit?;
        if target != HitTarget::PowerAction {
            state.power_confirm_armed = false;
        }
        state.dirty = true;

        match target {
            HitTarget::ToggleControlCenter => {
                let next = match state.active_panel {
                    ActivePanel::ControlCenter => ActivePanel::DockOnly,
                    _ => ActivePanel::ControlCenter,
                };
                state.set_panel(next);
                Some(ShellAction::PanelChanged(next))
            }
            HitTarget::ToggleAppMenu => {
                let next = match state.active_panel {
                    ActivePanel::AppMenu => ActivePanel::DockOnly,
                    _ => ActivePanel::AppMenu,
                };
                state.set_panel(next);
                Some(ShellAction::PanelChanged(next))
            }
            HitTarget::DockItem(idx) => {
                let items = state.dock_items();
                let item = items.get(idx)?.clone();
                if let Some(&handle_id) = item.running_handles.first() {
                    Some(ShellAction::ActivateToplevel(handle_id))
                } else {
                    item.exec.map(|exec| {
                        ShellAction::LaunchAppEntry(AppEntry {
                            name: item.name,
                            exec,
                            desktop_id: item.app_id,
                            terminal: item.terminal,
                            icon_name: String::new(),
                            badge_text: item.badge_text,
                            accent_rgb: item.accent_rgb,
                        })
                    })
                }
            }
            HitTarget::LaunchApp(idx) => {
                let app = state.apps.get(idx)?.clone();
                state.set_panel(ActivePanel::DockOnly);
                Some(ShellAction::LaunchAppEntry(app))
            }
            HitTarget::ContextMenuPrimary | HitTarget::ContextMenuPin => None,
            HitTarget::QuickToggle(idx) => {
                let available = match idx {
                    0 => state.snapshot.wifi_available,
                    1 => state.snapshot.bluetooth_available,
                    4 => state.snapshot.power_profile_available,
                    _ => true,
                };
                if !available || idx >= state.toggles.len() {
                    return None;
                }
                state.toggles[idx] = !state.toggles[idx];
                if idx == 0 {
                    state.snapshot.wifi_enabled = state.toggles[idx];
                } else if idx == 1 {
                    state.snapshot.devices.bluetooth_on = state.toggles[idx];
                } else if idx == 4 {
                    state.snapshot.performance_mode = state.toggles[idx];
                }
                Some(ShellAction::ToggleChanged(idx, state.toggles[idx]))
            }
            HitTarget::BrightnessSlider(rect) => {
                if !state.snapshot.backlight_available {
                    return None;
                }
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
            HitTarget::LogoutAction => Some(ShellAction::RequestLogout),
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

    /// Dispatches a right pointer click at `(x, y)` to open/close the context menu.
    pub fn handle_right_click(&self, state: &mut ShellState, x: f32, y: f32) -> Option<ShellAction> {
        let target = self.hit_test(x, y);
        match target {
            Some(HitTarget::LaunchApp(idx)) => {
                state.context_menu = Some(ContextMenuState {
                    target: ContextMenuTarget::AppMenuItem(idx),
                    anchor_x: x,
                    anchor_y: y,
                });
                state.dirty = true;
                Some(ShellAction::ContextMenuChanged)
            }
            Some(HitTarget::DockItem(idx)) => {
                state.context_menu = Some(ContextMenuState {
                    target: ContextMenuTarget::DockItem(idx),
                    anchor_x: x,
                    anchor_y: y,
                });
                state.dirty = true;
                Some(ShellAction::ContextMenuChanged)
            }
            _ => {
                if state.context_menu.take().is_some() {
                    state.dirty = true;
                    Some(ShellAction::ContextMenuChanged)
                } else {
                    None
                }
            }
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

#[allow(clippy::too_many_arguments)]
fn render_context_menu(
    pixmap: &mut Pixmap,
    text: &mut TextEngine,
    theme: &Theme,
    state: &ShellState,
    menu: ContextMenuState,
    dock_x: f32,
    dock_w: f32,
    fw: f32,
    fh: f32,
    scale: f32,
    hits: &mut Vec<(Rect, HitTarget)>,
) {
    let (primary_label, is_pinned) = match menu.target {
        ContextMenuTarget::AppMenuItem(idx) => {
            let Some(app) = state.apps.get(idx) else {
                return;
            };
            ("Open", state.is_app_pinned(app))
        }
        ContextMenuTarget::DockItem(idx) => {
            let items = state.dock_items();
            let Some(item) = items.get(idx) else {
                return;
            };
            let primary = if item.running_handles.is_empty() {
                "Open"
            } else {
                "Focus"
            };
            (primary, item.pinned)
        }
    };

    let menu_w = 176.0 * scale;
    let menu_h = 82.0 * scale;
    let radius = 10.0 * scale;

    let raw_x = match menu.target {
        ContextMenuTarget::DockItem(_) => {
            let right_side = dock_x + dock_w + 8.0 * scale;
            if right_side + menu_w + 8.0 * scale <= fw {
                right_side
            } else {
                (dock_x - menu_w - 8.0 * scale).max(8.0 * scale)
            }
        }
        ContextMenuTarget::AppMenuItem(_) => menu.anchor_x,
    };
    let min_x = match menu.target {
        ContextMenuTarget::AppMenuItem(_) => dock_w + 8.0 * scale,
        ContextMenuTarget::DockItem(_) => 8.0 * scale,
    };
    let max_x = (fw - menu_w - 8.0 * scale).max(min_x);
    let menu_x = raw_x.clamp(min_x, max_x);
    let max_y = (fh - menu_h - 12.0 * scale).max(12.0 * scale);
    let menu_y = menu.anchor_y.clamp(12.0 * scale, max_y);

    let card = Rect::new(menu_x, menu_y, menu_w, menu_h);
    fill_rounded_rect(pixmap, card, [radius; 4], Rgba(18, 25, 31, 244));
    stroke_rounded_rect(
        pixmap,
        card,
        [radius; 4],
        1.2,
        theme.accent_teal.with_alpha(150),
    );

    let row_pad = 6.0 * scale;
    let row_h = 33.0 * scale;
    let row1 = Rect::new(menu_x + row_pad, menu_y + row_pad, menu_w - row_pad * 2.0, row_h);
    let row2 = Rect::new(
        menu_x + row_pad,
        menu_y + row_pad + row_h + 4.0 * scale,
        menu_w - row_pad * 2.0,
        row_h,
    );

    let primary_hovered = state.hovered == Some(HitTarget::ContextMenuPrimary);
    if primary_hovered {
        fill_rounded_rect(pixmap, row1, [7.0 * scale; 4], theme.pill_active_fill);
    }
    text.draw_text(
        pixmap,
        primary_label,
        row1.x + 28.0 * scale,
        row1.y + 8.0 * scale,
        row1.w - 34.0 * scale,
        13.5 * scale,
        true,
        false,
        theme.text_primary,
    );
    hits.push((row1, HitTarget::ContextMenuPrimary));

    let pin_hovered = state.hovered == Some(HitTarget::ContextMenuPin);
    if pin_hovered {
        fill_rounded_rect(
            pixmap,
            row2,
            [7.0 * scale; 4],
            if is_pinned {
                theme.danger_fill
            } else {
                theme.pill_active_fill
            },
        );
    }
    let icon_cx = row2.x + 14.0 * scale;
    let icon_cy = row2.center().1;
    if is_pinned {
        draw_check_icon(pixmap, icon_cx, icon_cy, 15.0 * scale, theme.accent_teal);
    } else {
        draw_plus_icon(pixmap, icon_cx, icon_cy, 15.0 * scale, theme.accent_teal);
    }
    text.draw_text(
        pixmap,
        if is_pinned {
            "Unpin from Dock"
        } else {
            "Pin to Dock"
        },
        row2.x + 28.0 * scale,
        row2.y + 8.0 * scale,
        row2.w - 34.0 * scale,
        13.5 * scale,
        true,
        false,
        theme.text_primary,
    );
    hits.push((row2, HitTarget::ContextMenuPin));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::rgba_to_bgra_into;
    use std::time::Duration;

    fn sample_state(panel: ActivePanel) -> ShellState {
        let snap = SystemSnapshot::capture();
        let apps = vec![AppEntry {
            name: "Foot".into(),
            exec: "foot".into(),
            desktop_id: "foot".into(),
            terminal: false,
            icon_name: "foot".into(),
            badge_text: "FO".into(),
            accent_rgb: [64, 174, 181],
        }];
        ShellState::new(panel, snap, apps, Vec::new())
    }

    #[test]
    fn renders_all_panels_and_toggles_hit_targets() {
        let mut renderer = ShellRenderer::new(Theme::eon_dark());

        for panel in [
            ActivePanel::DockOnly,
            ActivePanel::ControlCenter,
            ActivePanel::AppMenu,
        ] {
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
                assert_eq!(
                    action,
                    Some(ShellAction::PanelChanged(ActivePanel::ControlCenter))
                );
                let back = renderer.handle_click(&mut state, 46.0, 1034.0);
                assert_eq!(back, Some(ShellAction::PanelChanged(ActivePanel::AppMenu)));
            }
        }
    }

    #[test]
    fn dock_starts_empty_and_updates_from_pins_and_running_windows() {
        let mut state = sample_state(ActivePanel::DockOnly);
        assert!(state.dock_items().is_empty());

        // A live Wayland window dynamically appears in Dock even when unpinned.
        state.set_running_windows(vec![RunningAppWindow {
            handle_id: 7,
            app_id: "foot".into(),
            title: "andrii@eon".into(),
            activated: true,
            minimized: false,
        }]);
        let items = state.dock_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "Foot");
        assert!(!items[0].pinned);
        assert_eq!(items[0].running_handles, vec![7]);

        // Pinning the running app keeps it in Dock even after closing its window.
        let pinned = state.toggle_pin_dock_item(0).expect("pinned running app");
        assert_eq!(pinned.len(), 1);
        state.set_running_windows(Vec::new());
        let after_close = state.dock_items();
        assert_eq!(after_close.len(), 1);
        assert!(after_close[0].pinned);
        assert!(after_close[0].running_handles.is_empty());

        // Unpinning returns Dock to empty.
        let unpinned = state.toggle_pin_dock_item(0).expect("unpinned app");
        assert!(unpinned.is_empty());
        assert!(state.dock_items().is_empty());
    }

    #[test]
    fn animates_panel_opening_and_closing_smoothly() {
        let mut state = sample_state(ActivePanel::DockOnly);
        assert_eq!(state.effective_panel(), ActivePanel::DockOnly);

        state.set_panel(ActivePanel::ControlCenter);
        let t0 = state.anim_start.expect("opening animation started");
        assert!(state.step_animation(t0 + Duration::from_millis(110)));
        assert!(state.anim_progress > 0.0 && state.anim_progress < 1.0);
        assert_eq!(state.effective_panel(), ActivePanel::ControlCenter);

        assert!(state.step_animation(t0 + Duration::from_millis(260)));
        assert!((state.anim_progress - 1.0).abs() < f32::EPSILON);
        assert!(!state.is_animating());

        state.set_panel(ActivePanel::DockOnly);
        let t1 = state.anim_start.expect("closing animation started");
        assert!(state.step_animation(t1 + Duration::from_millis(110)));
        assert_eq!(state.effective_panel(), ActivePanel::ControlCenter);

        assert!(state.step_animation(t1 + Duration::from_millis(260)));
        assert!((state.anim_progress - 0.0).abs() < f32::EPSILON);
        assert_eq!(state.effective_panel(), ActivePanel::DockOnly);
    }

    #[test]
    fn right_click_opens_context_menu_and_pins_app_to_dock() {
        let mut renderer = ShellRenderer::new(Theme::eon_dark());
        let mut state = sample_state(ActivePanel::AppMenu);
        let (w, h) = renderer.preferred_size(&state, 1080);
        let _ = renderer.render(&state, w, h);

        let app_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::LaunchApp(0))
            .map(|(r, _)| *r)
            .expect("app tile hit region");

        let opened = renderer.handle_right_click(&mut state, app_rect.center().0, app_rect.center().1);
        assert_eq!(opened, Some(ShellAction::ContextMenuChanged));
        assert!(matches!(
            state.context_menu,
            Some(ContextMenuState {
                target: ContextMenuTarget::AppMenuItem(0),
                ..
            })
        ));

        let _ = renderer.render(&state, w, h);
        let pin_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::ContextMenuPin)
            .map(|(r, _)| *r)
            .expect("Pin to Dock item hit region");

        let saved = renderer.handle_click(&mut state, pin_rect.center().0, pin_rect.center().1);
        assert!(matches!(saved, Some(ShellAction::SavePinnedApps(ref list)) if list.len() == 1));
        assert!(state.context_menu.is_none());
        assert_eq!(state.dock_items().len(), 1);

        // Switching back to DockOnly and right-clicking Dock item expands surface width & unpins cleanly.
        state.active_panel = ActivePanel::DockOnly;
        state.visual_panel = ActivePanel::DockOnly;
        state.anim_progress = 0.0;
        let (dock_w, _) = renderer.preferred_size(&state, 1080);
        let _ = renderer.render(&state, dock_w, 1080);

        let dock_item_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::DockItem(0))
            .map(|(r, _)| *r)
            .expect("dock item hit region");

        let dock_menu = renderer.handle_right_click(
            &mut state,
            dock_item_rect.center().0,
            dock_item_rect.center().1,
        );
        assert_eq!(dock_menu, Some(ShellAction::ContextMenuChanged));
        let (expanded_w, _) = renderer.preferred_size(&state, 1080);
        assert!(expanded_w > dock_w);

        let _ = renderer.render(&state, expanded_w, 1080);
        let unpin_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::ContextMenuPin)
            .map(|(r, _)| *r)
            .expect("Unpin from Dock item hit region");

        let removed =
            renderer.handle_click(&mut state, unpin_rect.center().0, unpin_rect.center().1);
        assert!(matches!(removed, Some(ShellAction::SavePinnedApps(ref list)) if list.is_empty()));
        assert!(state.dock_items().is_empty());
        assert_eq!(renderer.preferred_size(&state, 1080).0, dock_w);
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
        assert_eq!(state.notifications.items.len(), 1);

        let (cx, cy) = clear_rect.center();
        let cleared = renderer.handle_click(&mut state, cx, cy);
        assert_eq!(cleared, Some(ShellAction::ClearNotifications));
        assert!(state.notifications.items.is_empty());
    }

    #[test]
    fn dock_ring_clock_becomes_shutdown_button_when_control_center_opens() {
        let mut renderer = ShellRenderer::new(Theme::eon_dark());
        let mut state = sample_state(ActivePanel::ControlCenter);
        let (w, h) = renderer.preferred_size(&state, 1080);
        let _ = renderer.render(&state, w, h);

        // Top Dock status ring turns into Shutdown, with Reboot & Logout directly below it.
        let power_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::PowerAction)
            .map(|(r, _)| *r)
            .expect("PowerAction in Dock ring when ControlCenter is open");
        let reboot_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::RebootAction)
            .map(|(r, _)| *r)
            .expect("RebootAction below Dock ring when ControlCenter is open");
        let logout_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::LogoutAction)
            .map(|(r, _)| *r)
            .expect("LogoutAction below Reboot when ControlCenter is open");
        assert!(power_rect.x > 400.0);
        assert!(reboot_rect.y > power_rect.y);
        assert!(logout_rect.y > reboot_rect.y);

        let logout =
            renderer.handle_click(&mut state, logout_rect.center().0, logout_rect.center().1);
        assert_eq!(logout, Some(ShellAction::RequestLogout));

        let armed = renderer.handle_click(&mut state, power_rect.center().0, power_rect.center().1);
        assert_eq!(armed, Some(ShellAction::PowerPrompted));
        assert!(state.power_confirm_armed);

        let close_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, t)| *t == HitTarget::ToggleControlCenter)
            .map(|(r, _)| *r)
            .expect("collapse chevron in ControlCenter header");
        let closed = renderer.handle_click(&mut state, close_rect.center().0, close_rect.center().1);
        assert_eq!(closed, Some(ShellAction::PanelChanged(ActivePanel::DockOnly)));
    }
}
