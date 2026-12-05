//! Control Center & Notifications drawer (`79:610` / `80:4`).

use crate::draw::{
    draw_battery_icon, draw_bluetooth_icon, draw_dnd_icon, draw_night_light_icon,
    draw_perf_icon, draw_reboot_icon, draw_volume_icon, draw_wifi_icon, fill_circle,
    fill_rounded_rect, stroke_circle, stroke_line, stroke_rounded_rect, Rect,
};
use crate::text::TextEngine;
use crate::{HitTarget, ShellState};
use eon_theme::{Rgba, Theme};
use taffy::prelude::*;
use tiny_skia::Pixmap;

/// Renders the Control Center + Notifications drawer inside `drawer_bounds`.
pub fn render_control_center(
    pixmap: &mut Pixmap,
    text: &mut TextEngine,
    theme: &Theme,
    state: &ShellState,
    drawer_bounds: Rect,
    scale: f32,
    hits: &mut Vec<(Rect, HitTarget)>,
) {
    // Semi-transparent dark backdrop behind the cards.
    fill_rounded_rect(pixmap, drawer_bounds, [0.0; 4], theme.control_backdrop);

    let pad_x = 12.0 * scale;
    let w = drawer_bounds.w;
    let r = theme.card_radius * scale;

    // 1. Header strip (height 102 * scale): Clock + status icons on top, Reboot/Power right below clock.
    let header_rect = Rect::new(drawer_bounds.x, drawer_bounds.y, w, 102.0 * scale);
    fill_rounded_rect(pixmap, header_rect, [0.0, 0.0, r, 0.0], theme.card_surface);

    text.draw_text(
        pixmap,
        &state.snapshot.time_hhmm,
        header_rect.x + 15.0 * scale,
        header_rect.y + 12.0 * scale,
        92.0 * scale,
        28.0 * scale,
        true,
        false,
        theme.text_primary,
    );
    text.draw_text(
        pixmap,
        &state.snapshot.date_dmy,
        header_rect.x + 108.0 * scale,
        header_rect.y + 20.0 * scale,
        105.0 * scale,
        16.0 * scale,
        false,
        false,
        theme.text_secondary,
    );

    // Compact status indicators + collapse button aligned neatly at the header top-right.
    let status_cy = header_rect.y + 28.0 * scale;
    draw_wifi_icon(
        pixmap,
        header_rect.x + w - 116.0 * scale,
        status_cy,
        20.0 * scale,
        if state.snapshot.wifi_available && state.toggles[0] {
            theme.text_secondary
        } else {
            theme.text_muted.with_alpha(95)
        },
    );
    draw_bluetooth_icon(
        pixmap,
        header_rect.x + w - 86.0 * scale,
        status_cy,
        20.0 * scale,
        if state.snapshot.bluetooth_available && state.toggles[1] {
            theme.text_secondary
        } else {
            theme.text_muted.with_alpha(95)
        },
    );
    draw_battery_icon(
        pixmap,
        header_rect.x + w - 54.0 * scale,
        status_cy,
        22.0 * scale,
        state.snapshot.battery.percent,
        theme.text_secondary,
    );

    let close_sz = 26.0 * scale;
    let close_rect = Rect::new(
        header_rect.x + w - 12.0 * scale - close_sz,
        status_cy - close_sz * 0.5,
        close_sz,
        close_sz,
    );
    let close_hovered = state.hovered == Some(HitTarget::ToggleControlCenter);
    fill_circle(
        pixmap,
        close_rect.center().0,
        close_rect.center().1,
        close_sz * 0.5,
        if close_hovered {
            theme.pill_active_fill
        } else {
            Rgba(255, 255, 255, 18)
        },
    );
    stroke_circle(
        pixmap,
        close_rect.center().0,
        close_rect.center().1,
        close_sz * 0.5 - 0.6,
        1.0,
        if close_hovered {
            theme.accent_teal
        } else {
            theme.accent_teal.with_alpha(90)
        },
    );
    let (ccx, ccy) = close_rect.center();
    let arm = 4.2 * scale;
    stroke_line(pixmap, ccx + arm * 0.45, ccy - arm, ccx - arm * 0.55, ccy, 1.8, theme.text_primary);
    stroke_line(pixmap, ccx - arm * 0.55, ccy, ccx + arm * 0.45, ccy + arm, 1.8, theme.text_primary);
    hits.push((close_rect, HitTarget::ToggleControlCenter));

    // Restart pill directly below the clock (Shutdown lives in the Dock status ring while open).
    let btn_y = header_rect.y + 56.0 * scale;
    let btn_h = 32.0 * scale;
    let reboot_rect = Rect::new(header_rect.x + 15.0 * scale, btn_y, 112.0 * scale, btn_h);
    draw_header_action_pill(
        pixmap,
        text,
        reboot_rect,
        "Restart",
        false,
        state.hovered == Some(HitTarget::RebootAction),
        theme,
        scale,
    );
    hits.push((reboot_rect, HitTarget::RebootAction));

    // 2. "Control center" label + card
    let cc_label_y = header_rect.y + header_rect.h + 10.0 * scale;
    text.draw_text(
        pixmap,
        "Control center",
        drawer_bounds.x + 15.0 * scale,
        cc_label_y,
        200.0 * scale,
        16.0 * scale,
        false,
        false,
        theme.text_secondary,
    );

    let cc_card = Rect::new(
        drawer_bounds.x,
        cc_label_y + 28.0 * scale,
        w,
        178.0 * scale,
    );
    fill_rounded_rect(pixmap, cc_card, [0.0, r, r, 0.0], theme.card_surface);

    // Quick toggles row via Taffy Flexbox
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let pill_h = 42.0 * scale;
    let pill_nodes: Vec<_> = (0..5)
        .map(|_| {
            tree.new_leaf(Style {
                flex_grow: 1.0,
                size: Size {
                    width: auto(),
                    height: length(pill_h),
                },
                ..Default::default()
            })
            .unwrap()
        })
        .collect();
    let row = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                gap: Size {
                    width: length(13.0 * scale),
                    height: length(0.0_f32),
                },
                size: Size {
                    width: length(cc_card.w - pad_x * 2.0),
                    height: length(pill_h),
                },
                ..Default::default()
            },
            &pill_nodes,
        )
        .unwrap();
    tree.compute_layout(
        row,
        Size {
            width: AvailableSpace::Definite(cc_card.w - pad_x * 2.0),
            height: AvailableSpace::Definite(pill_h),
        },
    )
    .unwrap();

    for (idx, &node) in pill_nodes.iter().enumerate() {
        let l = tree.layout(node).unwrap();
        let pill_rect = Rect::new(
            cc_card.x + pad_x + l.location.x,
            cc_card.y + 12.0 * scale + l.location.y,
            l.size.width,
            l.size.height,
        );
        let available = match idx {
            0 => state.snapshot.wifi_available,
            1 => state.snapshot.bluetooth_available,
            4 => state.snapshot.power_profile_available,
            _ => true,
        };
        let active = available && state.toggles[idx];
        let hovered = available && state.hovered == Some(HitTarget::QuickToggle(idx));
        let fill = if !available {
            Rgba(255, 255, 255, 10)
        } else if active {
            if hovered {
                theme.accent_teal.with_alpha(190)
            } else {
                theme.pill_active_fill
            }
        } else if hovered {
            theme.pill_inactive_fill.with_alpha(52)
        } else {
            theme.pill_inactive_fill
        };
        let border = if !available {
            theme.text_muted.with_alpha(60)
        } else if active {
            theme.pill_active_border
        } else {
            theme.pill_inactive_border
        };

        fill_rounded_rect(pixmap, pill_rect, [theme.pill_radius * scale; 4], fill);
        stroke_rounded_rect(pixmap, pill_rect, [theme.pill_radius * scale; 4], 1.0, border);

        let (pcx, pcy) = pill_rect.center();
        let icon_col = if !available {
            theme.text_muted.with_alpha(95)
        } else if active {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        let icon_sz = 23.0 * scale;
        match idx {
            0 => draw_wifi_icon(pixmap, pcx, pcy, icon_sz, icon_col),
            1 => draw_bluetooth_icon(pixmap, pcx, pcy, icon_sz, icon_col),
            2 => draw_dnd_icon(pixmap, pcx, pcy, icon_sz, icon_col),
            3 => draw_night_light_icon(pixmap, pcx, pcy, icon_sz, icon_col),
            _ => draw_perf_icon(pixmap, pcx, pcy, icon_sz, icon_col),
        }
        hits.push((pill_rect, HitTarget::QuickToggle(idx)));
    }

    // Sliders: Brightness + Volume
    let btn_sz = 42.0 * scale;
    let slider_w = cc_card.w - pad_x * 2.0 - btn_sz - 10.0 * scale;
    let slider_h = 18.0 * scale;

    let bright_y = cc_card.y + 70.0 * scale;
    let bright_track = Rect::new(
        cc_card.x + pad_x,
        bright_y + (btn_sz - slider_h) * 0.5,
        slider_w,
        slider_h,
    );
    draw_slider(
        pixmap,
        bright_track,
        if state.snapshot.backlight_available {
            state.snapshot.brightness
        } else {
            0.0
        },
        theme,
        scale,
    );
    if state.snapshot.backlight_available {
        hits.push((bright_track, HitTarget::BrightnessSlider(bright_track)));
    }

    let bright_btn = Rect::new(cc_card.x + cc_card.w - pad_x - btn_sz, bright_y, btn_sz, btn_sz);
    fill_circle(
        pixmap,
        bright_btn.center().0,
        bright_btn.center().1,
        btn_sz * 0.5,
        if state.snapshot.backlight_available {
            theme.pill_active_fill
        } else {
            theme.pill_inactive_fill
        },
    );
    stroke_circle(
        pixmap,
        bright_btn.center().0,
        bright_btn.center().1,
        btn_sz * 0.5 - 0.5,
        1.0,
        if state.snapshot.backlight_available {
            theme.pill_active_border
        } else {
            theme.pill_inactive_border
        },
    );
    draw_night_light_icon(
        pixmap,
        bright_btn.center().0,
        bright_btn.center().1,
        22.0 * scale,
        if state.snapshot.backlight_available {
            theme.text_primary
        } else {
            theme.text_muted
        },
    );

    let vol_y = cc_card.y + 124.0 * scale;
    let vol_track = Rect::new(
        cc_card.x + pad_x,
        vol_y + (btn_sz - slider_h) * 0.5,
        slider_w,
        slider_h,
    );
    let vol_val = if state.muted { 0.0 } else { state.snapshot.volume };
    draw_slider(pixmap, vol_track, vol_val, theme, scale);
    hits.push((vol_track, HitTarget::VolumeSlider(vol_track)));

    let vol_btn = Rect::new(cc_card.x + cc_card.w - pad_x - btn_sz, vol_y, btn_sz, btn_sz);
    fill_circle(
        pixmap,
        vol_btn.center().0,
        vol_btn.center().1,
        btn_sz * 0.5,
        if state.muted { theme.pill_inactive_fill } else { theme.pill_active_fill },
    );
    stroke_circle(
        pixmap,
        vol_btn.center().0,
        vol_btn.center().1,
        btn_sz * 0.5 - 0.5,
        1.0,
        if state.muted { theme.pill_inactive_border } else { theme.pill_active_border },
    );
    draw_volume_icon(
        pixmap,
        vol_btn.center().0,
        vol_btn.center().1,
        22.0 * scale,
        state.muted,
        theme.text_primary,
    );
    hits.push((vol_btn, HitTarget::ToggleMute));

    // 3. "Notifications" section header + DND / Clear controls
    let notif_label_y = cc_card.y + cc_card.h + 12.0 * scale;
    let count = state.notifications.items.len();
    let title = if count == 0 {
        "Notifications".to_string()
    } else {
        format!("Notifications ({count})")
    };
    text.draw_text(
        pixmap,
        &title,
        drawer_bounds.x + 15.0 * scale,
        notif_label_y,
        200.0 * scale,
        16.0 * scale,
        false,
        false,
        theme.text_secondary,
    );

    if state.toggles[2] {
        let dnd_badge = Rect::new(
            drawer_bounds.x + 170.0 * scale,
            notif_label_y - 1.0 * scale,
            46.0 * scale,
            20.0 * scale,
        );
        fill_rounded_rect(pixmap, dnd_badge, [10.0 * scale; 4], theme.pill_active_fill);
        text.draw_text(
            pixmap,
            "DND",
            dnd_badge.x,
            dnd_badge.y + 3.0 * scale,
            dnd_badge.w,
            11.0 * scale,
            true,
            true,
            theme.text_primary,
        );
    }

    if count > 0 {
        let clear_rect = Rect::new(
            drawer_bounds.x + w - 74.0 * scale,
            notif_label_y - 2.0 * scale,
            62.0 * scale,
            22.0 * scale,
        );
        let clear_hover = state.hovered == Some(HitTarget::ClearNotifications);
        fill_rounded_rect(
            pixmap,
            clear_rect,
            [11.0 * scale; 4],
            if clear_hover { theme.pill_active_fill } else { theme.pill_inactive_fill },
        );
        stroke_rounded_rect(
            pixmap,
            clear_rect,
            [11.0 * scale; 4],
            1.0,
            if clear_hover { theme.accent_teal } else { theme.pill_inactive_border },
        );
        text.draw_text(
            pixmap,
            "Clear",
            clear_rect.x,
            clear_rect.y + 4.0 * scale,
            clear_rect.w,
            12.0 * scale,
            false,
            true,
            theme.text_primary,
        );
        hits.push((clear_rect, HitTarget::ClearNotifications));
    }

    let notif_y = notif_label_y + 28.0 * scale;
    let notif_h = (drawer_bounds.y + drawer_bounds.h - notif_y).max(60.0);
    let notif_card = Rect::new(drawer_bounds.x, notif_y, w, notif_h);
    fill_rounded_rect(pixmap, notif_card, [0.0, r, 0.0, 0.0], theme.card_surface);

    let mut top_y = notif_card.y + 12.0 * scale;
    if state.power_confirm_armed {
        let warn_rect = Rect::new(
            notif_card.x + pad_x,
            top_y,
            notif_card.w - pad_x * 2.0,
            34.0 * scale,
        );
        fill_rounded_rect(pixmap, warn_rect, [8.0 * scale; 4], theme.danger_fill);
        stroke_rounded_rect(pixmap, warn_rect, [8.0 * scale; 4], 1.0, theme.danger_border);
        text.draw_text(
            pixmap,
            "Click Power again to power off",
            warn_rect.x + 8.0 * scale,
            warn_rect.y + 8.0 * scale,
            warn_rect.w - 16.0 * scale,
            13.5 * scale,
            true,
            true,
            theme.text_primary,
        );
        top_y += 44.0 * scale;
    }

    if state.notifications.items.is_empty() {
        let empty_y = if state.power_confirm_armed {
            top_y + 28.0 * scale
        } else {
            notif_card.y + notif_card.h * 0.45
        };
        text.draw_text(
            pixmap,
            "No notifications",
            notif_card.x + 20.0 * scale,
            empty_y,
            notif_card.w - 40.0 * scale,
            22.0 * scale,
            false,
            true,
            theme.text_muted,
        );
        return;
    }

    let item_h = 84.0 * scale;
    let item_gap = 10.0 * scale;
    for item in state.notifications.items.iter().take(6) {
        if top_y + item_h > notif_card.y + notif_card.h - 10.0 * scale {
            break;
        }
        let card = Rect::new(
            notif_card.x + pad_x,
            top_y,
            notif_card.w - pad_x * 2.0,
            item_h,
        );
        fill_rounded_rect(pixmap, card, [8.0 * scale; 4], Rgba(20, 26, 30, 188));
        stroke_rounded_rect(
            pixmap,
            card,
            [8.0 * scale; 4],
            1.0,
            theme.accent_teal.with_alpha(90),
        );

        let dismiss_sz = 20.0 * scale;
        let dismiss_rect = Rect::new(
            card.x + card.w - dismiss_sz - 10.0 * scale,
            card.y + 8.0 * scale,
            dismiss_sz,
            dismiss_sz,
        );
        let dismiss_hover = state.hovered == Some(HitTarget::DismissNotification(item.id));
        fill_circle(
            pixmap,
            dismiss_rect.center().0,
            dismiss_rect.center().1,
            dismiss_sz * 0.5,
            if dismiss_hover {
                theme.danger_fill
            } else {
                Rgba(255, 255, 255, 24)
            },
        );
        let (dcx, dcy) = dismiss_rect.center();
        let x_off = 4.0 * scale;
        stroke_line(
            pixmap,
            dcx - x_off,
            dcy - x_off,
            dcx + x_off,
            dcy + x_off,
            1.5,
            theme.text_secondary,
        );
        stroke_line(
            pixmap,
            dcx + x_off,
            dcy - x_off,
            dcx - x_off,
            dcy + x_off,
            1.5,
            theme.text_secondary,
        );
        hits.push((dismiss_rect, HitTarget::DismissNotification(item.id)));

        text.draw_text(
            pixmap,
            &item.app_name,
            card.x + 12.0 * scale,
            card.y + 9.0 * scale,
            card.w - 92.0 * scale,
            11.5 * scale,
            true,
            false,
            theme.accent_teal,
        );
        text.draw_text(
            pixmap,
            &item.timestamp,
            dismiss_rect.x - 44.0 * scale,
            card.y + 9.0 * scale,
            40.0 * scale,
            11.0 * scale,
            false,
            false,
            theme.text_muted,
        );

        let summary = truncate_chars(&item.summary, 42);
        text.draw_text(
            pixmap,
            &summary,
            card.x + 12.0 * scale,
            card.y + 29.0 * scale,
            card.w - 24.0 * scale,
            14.0 * scale,
            true,
            false,
            theme.text_primary,
        );

        let body = if item.body.is_empty() {
            "Notification received".to_string()
        } else {
            truncate_chars(&item.body, 54)
        };
        text.draw_text(
            pixmap,
            &body,
            card.x + 12.0 * scale,
            card.y + 52.0 * scale,
            card.w - 24.0 * scale,
            12.0 * scale,
            false,
            false,
            theme.text_secondary,
        );

        top_y += item_h + item_gap;
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn draw_slider(pixmap: &mut Pixmap, track: Rect, value: f32, theme: &Theme, scale: f32) {
    let r = track.h * 0.5;
    fill_rounded_rect(pixmap, track, [r; 4], theme.slider_track);
    let v = value.clamp(0.0, 1.0);
    let pad = 1.5 * scale;
    let fill_h = (track.h - pad * 2.0).max(4.0);
    let fill_w = ((track.w - pad * 2.0) * v).max(if v > 0.0 { fill_h } else { 0.0 });
    if fill_w > 0.0 {
        let fill_rect = Rect::new(track.x + pad, track.y + pad, fill_w, fill_h);
        fill_rounded_rect(pixmap, fill_rect, [fill_h * 0.5; 4], theme.slider_fill);
    }
}

fn draw_header_action_pill(
    pixmap: &mut Pixmap,
    text: &mut TextEngine,
    rect: Rect,
    label: &str,
    armed: bool,
    hovered: bool,
    theme: &Theme,
    scale: f32,
) {
    let radius = rect.h * 0.5;
    let fill = if armed {
        theme.danger_fill
    } else if hovered {
        theme.pill_active_fill
    } else {
        Rgba(255, 255, 255, 20)
    };
    let border = if armed {
        theme.danger_border
    } else if hovered {
        theme.accent_teal
    } else {
        theme.accent_teal.with_alpha(110)
    };
    fill_rounded_rect(pixmap, rect, [radius; 4], fill);
    stroke_rounded_rect(pixmap, rect, [radius; 4], 1.1, border);
    let icon_x = rect.x + 17.0 * scale;
    let icon_y = rect.center().1;
    let icon_col = if armed {
        theme.ring_privacy_alert
    } else {
        theme.text_primary
    };
    draw_reboot_icon(pixmap, icon_x, icon_y, 15.0 * scale, icon_col);
    text.draw_text(
        pixmap,
        label,
        rect.x + 30.0 * scale,
        rect.y + 8.0 * scale,
        rect.w - 38.0 * scale,
        13.0 * scale,
        true,
        false,
        theme.text_primary,
    );
}
