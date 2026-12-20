//! Fixed-size (48x48) Cairo ring overlay for dock app buttons.
//! Renders idle, minimized (dashed gray), running/active (glowing cyan), and
//! split-screen (left/right 180-degree glowing cyan half-arc) rings with zero jitter.

use std::cell::Cell;
use std::f64::consts::PI;
use std::rc::Rc;

use gtk4::cairo::{Antialias, Context, LineCap};
use gtk4::prelude::*;
use gtk4::{Align, DrawingArea};

pub const RING_SLOT_SIZE: i32 = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockRingKind {
    #[default]
    Idle,
    Minimized,
    Running {
        active: bool,
    },
    Tiled {
        side: TileSide,
        active: bool,
    },
}

#[derive(Clone)]
pub struct DockRingOverlay {
    area: DrawingArea,
    kind: Rc<Cell<DockRingKind>>,
}

impl DockRingOverlay {
    pub fn new() -> Self {
        let kind = Rc::new(Cell::new(DockRingKind::Idle));
        let area = DrawingArea::builder()
            .content_width(RING_SLOT_SIZE)
            .content_height(RING_SLOT_SIZE)
            .halign(Align::Center)
            .valign(Align::Center)
            .can_target(false)
            .build();

        let kind_draw = Rc::clone(&kind);
        area.set_draw_func(move |_, cr, w, h| {
            draw_dock_ring(cr, w as f64, h as f64, kind_draw.get());
        });

        Self { area, kind }
    }

    pub fn widget(&self) -> &DrawingArea {
        &self.area
    }

    pub fn set_kind(&self, next: DockRingKind) {
        if self.kind.get() != next {
            self.kind.set(next);
            self.area.queue_draw();
        }
    }
}

fn draw_dock_ring(cr: &Context, width: f64, height: f64, kind: DockRingKind) {
    cr.set_antialias(Antialias::Best);
    let cx = width * 0.5;
    let cy = height * 0.5;
    // Sits cleanly around the 44x44 circular dock button (radius 21.5 -> 43px diameter)
    // leaving 2.5px margin inside the 48x48 overlay for the soft outer glow.
    let r = (width.min(height) * 0.5 - 2.6).max(4.0);

    cr.set_dash(&[], 0.0);
    cr.set_line_cap(LineCap::Round);

    match kind {
        DockRingKind::Idle => {
            cr.new_path();
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            cr.set_line_width(1.0);
            cr.set_source_rgba(0.216, 0.780, 0.788, 0.20);
            let _ = cr.stroke();
        }
        DockRingKind::Minimized => {
            cr.new_path();
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            cr.set_line_width(1.5);
            cr.set_dash(&[3.8, 3.4], 0.0);
            cr.set_source_rgba(0.580, 0.639, 0.722, 0.68);
            let _ = cr.stroke();
        }
        DockRingKind::Running { active } => {
            if active {
                // Soft outer cyan glow
                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(4.8);
                cr.set_source_rgba(0.216, 0.780, 0.788, 0.34);
                let _ = cr.stroke();

                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(2.0);
                cr.set_source_rgba(0.404, 0.910, 0.976, 0.98);
                let _ = cr.stroke();
            } else {
                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(3.6);
                cr.set_source_rgba(0.216, 0.780, 0.788, 0.16);
                let _ = cr.stroke();

                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(1.6);
                cr.set_source_rgba(0.216, 0.780, 0.788, 0.78);
                let _ = cr.stroke();
            }
        }
        DockRingKind::Tiled { side, active } => {
            // Subtle dim full track for the inactive half.
            cr.new_path();
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            cr.set_line_width(1.0);
            cr.set_source_rgba(0.216, 0.780, 0.788, 0.10);
            let _ = cr.stroke();

            // Left half: 6 o'clock (PI/2) clockwise to 12 o'clock (3*PI/2).
            // Right half: 12 o'clock (-PI/2) clockwise to 6 o'clock (PI/2).
            let pad = 0.08;
            let (a0, a1) = match side {
                TileSide::Left => (PI * 0.5 + pad, PI * 1.5 - pad),
                TileSide::Right => (-PI * 0.5 + pad, PI * 0.5 - pad),
            };

            let glow_w = if active { 5.2 } else { 4.0 };
            let glow_a = if active { 0.40 } else { 0.24 };
            cr.new_path();
            cr.arc(cx, cy, r, a0, a1);
            cr.set_line_width(glow_w);
            cr.set_source_rgba(0.216, 0.780, 0.788, glow_a);
            let _ = cr.stroke();

            cr.new_path();
            cr.arc(cx, cy, r, a0, a1);
            cr.set_line_width(if active { 2.2 } else { 1.8 });
            if active {
                cr.set_source_rgba(0.404, 0.910, 0.976, 0.98);
            } else {
                cr.set_source_rgba(0.216, 0.780, 0.788, 0.86);
            }
            let _ = cr.stroke();
        }
    }
}
