//! `Menu Apps` drawer (`79:382`) with `taffy` 5-column CSS Grid & bottom search bar.

use crate::draw::{
    draw_check_icon, draw_plus_icon, draw_search_icon, fill_circle, fill_rounded_rect,
    stroke_circle, stroke_line, stroke_rounded_rect, Rect,
};
use crate::text::TextEngine;
use crate::{HitTarget, ShellState};
use eon_theme::{Rgba, Theme};
use taffy::prelude::*;
use tiny_skia::Pixmap;

/// Renders the `Menu Apps` panel inside `drawer_bounds`.
pub fn render_app_menu(
    pixmap: &mut Pixmap,
    text: &mut TextEngine,
    theme: &Theme,
    state: &ShellState,
    drawer_bounds: Rect,
    scale: f32,
    hits: &mut Vec<(Rect, HitTarget)>,
) {
    fill_rounded_rect(pixmap, drawer_bounds, [0.0; 4], theme.apps_backdrop);
    stroke_line(
        pixmap,
        drawer_bounds.x + drawer_bounds.w - 0.5,
        drawer_bounds.y,
        drawer_bounds.x + drawer_bounds.w - 0.5,
        drawer_bounds.y + drawer_bounds.h,
        1.0,
        theme.accent_teal.with_alpha(65),
    );

    // Header title: "Applications" + pin hint
    text.draw_text(
        pixmap,
        "Applications",
        drawer_bounds.x,
        drawer_bounds.y + 18.0 * scale,
        drawer_bounds.w,
        16.0 * scale,
        true,
        true,
        theme.text_secondary,
    );
    text.draw_text(
        pixmap,
        "Click to launch  ·  + to pin to Dock",
        drawer_bounds.x,
        drawer_bounds.y + 40.0 * scale,
        drawer_bounds.w,
        11.0 * scale,
        false,
        true,
        theme.text_muted,
    );

    // 5-column grid using Taffy CSS Grid
    let grid_x = drawer_bounds.x + 14.0 * scale;
    let grid_y = drawer_bounds.y + 68.0 * scale;
    let grid_w = drawer_bounds.w - 28.0 * scale;
    let icon_sz = 60.0 * scale;
    let cell_h = 84.0 * scale;
    let col_gap = 18.0 * scale;
    let row_gap = 20.0 * scale;

    let max_rows = (((drawer_bounds.h - 170.0 * scale) / (cell_h + row_gap)).floor() as usize).clamp(1, 5);
    let visible_count = state.apps.len().min(max_rows * 5);

    let mut tree: TaffyTree<()> = TaffyTree::new();
    let item_nodes: Vec<_> = (0..visible_count)
        .map(|_| {
            tree.new_leaf(Style {
                size: Size {
                    width: auto(),
                    height: length(cell_h),
                },
                ..Default::default()
            })
            .unwrap()
        })
        .collect();

    let grid = tree
        .new_with_children(
            Style {
                display: Display::Grid,
                grid_template_columns: vec![repeat(5, vec![fr(1.0_f32)])],
                gap: Size {
                    width: length(col_gap),
                    height: length(row_gap),
                },
                size: Size {
                    width: length(grid_w),
                    height: auto(),
                },
                ..Default::default()
            },
            &item_nodes,
        )
        .unwrap();

    tree.compute_layout(
        grid,
        Size {
            width: AvailableSpace::Definite(grid_w),
            height: AvailableSpace::MaxContent,
        },
    )
    .unwrap();

    if visible_count == 0 {
        text.draw_text(
            pixmap,
            "No desktop applications installed",
            drawer_bounds.x + 20.0 * scale,
            drawer_bounds.y + drawer_bounds.h * 0.42,
            drawer_bounds.w - 40.0 * scale,
            15.0 * scale,
            false,
            true,
            theme.text_muted,
        );
    }

    for (idx, &node) in item_nodes.iter().enumerate() {
        let app = &state.apps[idx];
        let l = tree.layout(node).unwrap();
        let cell_rect = Rect::new(
            grid_x + l.location.x,
            grid_y + l.location.y,
            l.size.width,
            l.size.height,
        );
        let icon_cx = cell_rect.x + cell_rect.w * 0.5;
        let icon_cy = cell_rect.y + icon_sz * 0.5;
        let radius = icon_sz * 0.5;
        let hovered = state.hovered == Some(HitTarget::LaunchApp(idx));
        let pin_hovered = state.hovered == Some(HitTarget::ToggleAppPin(idx));
        let pinned = state.is_app_pinned(app);

        fill_circle(
            pixmap,
            icon_cx,
            icon_cy,
            radius,
            if hovered {
                theme.fav_hover_fill
            } else {
                theme.app_tile_fill
            },
        );
        stroke_circle(
            pixmap,
            icon_cx,
            icon_cy,
            radius - 0.9 * scale,
            1.75 * scale,
            if hovered || pinned {
                theme.accent_teal
            } else {
                theme.app_tile_border
            },
        );

        // Colored app emblem circle + crisp 2-letter monogram
        let [ar, ag, ab] = app.accent_rgb;
        fill_circle(
            pixmap,
            icon_cx,
            icon_cy,
            radius * 0.62,
            Rgba(ar, ag, ab, 235),
        );
        text.draw_text(
            pixmap,
            &app.badge_text,
            icon_cx - radius * 0.62,
            icon_cy - 8.5 * scale,
            radius * 1.24,
            13.5 * scale,
            true,
            true,
            theme.text_primary,
        );

        let label = ellipsize(&app.name, 9);
        text.draw_text(
            pixmap,
            &label,
            cell_rect.x - 6.0 * scale,
            cell_rect.y + icon_sz + 6.0 * scale,
            cell_rect.w + 12.0 * scale,
            12.0 * scale,
            false,
            true,
            theme.text_primary,
        );

        hits.push((cell_rect, HitTarget::LaunchApp(idx)));

        // Pin / Unpin corner button at top-right of the icon circle
        let pin_sz = 18.0 * scale;
        let pin_rect = Rect::new(
            icon_cx + radius * 0.58 - pin_sz * 0.5,
            icon_cy - radius * 0.58 - pin_sz * 0.5,
            pin_sz,
            pin_sz,
        );
        let pin_fill = if pinned {
            if pin_hovered {
                theme.danger_border
            } else {
                theme.accent_teal
            }
        } else if pin_hovered {
            theme.accent_teal
        } else if hovered {
            Rgba(20, 28, 34, 235)
        } else {
            Rgba(20, 28, 34, 150)
        };
        fill_circle(
            pixmap,
            pin_rect.center().0,
            pin_rect.center().1,
            pin_sz * 0.5,
            pin_fill,
        );
        stroke_circle(
            pixmap,
            pin_rect.center().0,
            pin_rect.center().1,
            pin_sz * 0.5 - 0.6,
            1.1,
            if pinned || pin_hovered {
                theme.accent_teal
            } else {
                theme.text_secondary.with_alpha(150)
            },
        );
        if pinned {
            draw_check_icon(
                pixmap,
                pin_rect.center().0,
                pin_rect.center().1,
                pin_sz * 0.72,
                theme.text_primary,
            );
        } else {
            draw_plus_icon(
                pixmap,
                pin_rect.center().0,
                pin_rect.center().1,
                pin_sz * 0.72,
                theme.text_primary,
            );
        }
        hits.push((pin_rect, HitTarget::ToggleAppPin(idx)));
    }

    // Bottom "Search anywhere" rounded pill
    let search_w = (drawer_bounds.w - 32.0 * scale).max(160.0);
    let search_h = 54.0 * scale;
    let search_rect = Rect::new(
        drawer_bounds.x + (drawer_bounds.w - search_w) * 0.5,
        drawer_bounds.y + drawer_bounds.h - search_h - 16.0 * scale,
        search_w,
        search_h,
    );
    let sr = search_h * 0.5;
    fill_rounded_rect(pixmap, search_rect, [sr; 4], theme.search_fill);
    stroke_rounded_rect(pixmap, search_rect, [sr; 4], 2.0 * scale, theme.search_border);
    draw_search_icon(
        pixmap,
        search_rect.x + 28.0 * scale,
        search_rect.center().1,
        22.0 * scale,
        theme.text_secondary,
    );
    text.draw_text(
        pixmap,
        "Search anywhere",
        search_rect.x + 48.0 * scale,
        search_rect.y + (search_h - 24.0 * scale) * 0.5,
        search_rect.w - 96.0 * scale,
        20.0 * scale,
        false,
        true,
        theme.text_primary,
    );
    hits.push((search_rect, HitTarget::SearchBar));
}

fn ellipsize(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
