mod dock_ring;
mod ring;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use eon_core::ipc;
use eon_core::menu::{ContextMenuItem, show_context_menu};
use eon_core::pins;
use eon_core::telemetry::{self, TelemetrySnapshot};
use eon_core::toplevel::{ToplevelClient, ToplevelCmd, ToplevelInfo};
use gtk4::cairo;
use gtk4::gdk::Display;
use gtk4::gdk_pixbuf::Pixbuf;
use gtk4::gio::prelude::AppInfoExt;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Button, DrawingArea, EventControllerMotion, EventSequenceState, Fixed, GestureClick,
    GestureDrag, IconTheme, Image, Orientation, Overlay, PolicyType, PositionType, Revealer,
    RevealerTransitionType, ScrolledWindow, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use libadwaita as adw;
use libadwaita::prelude::AdwApplicationWindowExt;

use dock_ring::{
    DockRingKind, DockRingOverlay, RING_SLOT_SIZE, TileMask, WorkspaceRingOverlay,
};
use ring::{OsdKind, TelemetryRingWidget};

const APP_ID: &str = "org.eonos.Dock";
const DOCK_WIDTH: i32 = 62;
const RING_SIZE: i32 = 46;
const SLOT_GAP: f64 = 10.0;
const SLOT_STEP: f64 = RING_SLOT_SIZE as f64 + SLOT_GAP;
const SLOT_X: f64 = (DOCK_WIDTH - RING_SLOT_SIZE) as f64 * 0.5;
const HOLD_TO_DRAG_MS: u64 = 180;
const DOCK_CSS: &str = include_str!("../style.css");

struct AmbienceCache {
    mtime: Option<SystemTime>,
    pixbuf: Option<Pixbuf>,
}

