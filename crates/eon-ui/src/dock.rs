//! Vertical left-edge Eon-Shell Dock laid out using `taffy` Flexbox.
//! Displays ONLY user-pinned applications and dynamically running Wayland apps.

use crate::draw::{
    draw_launcher_emblem, draw_plus_icon, fill_circle, fill_rounded_rect, stroke_circle,
    stroke_line, Rect,
};
use crate::status_ring::draw_status_ring;
use crate::text::TextEngine;
use crate::{ActivePanel, HitTarget, ShellState};
use eon_theme::{Rgba, Theme};
use taffy::prelude::*;
use tiny_skia::Pixmap;

/// Renders the vertical dock column inside `dock_bounds` and appends interactive
/// hit regions into `hits`.
pub fn render_dock(
    pixmap: &mut Pixmap,
    text: &mut TextEngine,
    theme: &Theme,
    state: &ShellState,
    dock_bounds: Rect,
    scale: f32,
    hits: &mut Vec<(Rect, HitTarget)>,
) {
    // Draw translucent dock backdrop + subtle vertical glass edge.
    fill_rounded_rect(pixmap, dock_bounds, [0.0; 4], theme.dock_backdrop);
    stroke_line(
        pixmap,
        dock_bounds.x + dock_bounds.w - 0.5,
        dock_bounds.y,
        dock_bounds.x + dock_bounds.w - 0.5,
        dock_bounds.y + dock_bounds.h,
        1.0,
        theme.accent_teal.with_alpha(55),
    );
    if dock_bounds.x > 1.0 {
        stroke_line(
            pixmap,
            dock_bounds.x + 0.5,
            dock_bounds.y,
            dock_bounds.x + 0.5,
            dock_bounds.y + dock_bounds.h,
            1.0,
            theme.accent_teal.with_alpha(40),
        );
    }

    let dock_items = state.dock_items();
    let ring_size = Theme::STATUS_RING_SIZE * scale;
    let icon_size = Theme::FAV_ICON_SIZE * scale;
    let pad_v = 13.0 * scale;
    let available_mid = (dock_bounds.h - ring_size * 2.0 - pad_v * 2.0 - 36.0 * scale).max(0.0);
    let max_fit = ((available_mid + 10.0 * scale) / (icon_size + 10.0 * scale)).floor() as usize;
    let visible_count = dock_items.len().min(max_fit);

    let fav_gap = if visible_count > 1 {
        let ideal = Theme::FAV_ICON_GAP * scale;
        let max_gap = ((available_mid - icon_size * visible_count as f32)
            / (visible_count as f32 - 1.0))
            .max(6.0 * scale);
        ideal.min(max_gap)
    } else {
        0.0
    };

    let mut tree: TaffyTree<()> = TaffyTree::new();

    let status_node = tree
        .new_leaf(Style {
            size: Size {
                width: length(ring_size),
                height: length(ring_size),
            },
            ..Default::default()
        })
        .unwrap();

    let spacer_node = tree
        .new_leaf(Style {
            flex_grow: 1.0,
            ..Default::default()
        })
        .unwrap();

    let mut item_nodes = Vec::with_capacity(visible_count);
    for _ in 0..visible_count {
        item_nodes.push(
            tree.new_leaf(Style {
                size: Size {
                    width: length(icon_size),
                    height: length(icon_size),
                },
                ..Default::default()
            })
            .unwrap(),
        );
    }

    let fav_group = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: Some(AlignItems::Center),
                gap: Size {
                    width: length(0.0_f32),
                    height: length(fav_gap),
                },
                margin: taffy::Rect {
                    left: length(0.0_f32),
                    right: length(0.0_f32),
                    top: length(0.0_f32),
                    bottom: length(if visible_count > 0 { 22.0 * scale } else { 0.0_f32 }),
                },
                ..Default::default()
            },
            &item_nodes,
        )
        .unwrap();

    let launcher_node = tree
        .new_leaf(Style {
            size: Size {
                width: length(ring_size),
                height: length(ring_size),
            },
            ..Default::default()
        })
        .unwrap();

    let root = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: Some(AlignItems::Center),
                size: Size {
                    width: length(dock_bounds.w),
                    height: length(dock_bounds.h),
                },
                padding: taffy::Rect {
                    left: length(0.0_f32),
                    right: length(0.0_f32),
                    top: length(pad_v),
                    bottom: length(pad_v),
                },
                ..Default::default()
            },
            &[status_node, spacer_node, fav_group, launcher_node],
        )
        .unwrap();

    tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(dock_bounds.w),
            height: AvailableSpace::Definite(dock_bounds.h),
        },
    )
    .unwrap();

    let node_rect = |node: NodeId, offset_x: f32, offset_y: f32| -> Rect {
        let l = tree.layout(node).unwrap();
        Rect::new(
            offset_x + l.location.x,
            offset_y + l.location.y,
            l.size.width,
            l.size.height,
        )
    };

    // 1. Top `system status module` ring
    let status_rect = node_rect(status_node, dock_bounds.x, dock_bounds.y);
    draw_status_ring(
        pixmap,
        text,
        theme,
        &state.snapshot,
        status_rect,
        scale,
        state.active_panel == ActivePanel::ControlCenter,
        state.hovered == Some(HitTarget::ToggleControlCenter),
    );
    hits.push((status_rect, HitTarget::ToggleControlCenter));

    // 2. Dynamic Dock items (user-pinned and live running apps only)
    let fav_group_layout = tree.layout(fav_group).unwrap();
    let gx = dock_bounds.x + fav_group_layout.location.x;
    let gy = dock_bounds.y + fav_group_layout.location.y;

    for (idx, &node) in item_nodes.iter().enumerate() {
        let item = &dock_items[idx];
        let rect = node_rect(node, gx, gy);
        let (cx, cy) = rect.center();
        let r = rect.w * 0.5;
        let item_hovered = state.hovered == Some(HitTarget::DockItem(idx));
        let pin_hovered = state.hovered == Some(HitTarget::ToggleDockPin(idx));
        let is_hovered = item_hovered || pin_hovered;
        let is_running = !item.running_handles.is_empty();

        fill_circle(
            pixmap,
            cx,
            cy,
            r,
            if is_hovered {
                theme.fav_hover_fill
            } else {
                theme.fav_fill
            },
        );
        stroke_circle(
            pixmap,
            cx,
            cy,
            r - theme.fav_border_width * 0.5 * scale,
            theme.fav_border_width * scale,
            if is_hovered || item.activated {
                theme.accent_teal
            } else {
                theme.fav_border
            },
        );

        let [ar, ag, ab] = item.accent_rgb;
        fill_circle(pixmap, cx, cy, r * 0.64, Rgba(ar, ag, ab, 232));
        text.draw_text(
            pixmap,
            &item.badge_text,
            cx - r * 0.64,
            cy - 8.5 * scale,
            r * 1.28,
            13.5 * scale,
            true,
            true,
            theme.text_primary,
        );

        // Live running window bar on the left edge (bright when focused).
        if is_running {
            let dot = Rect::new(
                dock_bounds.x + 3.0 * scale,
                cy - if item.activated { 9.0 } else { 5.0 } * scale,
                3.5 * scale,
                if item.activated { 18.0 } else { 10.0 } * scale,
            );
            fill_rounded_rect(
                pixmap,
                dot,
                [2.0 * scale; 4],
                if item.activated {
                    theme.accent_teal
                } else {
                    theme.accent_teal.with_alpha(175)
                },
            );
        }

        // Subtle bottom-right anchor dot for user-pinned apps.
        if item.pinned && !is_hovered {
            fill_circle(
                pixmap,
                cx + r * 0.68,
                cy + r * 0.68,
                3.2 * scale,
                theme.accent_teal,
            );
        }

        hits.push((rect, HitTarget::DockItem(idx)));

        // Top-right corner badge to pin a running app or unpin a pinned app on hover.
        let pin_sz = 18.0 * scale;
        let pin_rect = Rect::new(
            cx + r * 0.52 - pin_sz * 0.5,
            cy - r * 0.52 - pin_sz * 0.5,
            pin_sz,
            pin_sz,
        );
        if is_hovered {
            fill_circle(
                pixmap,
                pin_rect.center().0,
                pin_rect.center().1,
                pin_sz * 0.5,
                if pin_hovered {
                    if item.pinned {
                        theme.danger_border
                    } else {
                        theme.accent_teal
                    }
                } else {
                    Rgba(16, 22, 26, 235)
                },
            );
            stroke_circle(
                pixmap,
                pin_rect.center().0,
                pin_rect.center().1,
                pin_sz * 0.5 - 0.6,
                1.1,
                if item.pinned {
                    theme.danger_border
                } else {
                    theme.accent_teal
                },
            );
            if item.pinned {
                let (px, py) = pin_rect.center();
                let d = 3.2 * scale;
                stroke_line(pixmap, px - d, py - d, px + d, py + d, 1.5, theme.text_primary);
                stroke_line(pixmap, px + d, py - d, px - d, py + d, 1.5, theme.text_primary);
            } else {
                draw_plus_icon(
                    pixmap,
                    pin_rect.center().0,
                    pin_rect.center().1,
                    pin_sz * 0.72,
                    theme.text_primary,
                );
            }
        }
        hits.push((pin_rect, HitTarget::ToggleDockPin(idx)));
    }

    // 3. Bottom Applications launcher circle
    let launcher_rect = node_rect(launcher_node, dock_bounds.x, dock_bounds.y);
    let (lcx, lcy) = launcher_rect.center();
    let lr = launcher_rect.w * 0.5;
    let apps_open = state.active_panel == ActivePanel::AppMenu;
    let launcher_hovered = state.hovered == Some(HitTarget::ToggleAppMenu);

    if apps_open || launcher_hovered {
        fill_circle(
            pixmap,
            lcx,
            lcy,
            lr,
            if apps_open {
                theme.accent_teal.with_alpha(80)
            } else {
                theme.fav_fill
            },
        );
    }
    stroke_circle(
        pixmap,
        lcx,
        lcy,
        lr - theme.ring_stroke_width * 0.5 * scale,
        theme.ring_stroke_width * scale,
        if apps_open {
            theme.accent_teal
        } else {
            theme.launcher_border
        },
    );
    draw_launcher_emblem(pixmap, lcx, lcy, lr * 0.85, apps_open, theme.accent_teal);
    hits.push((launcher_rect, HitTarget::ToggleAppMenu));
}
