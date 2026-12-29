//! Fixed-size (48x48) Cairo ring overlay for dock app buttons.
//! Renders idle, minimized (dashed gray), running/active (glowing accent),
//! split-screen (180-degree half-arc), and corner-snapped (90-degree quarter-arc)
//! rings with zero layout jitter.

use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::cairo::{Antialias, Context, LineCap};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, DrawingArea};

pub const RING_SLOT_SIZE: i32 = 48;

/// 4-bit quadrant mask in clockwise order starting at 12 o'clock:
/// bit 0 = Top-Right (12..3), bit 1 = Bottom-Right (3..6),
/// bit 2 = Bottom-Left (6..9), bit 3 = Top-Left (9..12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TileMask(pub u8);

impl TileMask {
    pub const EMPTY: Self = Self(0);
    pub const TOP_RIGHT: Self = Self(1 << 0);
    pub const BOTTOM_RIGHT: Self = Self(1 << 1);
    pub const BOTTOM_LEFT: Self = Self(1 << 2);
    pub const TOP_LEFT: Self = Self(1 << 3);

    pub const RIGHT: Self = Self(Self::TOP_RIGHT.0 | Self::BOTTOM_RIGHT.0);
    pub const BOTTOM: Self = Self(Self::BOTTOM_RIGHT.0 | Self::BOTTOM_LEFT.0);
    pub const LEFT: Self = Self(Self::BOTTOM_LEFT.0 | Self::TOP_LEFT.0);
    pub const TOP: Self = Self(Self::TOP_LEFT.0 | Self::TOP_RIGHT.0);
    pub const ALL: Self = Self(0b1111);

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim() {
            "top-left" => Some(Self::TOP_LEFT),
            "top-right" => Some(Self::TOP_RIGHT),
            "bottom-left" => Some(Self::BOTTOM_LEFT),
            "bottom-right" => Some(Self::BOTTOM_RIGHT),
            "left" => Some(Self::LEFT),
            "right" => Some(Self::RIGHT),
            "top" => Some(Self::TOP),
            "bottom" => Some(Self::BOTTOM),
            _ => None,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self((self.0 | other.0) & Self::ALL.0)
    }

    pub fn is_empty(self) -> bool {
        (self.0 & Self::ALL.0) == 0
    }

    pub fn is_full(self) -> bool {
        (self.0 & Self::ALL.0) == Self::ALL.0
    }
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
        mask: TileMask,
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

    pub fn queue_redraw(&self) {
        self.area.queue_draw();
    }
}

/// Merge contiguous lit quadrants (0..4 clockwise from 12 o'clock) into `(start_rad, end_rad)` arcs.
fn merged_quadrant_arcs(mask: TileMask, pad: f64) -> Vec<(f64, f64)> {
    let bits = mask.0 & 0b1111;
    if bits == 0 {
        return Vec::new();
    }
    let has = |q: usize| -> bool { (bits & (1 << (q % 4))) != 0 };

    // Find a starting quadrant whose predecessor is unlit so wrapped runs (e.g. Top = Q3+Q0) merge cleanly.
    let mut start_q = 0usize;
    for q in 0..4 {
        if has(q) && !has((q + 3) % 4) {
            start_q = q;
            break;
        }
    }

    let mut arcs = Vec::new();
    let mut visited = 0usize;
    let mut q = start_q;
    while visited < 4 {
        if !has(q) {
            q = (q + 1) % 4;
            visited += 1;
            continue;
        }
        let run_start = q;
        let mut run_len = 0usize;
        while visited < 4 && has(q) {
            q = (q + 1) % 4;
            run_len += 1;
            visited += 1;
        }
        // Quadrant 0 starts at -PI/2 (12 o'clock), each quadrant spans PI/2 clockwise.
        let a0 = -PI * 0.5 + (run_start as f64) * (PI * 0.5) + pad;
        let a1 = -PI * 0.5 + ((run_start + run_len) as f64) * (PI * 0.5) - pad;
        if a1 > a0 {
            arcs.push((a0, a1));
        }
    }
    arcs
}