fn toggle_expo_signal() {
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let pid_str = name.to_string_lossy();
            if !pid_str.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
                && matches!(comm.trim(), "eon-frame" | "labwc")
            {
                let _ = std::process::Command::new("kill")
                    .args(["-USR2", &pid_str])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                return;
            }
        }
    }
    if !std::process::Command::new("pkill")
        .args(["-USR2", "-x", "eon-frame"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        let _ = std::process::Command::new("pkill")
            .args(["-USR2", "-x", "labwc"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

fn read_workspace_state() -> Option<(u8, u64, bool)> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok()?;
    let text = fs::read_to_string(Path::new(&runtime).join("eon-workspace.state")).ok()?;
    dock_ring::parse_workspace_state(&text)
}

fn ambience_blur_path() -> Option<PathBuf> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok()?;
    let p = PathBuf::from(runtime).join("eon-ambience-blur.png");
    p.is_file().then_some(p)
}

fn build_ambience_backdrop() -> DrawingArea {
    let area = DrawingArea::new();
    area.add_css_class("eon-dock-ambience");
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_can_target(false);

    let cache = Rc::new(RefCell::new(AmbienceCache {
        mtime: None,
        pixbuf: None,
    }));

    area.set_draw_func(move |widget, cr, w, h| {
        if w <= 0 || h <= 0 {
            return;
        }
        let mut guard = cache.borrow_mut();
        if let Some(path) = ambience_blur_path() {
            let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
            if guard.pixbuf.is_none() || mtime != guard.mtime {
                if let Ok(pb) = Pixbuf::from_file(&path) {
                    guard.pixbuf = Some(pb);
                    guard.mtime = mtime;
                }
            }
        }

        if let Some(ref pb) = guard.pixbuf {
            let iw = pb.width() as f64;
            let ih = pb.height() as f64;
            if iw > 0.0 && ih > 0.0 {
                // Align the Sailfish Ambience frosted-glass slice pixel-for-pixel with the
                // left edge of the live wallpaper (matching eon-frame cover math).
                let (mon_w, mon_h) = widget
                    .native()
                    .and_then(|n| n.surface())
                    .and_then(|s| Display::default().and_then(|d| d.monitor_at_surface(&s)))
                    .map(|m| {
                        let g = m.geometry();
                        (g.width().max(w) as f64, g.height().max(h) as f64)
                    })
                    .unwrap_or_else(|| ((h as f64 * (16.0 / 9.0)).max(w as f64), h as f64));

                let scale = (mon_w / iw).max(mon_h / ih);
                let scaled_w = iw * scale;
                let scaled_h = ih * scale;
                let crop_x = (scaled_w - mon_w) * 0.5;
                let crop_y = (scaled_h - mon_h) * 0.5;

                cr.save().ok();
                cr.rectangle(0.0, 0.0, w as f64, h as f64);
                cr.clip();
                cr.translate(-crop_x, -crop_y);
                cr.scale(scale, scale);
                cr.set_source_pixbuf(pb, 0.0, 0.0);
                cr.source().set_filter(cairo::Filter::Bilinear);
                let _ = cr.paint_with_alpha(0.95);
                cr.restore().ok();
            }
        }
    });

    area
}

fn resolve_icon_for_desktop_id(desktop_id: &str) -> (Image, String) {
    if let Some(info) = pins::find_app_info(desktop_id) {
        let name = info.name().to_string();
        let img = match info.icon() {
            Some(gicon) => Image::from_gicon(&gicon),
            None => Image::from_icon_name("application-x-executable"),
        };
        img.set_pixel_size(32);
        return (img, name);
    }
    let stem = pins::stem(desktop_id);
    let fallback_icon = if stem.contains("chromium") || stem.contains("chrome") {
        "chromium"
    } else if stem.contains("epiphany") || stem.contains("firefox") {
        "internet-web-browser"
    } else if stem.contains("nautilus") || stem.contains("thunar") {
        "system-file-manager"
    } else if stem.contains("ptyxis") || stem.contains("foot") || stem.contains("term") {
        "utilities-terminal"
    } else {
        "application-x-executable"
    };
    let img = Image::from_icon_name(fallback_icon);
    img.set_pixel_size(32);
    let label = stem.rsplit('.').next().unwrap_or(&stem).to_string();
    (img, label)
}

fn resolve_icon_for_app(app_id: &str) -> Image {
    let lower = app_id.trim().to_ascii_lowercase();
    if !lower.is_empty() {
        if let Some(desktop_id) = pins::resolve_desktop_id_for_app_id(&lower)
            && let Some(info) = pins::find_app_info(&desktop_id)
            && let Some(gicon) = info.icon()
        {
            let img = Image::from_gicon(&gicon);
            img.set_pixel_size(32);
            return img;
        }
        if let Some(display) = Display::default() {
            let theme = IconTheme::for_display(&display);
            if theme.has_icon(&lower) {
                let img = Image::from_icon_name(&lower);
                img.set_pixel_size(32);
                return img;
            }
        }
    }
    let img = Image::from_icon_name("application-x-executable");
    img.set_pixel_size(32);
    img
}

fn make_dock_button(icon_name: &str, tooltip: &str, pixel_size: i32, css_class: &str) -> Button {
    let icon = Image::from_icon_name(icon_name);
    icon.set_pixel_size(pixel_size);
    make_dock_button_with_image(icon, tooltip, css_class)
}

fn make_dock_button_with_image(icon: Image, tooltip: &str, css_class: &str) -> Button {
    let btn = Button::builder()
        .child(&icon)
        .tooltip_text(tooltip)
        .halign(Align::Center)
        .valign(Align::Center)
        .build();
    btn.add_css_class(css_class);
    btn
}

fn read_tiled_masks() -> HashMap<String, TileMask> {
    let mut map: HashMap<String, TileMask> = HashMap::new();
    let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") else {
        return map;
    };
    let Ok(content) = fs::read_to_string(Path::new(&runtime).join("eon-tiled.state")) else {
        return map;
    };
    for line in content.lines() {
        let Some((app_id, region_str)) = line.split_once('\t') else {
            continue;
        };
        let Some(mask) = TileMask::from_name(region_str) else {
            continue;
        };
        let key = app_id.trim().to_ascii_lowercase();
        map.entry(key)
            .and_modify(|m| *m = m.union(mask))
            .or_insert(mask);
    }
    map
}

fn wrap_with_ring(btn: &Button) -> (Overlay, DockRingOverlay) {
    let ring = DockRingOverlay::new();
    let overlay = Overlay::new();
    overlay.set_size_request(RING_SLOT_SIZE, RING_SLOT_SIZE);
    overlay.set_halign(Align::Center);
    overlay.set_valign(Align::Center);
    overlay.set_child(Some(btn));
    overlay.add_overlay(ring.widget());
    (overlay, ring)
}

fn update_slot_visuals(
    btn: &Button,
    ring: &DockRingOverlay,
    wins: &[&ToplevelInfo],
    tiled: &HashMap<String, TileMask>,
) {
    btn.remove_css_class("is-running");
    btn.remove_css_class("is-active");
    btn.remove_css_class("is-minimized");

    if wins.is_empty() {
        ring.set_kind(DockRingKind::Idle);
        return;
    }

    let any_active = wins.iter().any(|w| w.activated && !w.minimized);
    let all_minimized = wins.iter().all(|w| w.minimized);

    btn.add_css_class("is-running");
    if any_active {
        btn.add_css_class("is-active");
    } else if all_minimized {
        btn.add_css_class("is-minimized");
        ring.set_kind(DockRingKind::Minimized);
        return;
    }

    let mut mask = TileMask::EMPTY;
    for w in wins.iter().filter(|w| !w.minimized) {
        let key = w.app_id.trim().to_ascii_lowercase();
        if let Some(&m) = tiled.get(&key) {
            mask = mask.union(m);
        }
    }

    let kind = if !mask.is_empty() && !mask.is_full() {
        DockRingKind::Tiled {
            mask,
            active: any_active,
        }
    } else {
        DockRingKind::Running { active: any_active }
    };
    ring.set_kind(kind);
}

fn dismiss_panels() {
    ipc::send(ipc::SOCK_CONTROL, "close");
    ipc::send(ipc::SOCK_DRAWER, "close");
}

fn handle_app_click(
    wins: &[ToplevelInfo],
    client: &Option<ToplevelClient>,
    fallback_desktop_id: Option<&str>,
) {
    dismiss_panels();

    if let Some(tl) = client
        && !wins.is_empty()
    {
        if let Some(active) = wins.iter().find(|w| w.activated && !w.minimized) {
            tl.send(ToplevelCmd::Minimize(active.id));
        } else if let Some(visible) = wins.iter().find(|w| !w.minimized) {
            tl.send(ToplevelCmd::Activate(visible.id));
        } else if let Some(min) = wins.first() {
            tl.send(ToplevelCmd::Activate(min.id));
        }
        return;
    }

    if let Some(id) = fallback_desktop_id {
        pins::launch_desktop_id(id);
    }
}

#[derive(Clone)]
struct PinnedSlot {
    desktop_id: String,
    overlay: Overlay,
    btn: Button,
    ring: DockRingOverlay,
    current_y: Rc<Cell<f64>>,
    target_y: Rc<Cell<f64>>,
}

#[derive(Default)]
struct DragReorderState {
    active_id: Option<String>,
    start_y: f64,
    hold_gen: u64,
    suppress_click: bool,
    animating: bool,
}

#[derive(Clone)]
struct DockAppsState {
    pinned_fixed: Fixed,
    running_box: gtk4::Box,
    pinned_ids: Rc<RefCell<Vec<String>>>,
    pinned_slots: Rc<RefCell<Vec<PinnedSlot>>>,
    drag: Rc<RefCell<DragReorderState>>,
    current_windows: Rc<RefCell<Vec<ToplevelInfo>>>,
    last_tiled: Rc<RefCell<HashMap<String, TileMask>>>,
    tl_client: Option<ToplevelClient>,
}

impl DockAppsState {
    fn ensure_spring_animation(&self) {
        {
            let mut d = self.drag.borrow_mut();
            if d.animating {
                return;
            }
            d.animating = true;
        }

        let state = self.clone();
        self.pinned_fixed.add_tick_callback(move |fixed, _| {
            let active_id = state.drag.borrow().active_id.clone();
            let slots = state.pinned_slots.borrow();
            let mut still_moving = false;

            for slot in slots.iter() {
                if active_id.as_deref() == Some(slot.desktop_id.as_str()) {
                    continue;
                }
                let cy = slot.current_y.get();
                let ty = slot.target_y.get();
                let diff = ty - cy;
                if diff.abs() > 0.35 {
                    let next_y = cy + diff * 0.28;
                    slot.current_y.set(next_y);
                    fixed.move_(&slot.overlay, SLOT_X, next_y);
                    still_moving = true;
                } else if (cy - ty).abs() > 0.01 {
                    slot.current_y.set(ty);
                    fixed.move_(&slot.overlay, SLOT_X, ty);
                }
            }

            if still_moving || active_id.is_some() {
                glib::ControlFlow::Continue
            } else {
                state.drag.borrow_mut().animating = false;
                glib::ControlFlow::Break
            }
        });
    }

    fn begin_drag_for(&self, desktop_id: &str) {
        let slots = self.pinned_slots.borrow();
        let Some(idx) = slots.iter().position(|s| s.desktop_id == desktop_id) else {
            return;
        };
        let slot = &slots[idx];
        slot.btn.add_css_class("is-dragging");
        let start_y = slot.current_y.get();
        drop(slots);

        {
            let mut d = self.drag.borrow_mut();
            d.active_id = Some(desktop_id.to_string());
            d.start_y = start_y;
            d.suppress_click = true;
        }
        self.ensure_spring_animation();
    }

    fn update_drag_for(&self, desktop_id: &str, offset_y: f64) {
        let is_active = self.drag.borrow().active_id.as_deref() == Some(desktop_id);
        if !is_active {
            if offset_y.abs() > 14.0 {
                self.begin_drag_for(desktop_id);
            } else {
                return;
            }
        }

        let start_y = self.drag.borrow().start_y;
        let mut slots = self.pinned_slots.borrow_mut();
        let len = slots.len();
        if len <= 1 {
            return;
        }
        let Some(cur_idx) = slots.iter().position(|s| s.desktop_id == desktop_id) else {
            return;
        };

        let max_y = (len.saturating_sub(1)) as f64 * SLOT_STEP;
        let drag_y = (start_y + offset_y).clamp(0.0, max_y);
        slots[cur_idx].current_y.set(drag_y);
        self.pinned_fixed
            .move_(&slots[cur_idx].overlay, SLOT_X, drag_y);

        let new_idx = ((drag_y + SLOT_STEP * 0.5) / SLOT_STEP)
            .floor()
            .clamp(0.0, (len - 1) as f64) as usize;

        if new_idx != cur_idx {
            let moved = slots.remove(cur_idx);
            slots.insert(new_idx, moved);
            for (i, s) in slots.iter().enumerate() {
                s.target_y.set(i as f64 * SLOT_STEP);
            }
            let new_ids: Vec<String> = slots.iter().map(|s| s.desktop_id.clone()).collect();
            *self.pinned_ids.borrow_mut() = new_ids;
        }
    }

    fn finish_drag_for(&self, desktop_id: &str) {
        let was_active = {
            let mut d = self.drag.borrow_mut();
            d.hold_gen = d.hold_gen.wrapping_add(1);
            if d.active_id.as_deref() == Some(desktop_id) {
                d.active_id = None;
                true
            } else {
                false
            }
        };

        if !was_active {
            return;
        }

        let new_order: Vec<String> = {
            let slots = self.pinned_slots.borrow();
            for (i, s) in slots.iter().enumerate() {
                s.btn.remove_css_class("is-dragging");
                s.target_y.set(i as f64 * SLOT_STEP);
            }
            slots.iter().map(|s| s.desktop_id.clone()).collect()
        };

        pins::save_pins(&new_order);
        self.ensure_spring_animation();
    }

    fn activate_or_launch(&self, hint: &str) {
        let target = hint.trim();
        if target.is_empty() {
            return;
        }
        dismiss_panels();

        let matched = {
            let wins = self.current_windows.borrow();
            wins.iter()
                .find(|w| !w.minimized && pins::matches_desktop_id(target, &w.app_id))
                .or_else(|| wins.iter().find(|w| pins::matches_desktop_id(target, &w.app_id)))
                .cloned()
        };

        if let Some(win) = matched
            && let Some(ref tl) = self.tl_client
        {
            tl.send(ToplevelCmd::Activate(win.id));
            return;
        }

        let desktop_id =
            pins::resolve_desktop_id_for_app_id(target).unwrap_or_else(|| target.to_string());
        pins::launch_desktop_id(&desktop_id);
    }

    fn open_icon_context_menu(
        &self,
        anchor: &Button,
        title: &str,
        desktop_id: Option<String>,
        wins: Vec<ToplevelInfo>,
    ) {
        dismiss_panels();
        let mut items: Vec<ContextMenuItem> = Vec::new();

        if let Some(ref did) = desktop_id {
            let did_launch = did.clone();
            let launch_label = if wins.is_empty() {
                "Open"
            } else {
                "New Window"
            };
            items.push(ContextMenuItem::new(
                launch_label,
                "window-new-symbolic",
                move || {
                    pins::launch_desktop_id(&did_launch);
                },
            ));
        }

        if let Some(tl) = self.tl_client.clone()
            && !wins.is_empty()
        {
            let all_min = wins.iter().all(|w| w.minimized);
            let target_id = if all_min {
                wins[0].id
            } else {
                wins.iter()
                    .find(|w| w.activated && !w.minimized)
                    .or_else(|| wins.iter().find(|w| !w.minimized))
                    .map(|w| w.id)
                    .unwrap_or(wins[0].id)
            };
            let (lbl, icon) = if all_min {
                ("Restore", "window-restore-symbolic")
            } else {
                ("Minimize", "window-minimize-symbolic")
            };
            items.push(ContextMenuItem::new(lbl, icon, move || {
                if all_min {
                    tl.send(ToplevelCmd::Activate(target_id));
                } else {
                    tl.send(ToplevelCmd::Minimize(target_id));
                }
            }));
        }

        if let Some(ref did) = desktop_id {
            let currently_pinned = pins::is_pinned(&self.pinned_ids.borrow(), did);
            let did_pin = did.clone();
            let state_ref = self.clone();
            if currently_pinned {
                items.push(ContextMenuItem::new(
                    "Unpin from Dock",
                    "list-remove-symbolic",
                    move || {
                        if pins::unpin(&did_pin) {
                            state_ref.reload_pins();
                        }
                    },
                ));
            } else {
                items.push(ContextMenuItem::new(
                    "Pin to Dock",
                    "view-pin-symbolic",
                    move || {
                        if pins::pin(&did_pin) {
                            state_ref.reload_pins();
                        }
                    },
                ));
            }
        }

        if let Some(tl) = self.tl_client.clone()
            && !wins.is_empty()
        {
            let close_ids: Vec<u64> = wins.iter().map(|w| w.id).collect();
            let close_label = if close_ids.len() == 1 {
                "Close Window".to_string()
            } else {
                format!("Close All ({})", close_ids.len())
            };
            items.push(
                ContextMenuItem::new(close_label, "window-close-symbolic", move || {
                    for id in &close_ids {
                        tl.send(ToplevelCmd::Close(*id));
                    }
                })
                .destructive()
                .with_separator(),
            );
        }

        if !items.is_empty() {
            show_context_menu(anchor, title, PositionType::Right, items);
        }
    }

    fn reload_pins(&self) {
        let loaded = pins::load_pins();
        *self.pinned_ids.borrow_mut() = loaded.clone();

        while let Some(child) = self.pinned_fixed.first_child() {
            self.pinned_fixed.remove(&child);
        }
        self.pinned_slots.borrow_mut().clear();

        let total_height = if loaded.is_empty() {
            0
        } else {
            ((loaded.len() as f64) * SLOT_STEP - SLOT_GAP).round() as i32
        };
        self.pinned_fixed.set_size_request(DOCK_WIDTH, total_height);

        for (idx, desktop_id) in loaded.into_iter().enumerate() {
            let (icon, tooltip) = resolve_icon_for_desktop_id(&desktop_id);
            let btn = make_dock_button_with_image(icon, &tooltip, "eon-dock-btn");
            let (overlay, ring_ov) = wrap_with_ring(&btn);
            let y = idx as f64 * SLOT_STEP;

            let wins_ref = Rc::clone(&self.current_windows);
            let client_ref = self.tl_client.clone();
            let drag_click_ref = Rc::clone(&self.drag);
            let did_click = desktop_id.clone();
            btn.connect_clicked(move |_| {
                if drag_click_ref.borrow().suppress_click {
                    drag_click_ref.borrow_mut().suppress_click = false;
                    return;
                }
                let matched: Vec<ToplevelInfo> = wins_ref
                    .borrow()
                    .iter()
                    .filter(|w| pins::matches_desktop_id(&did_click, &w.app_id))
                    .cloned()
                    .collect();
                handle_app_click(&matched, &client_ref, Some(&did_click));
            });

            // Hold-and-drag reorder gesture (button 1) with smooth 60fps spring animation
            let drag_gesture = GestureDrag::new();
            drag_gesture.set_button(1);

            let state_begin = self.clone();
            let did_begin = desktop_id.clone();
            drag_gesture.connect_drag_begin(move |_, _, _| {
                let hold_token = {
                    let mut d = state_begin.drag.borrow_mut();
                    d.hold_gen = d.hold_gen.wrapping_add(1);
                    d.suppress_click = false;
                    d.hold_gen
                };
                let state_timer = state_begin.clone();
                let did_timer = did_begin.clone();
                glib::timeout_add_local_once(Duration::from_millis(HOLD_TO_DRAG_MS), move || {
                    if state_timer.drag.borrow().hold_gen == hold_token {
                        state_timer.begin_drag_for(&did_timer);
                    }
                });
            });

            let state_upd = self.clone();
            let did_upd = desktop_id.clone();
            drag_gesture.connect_drag_update(move |_, _, offset_y| {
                state_upd.update_drag_for(&did_upd, offset_y);
            });

            let state_end = self.clone();
            let did_end = desktop_id.clone();
            drag_gesture.connect_drag_end(move |_, _, _| {
                state_end.finish_drag_for(&did_end);
            });
            btn.add_controller(drag_gesture);

            // Right-click context menu on pinned icon
            let rclick = GestureClick::new();
            rclick.set_button(3);
            let state_ctx = self.clone();
            let btn_ctx = btn.clone();
            let did_ctx = desktop_id.clone();
            let title_ctx = tooltip.clone();
            rclick.connect_pressed(move |gesture, _, _, _| {
                gesture.set_state(EventSequenceState::Claimed);
                {
                    let mut d = state_ctx.drag.borrow_mut();
                    d.hold_gen = d.hold_gen.wrapping_add(1);
                }
                let matched: Vec<ToplevelInfo> = state_ctx
                    .current_windows
                    .borrow()
                    .iter()
                    .filter(|w| pins::matches_desktop_id(&did_ctx, &w.app_id))
                    .cloned()
                    .collect();
                state_ctx.open_icon_context_menu(
                    &btn_ctx,
                    &title_ctx,
                    Some(did_ctx.clone()),
                    matched,
                );
            });
            btn.add_controller(rclick);

            self.pinned_fixed.put(&overlay, SLOT_X, y);
            self.pinned_slots.borrow_mut().push(PinnedSlot {
                desktop_id,
                overlay,
                btn,
                ring: ring_ov,
                current_y: Rc::new(Cell::new(y)),
                target_y: Rc::new(Cell::new(y)),
            });
        }

        self.refresh_windows();
    }

    fn refresh_windows(&self) {
        let snap = self.current_windows.borrow().clone();
        let tiled = self.last_tiled.borrow().clone();
        let pinned_ids = self.pinned_ids.borrow().clone();

        for slot in self.pinned_slots.borrow().iter() {
            let matched: Vec<&ToplevelInfo> = snap
                .iter()
                .filter(|w| pins::matches_desktop_id(&slot.desktop_id, &w.app_id))
                .collect();
            update_slot_visuals(&slot.btn, &slot.ring, &matched, &tiled);
        }

        while let Some(child) = self.running_box.first_child() {
            self.running_box.remove(&child);
        }

        let mut groups: Vec<(String, Vec<ToplevelInfo>)> = Vec::new();
        for win in &snap {
            if pinned_ids
                .iter()
                .any(|pid| pins::matches_desktop_id(pid, &win.app_id))
            {
                continue;
            }
            let key = if win.app_id.trim().is_empty() {
                format!("win-{}", win.id)
            } else {
                win.app_id.trim().to_ascii_lowercase()
            };
            if let Some((_, list)) = groups.iter_mut().find(|(k, _)| k == &key) {
                list.push(win.clone());
            } else {
                groups.push((key, vec![win.clone()]));
            }
        }

        let has_unpinned = !groups.is_empty();
        self.running_box.set_visible(has_unpinned);

        for (_, group_wins) in groups {
            let first = &group_wins[0];
            let desktop_id = pins::resolve_desktop_id_for_app_id(&first.app_id);
            let tooltip = desktop_id
                .as_deref()
                .and_then(pins::find_app_info)
                .map(|i| i.name().to_string())
                .unwrap_or_else(|| {
                    if first.title.trim().is_empty() {
                        first.app_id.clone()
                    } else {
                        first.title.clone()
                    }
                });
            let icon = resolve_icon_for_app(&first.app_id);
            let btn = make_dock_button_with_image(icon, &tooltip, "eon-dock-btn");
            let (overlay, ring_ov) = wrap_with_ring(&btn);
            let refs: Vec<&ToplevelInfo> = group_wins.iter().collect();
            update_slot_visuals(&btn, &ring_ov, &refs, &tiled);

            let wins_click = group_wins.clone();
            let tl = self.tl_client.clone();
            btn.connect_clicked(move |_| handle_app_click(&wins_click, &tl, None));

            // Right-click context menu on unpinned running icon
            let rclick = GestureClick::new();
            rclick.set_button(3);
            let state_ctx = self.clone();
            let btn_ctx = btn.clone();
            let wins_ctx = group_wins.clone();
            let title_ctx = tooltip.clone();
            let did_ctx = desktop_id.clone();
            rclick.connect_pressed(move |gesture, _, _, _| {
                gesture.set_state(EventSequenceState::Claimed);
                state_ctx.open_icon_context_menu(
                    &btn_ctx,
                    &title_ctx,
                    did_ctx.clone(),
                    wins_ctx.clone(),
                );
            });
            btn.add_controller(rclick);

            self.running_box.append(&overlay);
        }
    }
}

fn build_ui(app: &adw::Application) {
    if !app.windows().is_empty() {
        return;
    }
    eon_core::init_dark_theme(DOCK_CSS);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("EON Dock")
        .default_width(DOCK_WIDTH)
        .build();
    window.add_css_class("eon-dock-window");

    if gtk4_layer_shell::is_supported() {
        window.init_layer_shell();
        window.set_namespace(Some("eon-dock"));
        window.set_layer(Layer::Top);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_size_request(DOCK_WIDTH, -1);
        window.set_exclusive_zone(DOCK_WIDTH);
    } else {
        window.set_default_size(DOCK_WIDTH, 720);
    }

    let root = gtk4::Box::new(Orientation::Vertical, 0);
    root.add_css_class("eon-dock-bar");
    root.set_size_request(DOCK_WIDTH, -1);
    root.set_halign(Align::Start);
    root.set_vexpand(true);

    let ambience_bg = build_ambience_backdrop();
    let dock_shell = Overlay::new();
    dock_shell.add_css_class("eon-dock-shell");
    dock_shell.set_size_request(DOCK_WIDTH, -1);
    dock_shell.set_halign(Align::Start);
    dock_shell.set_vexpand(true);
    dock_shell.set_child(Some(&ambience_bg));
    dock_shell.add_overlay(&root);

    let dock_revealer = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideRight)
        .transition_duration(260)
        .reveal_child(true)
        .halign(Align::Start)
        .vexpand(true)
        .child(&dock_shell)
        .build();

    // Top: Eon OS 3-zone telemetry ring, morphing smoothly into 34px Power button.
    let ring = TelemetryRingWidget::new(RING_SIZE);
    ring.set_on_click(|| ipc::send(ipc::SOCK_CONTROL, "toggle"));
    ring.set_on_power_click(|| telemetry::run_power_shutdown());

    let reboot_btn = make_dock_button("system-reboot-symbolic", "Reboot", 16, "eon-power-sub-btn");
    reboot_btn.connect_clicked(|_| telemetry::run_power_reboot());

    let lock_btn = make_dock_button("system-lock-screen-symbolic", "Lock", 16, "eon-power-sub-btn");
    lock_btn.connect_clicked(|_| {
        dismiss_panels();
        telemetry::run_power_lock();
    });

    let power_sub_box = gtk4::Box::new(Orientation::Vertical, 10);
    power_sub_box.set_halign(Align::Center);
    power_sub_box.append(&reboot_btn);
    power_sub_box.append(&lock_btn);

    let reboot_rev = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideDown)
        .transition_duration(220)
        .reveal_child(false)
        .child(&power_sub_box)
        .build();

    let ring_wrap = gtk4::Box::new(Orientation::Vertical, 6);
    ring_wrap.add_css_class("eon-dock-top");
    ring_wrap.set_halign(Align::Center);
    ring_wrap.append(ring.widget());
    ring_wrap.append(&reboot_rev);
    root.append(&ring_wrap);

    // Poll clock & zero-fork sysfs telemetry every 2 seconds for the ring,
    // and lazily refresh the Sailfish Ambience blur backdrop if wallpaper changed.
    let ring_poll = ring.clone();
    let amb_poll = ambience_bg.clone();
    let amb_mtime: Rc<Cell<Option<SystemTime>>> = Rc::new(Cell::new(None));
    glib::timeout_add_seconds_local(2, move || {
        ring_poll.update_snapshot(TelemetrySnapshot::collect_dock());
        let cur = ambience_blur_path()
            .and_then(|p| fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        if cur != amb_mtime.get() {
            amb_mtime.set(cur);
            amb_poll.queue_draw();
        }
        glib::ControlFlow::Continue
    });

    // Invisible 10x10 bottom-left hot-corner sensor window shown ONLY while dock is hidden.
    // Moving the pointer (or clicking) into the bottom-left corner brings the dock back.
    let hot_corner = Window::builder()
        .application(app)
        .decorated(false)
        .visible(false)
        .build();
    hot_corner.add_css_class("eon-dock-hot-corner-window");
    if gtk4_layer_shell::is_supported() {
        hot_corner.init_layer_shell();
        hot_corner.set_namespace(Some("eon-dock-hotcorner"));
        hot_corner.set_layer(Layer::Overlay);
        hot_corner.set_anchor(Edge::Bottom, true);
        hot_corner.set_anchor(Edge::Left, true);
        hot_corner.set_exclusive_zone(0);
        hot_corner.set_keyboard_mode(KeyboardMode::None);
    }
    let hc_box = gtk4::Box::new(Orientation::Horizontal, 0);
    hc_box.add_css_class("eon-dock-hot-corner");
    hc_box.set_size_request(10, 10);
    hc_box.set_can_target(true);
    hot_corner.set_child(Some(&hc_box));

    let dock_hidden = Rc::new(Cell::new(false));
    let dock_anim_gen = Rc::new(Cell::new(0u64));
    const DOCK_SLIDE_MS: u64 = 260;

    let hide_dock: Rc<dyn Fn()> = {
        let win = window.clone();
        let hc = hot_corner.clone();
        let rev = dock_revealer.clone();
        let hidden = Rc::clone(&dock_hidden);
        let anim_gen = Rc::clone(&dock_anim_gen);
        Rc::new(move || {
            if hidden.get() {
                return;
            }
            dismiss_panels();
            hidden.set(true);
            let token = anim_gen.get().wrapping_add(1);
            anim_gen.set(token);

            // Smoothly slide the dock rail behind the left edge of the screen.
            rev.set_reveal_child(false);

            let win_c = win.clone();
            let hc_c = hc.clone();
            let gen_c = Rc::clone(&anim_gen);
            glib::timeout_add_local_once(Duration::from_millis(DOCK_SLIDE_MS + 15), move || {
                if gen_c.get() != token {
                    return;
                }
                if gtk4_layer_shell::is_supported() {
                    win_c.set_exclusive_zone(0);
                }
                win_c.set_visible(false);
                hc_c.set_visible(true);
                hc_c.present();
            });
        })
    };
    let show_dock: Rc<dyn Fn()> = {
        let win = window.clone();
        let hc = hot_corner.clone();
        let rev = dock_revealer.clone();
        let hidden = Rc::clone(&dock_hidden);
        let anim_gen = Rc::clone(&dock_anim_gen);
        Rc::new(move || {
            if !hidden.get() {
                return;
            }
            hidden.set(false);
            let token = anim_gen.get().wrapping_add(1);
            anim_gen.set(token);
            hc.set_visible(false);

            let was_hidden_window = !win.is_visible();
            if was_hidden_window {
                // Start collapsed off-screen so Revealer glides in smoothly from the left edge.
                rev.set_transition_duration(0);
                rev.set_reveal_child(false);
                rev.set_transition_duration(DOCK_SLIDE_MS as u32);
                if gtk4_layer_shell::is_supported() {
                    win.set_exclusive_zone(DOCK_WIDTH);
                }
                win.set_visible(true);
                win.present();

                let rev_c = rev.clone();
                let gen_c = Rc::clone(&anim_gen);
                glib::timeout_add_local_once(Duration::from_millis(16), move || {
                    if gen_c.get() == token {
                        rev_c.set_reveal_child(true);
                    }
                });
            } else {
                // Reversing mid-hide: smoothly glide back from current slide position.
                if gtk4_layer_shell::is_supported() {
                    win.set_exclusive_zone(DOCK_WIDTH);
                }
                rev.set_reveal_child(true);
            }
        })
    };

    {
        let show_enter = Rc::clone(&show_dock);
        let hc_motion = EventControllerMotion::new();
        hc_motion.connect_enter(move |_, _, _| show_enter());
        hc_box.add_controller(hc_motion);

        let show_click = Rc::clone(&show_dock);
        let hc_click = GestureClick::new();
        hc_click.set_button(0);
        hc_click.connect_pressed(move |_, _, _, _| show_click());
        hc_box.add_controller(hc_click);
    }

    // Flexible empty middle spacer:
    //   - Single-click dismisses open Control Center / Drawer
    //   - Double-click hides the dock cleanly (restorable via bottom-left hot corner)
    let spacer = gtk4::Box::new(Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    spacer.set_hexpand(true);
    spacer.set_can_target(true);
    let spacer_click = GestureClick::new();
    spacer_click.set_button(0);
    let hide_on_dbl = Rc::clone(&hide_dock);
    spacer_click.connect_pressed(move |_, n_press, _, _| {
        if n_press == 2 {
            hide_on_dbl();
        } else {
            dismiss_panels();
        }
    });
    spacer.add_controller(spacer_click);

    // Wayland foreign-toplevel tracker (Ubuntu-style live running windows + split-screen).
    let (tl_client, tl_rx) = match ToplevelClient::spawn() {
        Some((c, rx)) => (Some(c), Some(rx)),
        None => (None, None),
    };

    let running_box = gtk4::Box::new(Orientation::Vertical, 10);
    running_box.add_css_class("eon-dock-running");
    running_box.set_halign(Align::Fill);
    running_box.set_visible(false);

    let pinned_fixed = Fixed::new();
    pinned_fixed.add_css_class("eon-dock-apps");
    pinned_fixed.set_halign(Align::Fill);

    // Scrollable viewport keeping both the top telemetry ring and bottom Applications Menu
    // button permanently pinned on screen while overflowing app icons tuck cleanly behind
    // the menu button and scroll smoothly with mouse wheel / two-finger touchpad gestures.
    let scroll_content = gtk4::Box::new(Orientation::Vertical, 0);
    scroll_content.set_vexpand(true);
    scroll_content.set_hexpand(true);
    scroll_content.append(&spacer);
    scroll_content.append(&running_box);
    scroll_content.append(&pinned_fixed);

    let apps_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::External)
        .propagate_natural_height(false)
        .propagate_natural_width(false)
        .min_content_height(0)
        .has_frame(false)
        .kinetic_scrolling(true)
        .vexpand(true)
        .hexpand(true)
        .child(&scroll_content)
        .build();
    apps_scroll.add_css_class("eon-dock-scroll");
    root.append(&apps_scroll);

    let dock_apps = DockAppsState {
        pinned_fixed,
        running_box,
        pinned_ids: Rc::new(RefCell::new(Vec::new())),
        pinned_slots: Rc::new(RefCell::new(Vec::new())),
        drag: Rc::new(RefCell::new(DragReorderState::default())),
        current_windows: Rc::new(RefCell::new(Vec::new())),
        last_tiled: Rc::new(RefCell::new(HashMap::new())),
        tl_client,
    };
    dock_apps.reload_pins();

    if let Some(rx) = tl_rx {
        let state_poll = dock_apps.clone();
        let shell_solid = dock_shell.clone();
        let last_solid = Rc::new(Cell::new(false));
        let last_tiled_mtime: Rc<Cell<Option<std::time::SystemTime>>> = Rc::new(Cell::new(None));
        let tiled_path = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .map(|r| std::path::PathBuf::from(r).join("eon-tiled.state"));
        glib::timeout_add_local(Duration::from_millis(120), move || {
            let mut latest = None;
            while let Ok(snap) = rx.try_recv() {
                latest = Some(snap.windows);
            }
            let wins_changed = latest
                .as_ref()
                .is_some_and(|s| *state_poll.current_windows.borrow() != *s);

            // Check tiled-state file only when its mtime changes (avoids disk reads at idle)
            let cur_mtime = tiled_path
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .and_then(|m| m.modified().ok());
            let mut tiled_changed = false;
            if cur_mtime != last_tiled_mtime.get() {
                last_tiled_mtime.set(cur_mtime);
                let tiled = read_tiled_masks();
                if *state_poll.last_tiled.borrow() != tiled {
                    *state_poll.last_tiled.borrow_mut() = tiled;
                    tiled_changed = true;
                }
            }

            if !wins_changed && !tiled_changed {
                return glib::ControlFlow::Continue;
            }
            if let Some(snap) = latest {
                *state_poll.current_windows.borrow_mut() = snap;
            }
            state_poll.refresh_windows();

            // Disable blur & turn the dock opaque whenever any visible window is maximized
            // or fullscreen; restore frosted glass automatically once unmaximized/minimized.
            let should_be_solid = state_poll
                .current_windows
                .borrow()
                .iter()
                .any(|w| !w.minimized && (w.maximized || w.fullscreen));
            if should_be_solid != last_solid.get() {
                last_solid.set(should_be_solid);
                if should_be_solid {
                    shell_solid.add_css_class("is-solid");
                } else {
                    shell_solid.remove_css_class("is-solid");
                }
            }

            glib::ControlFlow::Continue
        });
    }

    // Bottom: circular 3-bar App Launcher button triggering `eon-drawer` over IPC.
    let launcher_wrap = gtk4::Box::new(Orientation::Vertical, 0);
    launcher_wrap.add_css_class("eon-dock-bottom");
    launcher_wrap.set_halign(Align::Center);
    let launcher_bars = gtk4::Box::new(Orientation::Vertical, 2);
    launcher_bars.add_css_class("eon-launcher-bars");
    launcher_bars.set_halign(Align::Center);
    launcher_bars.set_valign(Align::Center);
    for _ in 0..3 {
        let bar = gtk4::Box::new(Orientation::Horizontal, 0);
        bar.add_css_class("eon-launcher-bar");
        launcher_bars.append(&bar);
    }
    let launcher = Button::builder()
        .child(&launcher_bars)
        .tooltip_text("Applications (Right-click: Workspaces)")
        .halign(Align::Center)
        .valign(Align::Center)
        .build();
    launcher.add_css_class("eon-launcher-btn");
    launcher.connect_clicked(|_| ipc::send(ipc::SOCK_DRAWER, "toggle"));
    let launcher_rclick = GestureClick::new();
    launcher_rclick.set_button(3);
    launcher_rclick.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(EventSequenceState::Claimed);
        ipc::send(ipc::SOCK_DRAWER, "close");
        ipc::send(ipc::SOCK_CONTROL, "close");
        toggle_expo_signal();
    });
    launcher.add_controller(launcher_rclick);
    let launcher_ws_ring = WorkspaceRingOverlay::new();
    let launcher_overlay = Overlay::new();
    launcher_overlay.set_size_request(RING_SLOT_SIZE, RING_SLOT_SIZE);
    launcher_overlay.set_halign(Align::Center);
    launcher_overlay.set_valign(Align::Center);
    launcher_overlay.set_child(Some(&launcher));
    launcher_overlay.add_overlay(launcher_ws_ring.widget());
    launcher_wrap.append(&launcher_overlay);
    root.append(&launcher_wrap);

    // Watch `$XDG_RUNTIME_DIR/eon-workspace.state` to highlight the 2x2 ring segment
    // continuously while hovering in Expo and flash+fade on workspace switches/close.
    {
        let ws_ring_poll = launcher_ws_ring.clone();
        let ws_path = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .map(|r| PathBuf::from(r).join("eon-workspace.state"));
        let (init_idx, init_seq, init_hold) = read_workspace_state().unwrap_or((1, 0, false));
        if init_hold {
            ws_ring_poll.hold_workspace(init_idx);
        }
        let init_sig = ws_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| (m.modified().ok(), m.ino()));
        let last_ws_seq = Rc::new(Cell::new(init_seq));
        let last_ws_idx = Rc::new(Cell::new(init_idx));
        let last_ws_hold = Rc::new(Cell::new(init_hold));
        let last_ws_sig = Rc::new(Cell::new(init_sig));
        glib::timeout_add_local(Duration::from_millis(33), move || {
            let cur_sig = ws_path
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| (m.modified().ok(), m.ino()));
            if cur_sig != last_ws_sig.get() {
                last_ws_sig.set(cur_sig);
                if let Some((idx, seq, hold)) = read_workspace_state() {
                    let changed = seq > last_ws_seq.get()
                        || (hold && (idx != last_ws_idx.get() || !last_ws_hold.get()))
                        || (!hold && last_ws_hold.get());
                    if changed {
                        if hold {
                            ws_ring_poll.hold_workspace(idx);
                        } else {
                            ws_ring_poll.flash_workspace(idx);
                        }
                    }
                    last_ws_seq.set(seq);
                    last_ws_idx.set(idx);
                    last_ws_hold.set(hold);
                }
            }
            glib::ControlFlow::Continue
        });
    }

    // Listen for state updates from `eon-control` and `eon-drawer`.
    let ring_ipc = ring.clone();
    let reboot_ipc = reboot_rev.clone();
    let launcher_ipc = launcher.clone();
    let apps_ipc = dock_apps.clone();
    let hide_ipc = Rc::clone(&hide_dock);
    let show_ipc = Rc::clone(&show_dock);
    let hidden_ipc = Rc::clone(&dock_hidden);
    let amb_ipc = ambience_bg.clone();
    let shell_ipc = dock_shell.clone();
    let ws_ring_ipc = launcher_ws_ring.clone();
    ipc::listen(ipc::SOCK_DOCK, move |msg| match msg.as_str() {
        "ambience:reload" => amb_ipc.queue_draw(),
        "dock:solid:1" => shell_ipc.add_css_class("is-solid"),
        "dock:solid:0" => shell_ipc.remove_css_class("is-solid"),
        "dock:hide" => hide_ipc(),
        "dock:show" => show_ipc(),
        "dock:toggle" => {
            if hidden_ipc.get() {
                show_ipc();
            } else {
                hide_ipc();
            }
        }
        "control:open" => {
            show_ipc();
            ring_ipc.set_power_mode(true);
            reboot_ipc.set_reveal_child(true);
        }
        "control:closed" => {
            ring_ipc.set_power_mode(false);
            reboot_ipc.set_reveal_child(false);
        }
        "drawer:open" => {
            show_ipc();
            launcher_ipc.add_css_class("is-open");
        }
        "drawer:closed" => {
            launcher_ipc.remove_css_class("is-open");
        }
        "pins:reload" => {
            apps_ipc.reload_pins();
        }
        other if other.starts_with("app:activate:") => {
            if let Some(target) = other.strip_prefix("app:activate:") {
                apps_ipc.activate_or_launch(target);
            }
        }
        other if other.starts_with("workspace:hold:") => {
            if let Some(idx) = other
                .strip_prefix("workspace:hold:")
                .and_then(|s| s.trim().parse::<u8>().ok())
            {
                ws_ring_ipc.hold_workspace(idx);
            }
        }
        other if other.starts_with("workspace:") => {
            if let Some(idx) = other
                .strip_prefix("workspace:")
                .and_then(|s| s.trim().parse::<u8>().ok())
            {
                ws_ring_ipc.flash_workspace(idx);
            }
        }
        other if other.starts_with("layout:") => {
            if let Some(code) = other.strip_prefix("layout:") {
                ring_ipc.set_layout(code);
            }
        }
        other if other.starts_with("osd:") => {
            let mut parts = other.split(':');
            let _ = parts.next(); // "osd"
            let kind = match parts.next() {
                Some("volume") => Some(OsdKind::Volume),
                Some("brightness") => Some(OsdKind::Brightness),
                _ => None,
            };
            if let (Some(kind), Some(pct_s)) = (kind, parts.next())
                && let Ok(pct) = pct_s.parse::<u8>()
            {
                let muted = parts.next().is_some_and(|v| v == "1" || v == "true");
                let delta = parts
                    .next()
                    .and_then(|v| v.parse::<i8>().ok())
                    .unwrap_or(0);
                ring_ipc.show_osd(kind, pct, muted, delta);
            }
        }
        _ => {}
    });

    // Redraw Cairo dock rings live whenever GNOME Settings accent-color changes
    let apps_accent = dock_apps.clone();
    eon_core::accent::watch_accent(move |_| {
        for slot in apps_accent.pinned_slots.borrow().iter() {
            slot.ring.queue_redraw();
        }
        apps_accent.refresh_windows();
    });

    window.set_content(Some(&dock_revealer));
    window.present();
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = args.first().map(String::as_str) {
        match cmd {
            "--volume-up" => {
                let (pct, muted) = telemetry::step_volume(5);
                ipc::send(
                    ipc::SOCK_DOCK,
                    &format!("osd:volume:{pct}:{}:1", usize::from(muted)),
                );
                return glib::ExitCode::SUCCESS;
            }
            "--volume-down" => {
                let (pct, muted) = telemetry::step_volume(-5);
                ipc::send(
                    ipc::SOCK_DOCK,
                    &format!("osd:volume:{pct}:{}:-1", usize::from(muted)),
                );
                return glib::ExitCode::SUCCESS;
            }
            "--volume-mute" => {
                let (pct, muted) = telemetry::toggle_mute_and_read();
                ipc::send(
                    ipc::SOCK_DOCK,
                    &format!("osd:volume:{pct}:{}:0", usize::from(muted)),
                );
                return glib::ExitCode::SUCCESS;
            }
            "--brightness-up" => {
                let pct = telemetry::step_brightness(5);
                ipc::send(ipc::SOCK_DOCK, &format!("osd:brightness:{pct}:0:1"));
                return glib::ExitCode::SUCCESS;
            }
            "--brightness-down" => {
                let pct = telemetry::step_brightness(-5);
                ipc::send(ipc::SOCK_DOCK, &format!("osd:brightness:{pct}:0:-1"));
                return glib::ExitCode::SUCCESS;
            }
            "--osd" if args.len() >= 3 => {
                let kind = args[1].as_str();
                let pct: u8 = args[2].parse().unwrap_or(50).min(100);
                let muted = args.get(3).is_some_and(|v| v == "mute" || v == "1");
                let delta: i8 = match args.get(3).map(String::as_str) {
                    Some("up") | Some("+1") | Some("1") if !muted => 1,
                    Some("down") | Some("-1") => -1,
                    _ => args
                        .get(4)
                        .and_then(|v| v.parse::<i8>().ok())
                        .unwrap_or(0),
                };
                ipc::send(
                    ipc::SOCK_DOCK,
                    &format!("osd:{kind}:{pct}:{}:{delta}", usize::from(muted)),
                );
                return glib::ExitCode::SUCCESS;
            }
            _ => {}
        }
    }

    let Some(_instance_lock) = ipc::acquire_single_instance("eon-dock") else {
        return glib::ExitCode::SUCCESS;
    };

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}
