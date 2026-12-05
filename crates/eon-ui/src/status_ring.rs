//! Renders the signature Eon-Shell circular `system status module` (`80:563`):
//! - Left semicircle arc (`#4DC463`): Battery percentage
//! - Top-right dashed segments (`#13AFBA`): Internet/Wi-Fi/WLAN/WWAN link
//! - Bottom-right dashed segments (`#A8B540`): Devices (BT, camera, microphone)
//! - Center readout: live `HH:MM` + keyboard layout (`En`)

use crate::draw::{draw_power_icon, fill_circle, stroke_arc, stroke_circle, Rect};
use crate::text::TextEngine;
use eon_services::SystemSnapshot;
use eon_theme::{Rgba, Theme};
use tiny_skia::Pixmap;

/// Draws the segmented ring status indicator inside `bounds`.
/// When `is_open` (Control Center open), the center clock transforms into a Shutdown button.
pub fn draw_status_ring(
    pixmap: &mut Pixmap,
    text: &mut TextEngine,
    theme: &Theme,
    snap: &SystemSnapshot,
    bounds: Rect,
    scale: f32,
    is_open: bool,
    hovered: bool,
    power_confirm_armed: bool,
) {
    let (cx, cy) = bounds.center();
    let sw = theme.ring_stroke_width * scale;
    let radius = (bounds.w.min(bounds.h) * 0.5 - sw * 0.65).max(12.0);

    // Subtle backing disk when open or hovered for clear visual affordance.
    if is_open || hovered {
        fill_circle(
            pixmap,
            cx,
            cy,
            radius - sw * 0.3,
            if is_open && power_confirm_armed {
                theme.danger_fill
            } else if is_open && hovered {
                theme.danger_fill.with_alpha(150)
            } else if is_open {
                Rgba(224, 92, 116, 40)
            } else {
                Rgba(255, 255, 255, 22)
            },
        );
    }

    if is_open {
        // Figma Desktop active Control Center state: solid teal (or crimson armed) ring + Shutdown icon
        let ring_col = if power_confirm_armed {
            theme.danger_border
        } else {
            theme.accent_teal
        };
        stroke_circle(pixmap, cx, cy, radius, sw, ring_col);
        let icon_color = if power_confirm_armed || hovered {
            theme.ring_privacy_alert
        } else {
            theme.text_primary
        };
        draw_power_icon(pixmap, cx, cy, bounds.w * 0.44, icon_color);
        return;
    }

    // 1. Left half: Battery arc (94 deg -> 266 deg, i.e., bottom-to-top on the left side)
    stroke_arc(pixmap, cx, cy, radius, 96.0, 264.0, sw, theme.ring_track);
    let bat_ratio = (snap.battery.percent as f32 / 100.0).clamp(0.05, 1.0);
    let bat_end = 96.0 + (264.0 - 96.0) * bat_ratio;
    stroke_arc(pixmap, cx, cy, radius, 96.0, bat_end, sw, theme.ring_battery);

    // 2. Top-right quadrant: 3 dashed Internet/Wi-Fi segments (-82 deg -> -6 deg)
    let net_segments = [(-82.0, -61.0), (-54.0, -33.0), (-26.0, -6.0)];
    let active_net = if !snap.network.connected {
        0
    } else if snap.network.signal_bars >= 3 {
        3
    } else if snap.network.signal_bars >= 2 {
        2
    } else {
        1
    };
    for (idx, &(s, e)) in net_segments.iter().enumerate() {
        let color = if idx < active_net {
            theme.ring_network
        } else {
            theme.ring_track
        };
        stroke_arc(pixmap, cx, cy, radius, s, e, sw, color);
    }

    // 3. Bottom-right quadrant: 3 dashed Device segments (6 deg -> 82 deg: BT, Camera, Mic)
    let dev_segments = [(6.0, 26.0), (33.0, 54.0), (61.0, 82.0)];
    let dev_flags = [
        snap.devices.bluetooth_on,
        snap.devices.camera_active,
        snap.devices.mic_active,
    ];
    for (idx, &(s, e)) in dev_segments.iter().enumerate() {
        let color = if dev_flags[idx] {
            if idx >= 1 {
                // High-contrast coral privacy highlight when mic/camera is active.
                theme.ring_privacy_alert
            } else {
                theme.ring_devices
            }
        } else {
            theme.ring_devices.with_alpha(95)
        };
        stroke_arc(pixmap, cx, cy, radius, s, e, sw, color);
    }

    // Explicit privacy dot at 4-o'clock if camera or microphone is active.
    if snap.devices.camera_active || snap.devices.mic_active {
        let dot_angle = 45.0_f32.to_radians();
        fill_circle(
            pixmap,
            cx + (radius + sw * 0.9) * dot_angle.cos(),
            cy + (radius + sw * 0.9) * dot_angle.sin(),
            3.2 * scale,
            theme.ring_privacy_alert,
        );
    }

    // 4. Center: live time + keyboard layout
    let time_size = 16.5 * scale;
    let lang_size = 11.5 * scale;
    let text_w = bounds.w - sw * 2.2;
    let text_x = bounds.x + sw * 1.1;
    text.draw_text(
        pixmap,
        &snap.time_hhmm,
        text_x,
        cy - time_size * 0.96,
        text_w,
        time_size,
        true,
        true,
        theme.text_primary,
    );
    text.draw_text(
        pixmap,
        &snap.keyboard_layout,
        text_x,
        cy + lang_size * 0.25,
        text_w,
        lang_size,
        false,
        true,
        theme.text_secondary,
    );
}