fn draw_dock_ring(cr: &Context, width: f64, height: f64, kind: DockRingKind) {
    let accent = eon_core::accent::current_accent();
    let (ar, ag, ab) = accent.rgb;
    let (br, bg, bb) = accent.bright_rgb;

    cr.set_antialias(Antialias::Best);
    let cx = width * 0.5;
    let cy = height * 0.5;
    let r = (width.min(height) * 0.5 - 2.6).max(4.0);

    cr.set_dash(&[], 0.0);
    cr.set_line_cap(LineCap::Round);

    match kind {
        DockRingKind::Idle => {
            // No border ring when closed/idle — rings appear ONLY for running/active desktop windows.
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
                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(4.8);
                cr.set_source_rgba(ar, ag, ab, 0.34);
                let _ = cr.stroke();

                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(2.0);
                cr.set_source_rgba(br, bg, bb, 0.98);
                let _ = cr.stroke();
            } else {
                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(3.6);
                cr.set_source_rgba(ar, ag, ab, 0.16);
                let _ = cr.stroke();

                cr.new_path();
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_line_width(1.6);
                cr.set_source_rgba(ar, ag, ab, 0.80);
                let _ = cr.stroke();
            }
        }
        DockRingKind::Tiled { mask, active } => {
            if mask.is_full() {
                draw_dock_ring(cr, width, height, DockRingKind::Running { active });
                return;
            }
            // Subtle dim full track for the unoccupied quarters.
            cr.new_path();
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            cr.set_line_width(1.0);
            cr.set_source_rgba(ar, ag, ab, 0.14);
            let _ = cr.stroke();

            let glow_w = if active { 5.2 } else { 4.0 };
            let glow_a = if active { 0.40 } else { 0.24 };
            let stroke_w = if active { 2.2 } else { 1.8 };

            for (a0, a1) in merged_quadrant_arcs(mask, 0.09) {
                cr.new_path();
                cr.arc(cx, cy, r, a0, a1);
                cr.set_line_width(glow_w);
                cr.set_source_rgba(ar, ag, ab, glow_a);
                let _ = cr.stroke();

                cr.new_path();
                cr.arc(cx, cy, r, a0, a1);
                cr.set_line_width(stroke_w);
                if active {
                    cr.set_source_rgba(br, bg, bb, 0.98);
                } else {
                    cr.set_source_rgba(ar, ag, ab, 0.86);
                }
                let _ = cr.stroke();
            }
        }
    }
}

/// Maps 1-based workspace index (1..=4 in the 2x2 grid) to its dock ring quadrant:
/// 1 = Top-Left, 2 = Top-Right, 3 = Bottom-Left, 4 = Bottom-Right.
pub fn workspace_quadrant(ws_index: u8) -> TileMask {
    match ws_index {
        1 => TileMask::TOP_LEFT,
        2 => TileMask::TOP_RIGHT,
        3 => TileMask::BOTTOM_LEFT,
        4 => TileMask::BOTTOM_RIGHT,
        _ => TileMask::EMPTY,
    }
}

/// Parses `$XDG_RUNTIME_DIR/eon-workspace.state`: `"<idx> <seq> [hold]\n"`.
/// The optional 3rd field (`1`/`true`) keeps the quadrant ring lit while Expo hovers.
pub fn parse_workspace_state(text: &str) -> Option<(u8, u64, bool)> {
    let mut parts = text.split_whitespace();
    let idx = parts.next()?.parse::<u8>().ok()?;
    let seq = parts.next()?.parse::<u64>().ok()?;
    let hold = match parts.next() {
        Some("1") | Some("true") => true,
        Some("0") | Some("false") | None => false,
        Some(_) => return None,
    };
    Some((idx, seq, hold))
}

const WS_RING_HOLD_MS: u128 = 2200;
const WS_RING_FADE_MS: u128 = 400;
const WS_RING_TOTAL_MS: u128 = WS_RING_HOLD_MS + WS_RING_FADE_MS;

/// Temporary (2.6s) 4-quadrant ring overlay on the Applications Menu button
/// highlighting whichever workspace in the 2x2 grid the user switched to.
#[derive(Clone)]
pub struct WorkspaceRingOverlay {
    area: DrawingArea,
    active_mask: Rc<Cell<TileMask>>,
    alpha: Rc<Cell<f64>>,
    shown_at: Rc<Cell<Option<Instant>>>,
    anim_source: Rc<RefCell<Option<glib::SourceId>>>,
}

impl WorkspaceRingOverlay {
    pub fn new() -> Self {
        let active_mask = Rc::new(Cell::new(TileMask::EMPTY));
        let alpha = Rc::new(Cell::new(0.0));
        let shown_at = Rc::new(Cell::new(None));
        let anim_source = Rc::new(RefCell::new(None));

        let area = DrawingArea::builder()
            .content_width(RING_SLOT_SIZE)
            .content_height(RING_SLOT_SIZE)
            .halign(Align::Center)
            .valign(Align::Center)
            .can_target(false)
            .build();

        let mask_draw = Rc::clone(&active_mask);
        let alpha_draw = Rc::clone(&alpha);
        area.set_draw_func(move |_, cr, w, h| {
            draw_workspace_ring(cr, w as f64, h as f64, mask_draw.get(), alpha_draw.get());
        });

        Self {
            area,
            active_mask,
            alpha,
            shown_at,
            anim_source,
        }
    }

    pub fn widget(&self) -> &DrawingArea {
        &self.area
    }

