//! Vertical left-edge Eon-Shell Dock laid out using `taffy` Flexbox.

use crate::draw::{
    draw_dock_favorite_glyph, draw_launcher_emblem, fill_circle, fill_rounded_rect,
    stroke_circle, stroke_line, Rect,
};
use crate::status_ring::draw_status_ring;
use crate::text::TextEngine;
use crate::{ActivePanel, HitTarget, ShellState};
use eon_theme::Theme;
use taffy::prelude::*;
use tiny_skia::Pixmap;

pub const FAVORITE_NAMES: [&str; 5] = [
    "x-www-browser",
    "xdg-open .",
    "telegram-desktop",
    "x-terminal-emulator",
    "gnome-control-center",
];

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

    // Compute exact slot coordinates with Taffy Flexbox column.
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let ring_size = Theme::STATUS_RING_SIZE * scale;
    let icon_size = Theme::FAV_ICON_SIZE * scale;
    let fav_gap = (Theme::FAV_ICON_GAP * scale).min((dock_bounds.h - ring_size * 2.0 - icon_size * 5.0 - 48.0 * scale).max(8.0) / 5.0);
    let pad_v = 13.0 * scale;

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

    let mut fav_nodes = Vec::with_capacity(5);
    for _ in 0..5 {
        fav_nodes.push(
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
                    bottom: length(28.0 * scale),
                },
                ..Default::default()
            },
            &fav_nodes,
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

    // 2. Pinned favorite apps
    let fav_group_layout = tree.layout(fav_group).unwrap();
    let gx = dock_bounds.x + fav_group_layout.location.x;
    let gy = dock_bounds.y + fav_group_layout.location.y;

    for (idx, &node) in fav_nodes.iter().enumerate() {
        let rect = node_rect(node, gx, gy);
        let (cx, cy) = rect.center();
        let r = rect.w * 0.5;
        let is_hovered = state.hovered == Some(HitTarget::LaunchFavorite(idx));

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
            if is_hovered {
                theme.accent_teal
            } else {
                theme.fav_border
            },
        );
        draw_dock_favorite_glyph(pixmap, idx, cx, cy, r * 0.72, theme.text_primary);

        // Subtle running dot indicator on the left edge for active apps (e.g. Browser & Terminal).
        if idx == 0 || idx == 3 {
            let dot = Rect::new(
                dock_bounds.x + 3.0 * scale,
                cy - 5.0 * scale,
                3.5 * scale,
                10.0 * scale,
            );
            fill_rounded_rect(pixmap, dot, [2.0 * scale; 4], theme.accent_teal);
        }

        hits.push((rect, HitTarget::LaunchFavorite(idx)));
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