    pub fn hold_workspace(&self, ws_index: u8) {
        let mask = workspace_quadrant(ws_index);
        if mask.is_empty() {
            return;
        }
        if let Some(id) = self.anim_source.borrow_mut().take() {
            id.remove();
        }
        self.active_mask.set(mask);
        self.alpha.set(1.0);
        self.shown_at.set(None);
        self.area.queue_draw();
    }

    pub fn flash_workspace(&self, ws_index: u8) {
        let mask = workspace_quadrant(ws_index);
        if mask.is_empty() {
            return;
        }
        if let Some(id) = self.anim_source.borrow_mut().take() {
            id.remove();
        }
        self.active_mask.set(mask);
        self.alpha.set(1.0);
        self.shown_at.set(Some(Instant::now()));
        self.area.queue_draw();

        let alpha_c = Rc::clone(&self.alpha);
        let shown_c = Rc::clone(&self.shown_at);
        let src_c = Rc::clone(&self.anim_source);
        let area_c = self.area.clone();
        let id = glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some(start) = shown_c.get() else {
                src_c.borrow_mut().take();
                return glib::ControlFlow::Break;
            };
            let elapsed = start.elapsed().as_millis();
            if elapsed < WS_RING_HOLD_MS {
                return glib::ControlFlow::Continue;
            }
            if elapsed >= WS_RING_TOTAL_MS {
                alpha_c.set(0.0);
                shown_c.set(None);
                src_c.borrow_mut().take();
                area_c.queue_draw();
                return glib::ControlFlow::Break;
            }
            let t = ((elapsed - WS_RING_HOLD_MS) as f64 / WS_RING_FADE_MS as f64).clamp(0.0, 1.0);
            let inv = 1.0 - t;
            alpha_c.set(inv * inv * inv);
            area_c.queue_draw();
            glib::ControlFlow::Continue
        });
        *self.anim_source.borrow_mut() = Some(id);
    }
}

fn draw_workspace_ring(cr: &Context, width: f64, height: f64, mask: TileMask, alpha: f64) {
    if alpha <= 0.005 || mask.is_empty() {
        return;
    }
    let accent = eon_core::accent::current_accent();
    let (ar, ag, ab) = accent.rgb;
    let (br, bg, bb) = accent.bright_rgb;

    cr.set_antialias(Antialias::Best);
    let cx = width * 0.5;
    let cy = height * 0.5;
    let r = (width.min(height) * 0.5 - 2.6).max(4.0);
    let pad = 0.11;

    cr.set_dash(&[], 0.0);
    cr.set_line_cap(LineCap::Round);

    // Subtle 4-quadrant track showing the 2x2 workspace layout.
    cr.set_line_width(1.4);
    cr.set_source_rgba(ar, ag, ab, 0.22 * alpha);
    for q in 0..4 {
        let a0 = -PI * 0.5 + (q as f64) * (PI * 0.5) + pad;
        let a1 = -PI * 0.5 + ((q + 1) as f64) * (PI * 0.5) - pad;
        cr.new_path();
        cr.arc(cx, cy, r, a0, a1);
        let _ = cr.stroke();
    }

    // Glowing active workspace quadrant.
    for (a0, a1) in merged_quadrant_arcs(mask, pad) {
        cr.new_path();
        cr.arc(cx, cy, r, a0, a1);
        cr.set_line_width(5.4);
        cr.set_source_rgba(ar, ag, ab, 0.44 * alpha);
        let _ = cr.stroke();

        cr.new_path();
        cr.arc(cx, cy, r, a0, a1);
        cr.set_line_width(2.4);
        cr.set_source_rgba(br, bg, bb, 0.98 * alpha);
        let _ = cr.stroke();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_workspaces_to_2x2_quadrants() {
        assert_eq!(workspace_quadrant(1), TileMask::TOP_LEFT);
        assert_eq!(workspace_quadrant(2), TileMask::TOP_RIGHT);
        assert_eq!(workspace_quadrant(3), TileMask::BOTTOM_LEFT);
        assert_eq!(workspace_quadrant(4), TileMask::BOTTOM_RIGHT);
        assert_eq!(workspace_quadrant(0), TileMask::EMPTY);
        assert_eq!(workspace_quadrant(5), TileMask::EMPTY);
    }

    #[test]
    fn parses_workspace_state_lines() {
        assert_eq!(parse_workspace_state("1 0\n"), Some((1, 0, false)));
        assert_eq!(parse_workspace_state("2 7 1\n"), Some((2, 7, true)));
        assert_eq!(parse_workspace_state("4 8 0\n"), Some((4, 8, false)));
        assert_eq!(parse_workspace_state("3 9 true"), Some((3, 9, true)));
        assert_eq!(parse_workspace_state("2 1 invalid"), None);
        assert_eq!(parse_workspace_state("2"), None);
    }
}
