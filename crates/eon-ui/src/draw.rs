//! Low-level `tiny-skia` vector drawing primitives, icon paths, and pixel format
//! conversion for Wayland `wl_shm`.

use eon_theme::Rgba;
use std::f32::consts::PI;
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, Transform,
};

/// Axis-aligned rectangle in logical surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    #[inline]
    pub fn center(self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// Converts a `tiny_skia::Pixmap` (premultiplied RGBA) into Wayland `wl_shm`
/// premultiplied `Argb8888` (BGRA on little-endian x86_64/aarch64).
pub fn rgba_to_bgra_into(pixmap: &Pixmap, dst: &mut [u8]) {
    let src = pixmap.data();
    let len = src.len().min(dst.len());
    for (s, d) in src[..len].chunks_exact(4).zip(dst[..len].chunks_exact_mut(4)) {
        d[0] = s[2]; // B
        d[1] = s[1]; // G
        d[2] = s[0]; // R
        d[3] = s[3]; // A
    }
}

#[inline]
pub fn solid_paint(color: Rgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color.to_tiny_skia());
    paint.anti_alias = true;
    paint
}

/// Builds a rounded rectangle path with independent per-corner radii `[tl, tr, br, bl]`.
pub fn rounded_rect_path(rect: Rect, radii: [f32; 4]) -> Option<Path> {
    let max_r = (rect.w.min(rect.h) * 0.5).max(0.0);
    let [tl, tr, br, bl] = radii.map(|r| r.clamp(0.0, max_r));
    let x = rect.x;
    let y = rect.y;
    let r = rect.x + rect.w;
    let b = rect.y + rect.h;
    // Cubic Bezier circle approximation constant: 4/3 * (sqrt(2) - 1).
    const K: f32 = 0.552_284_8;

    let mut pb = PathBuilder::new();
    pb.move_to(x + tl, y);
    pb.line_to(r - tr, y);
    if tr > 0.0 {
        pb.cubic_to(r - tr * (1.0 - K), y, r, y + tr * (1.0 - K), r, y + tr);
    }
    pb.line_to(r, b - br);
    if br > 0.0 {
        pb.cubic_to(r, b - br * (1.0 - K), r - br * (1.0 - K), b, r - br, b);
    }
    pb.line_to(x + bl, b);
    if bl > 0.0 {
        pb.cubic_to(x + bl * (1.0 - K), b, x, b - bl * (1.0 - K), x, b - bl);
    }
    pb.line_to(x, y + tl);
    if tl > 0.0 {
        pb.cubic_to(x, y + tl * (1.0 - K), x + tl * (1.0 - K), y, x + tl, y);
    }
    pb.close();
    pb.finish()
}

pub fn fill_rounded_rect(pixmap: &mut Pixmap, rect: Rect, radii: [f32; 4], color: Rgba) {
    if rect.w <= 0.0 || rect.h <= 0.0 || color.3 == 0 {
        return;
    }
    if let Some(path) = rounded_rect_path(rect, radii) {
        let paint = solid_paint(color);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn stroke_rounded_rect(
    pixmap: &mut Pixmap,
    rect: Rect,
    radii: [f32; 4],
    width: f32,
    color: Rgba,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 || width <= 0.0 || color.3 == 0 {
        return;
    }
    let inset = width * 0.5;
    let inner = Rect::new(
        rect.x + inset,
        rect.y + inset,
        (rect.w - width).max(0.0),
        (rect.h - width).max(0.0),
    );
    let inner_radii = radii.map(|r| (r - inset).max(0.0));
    if let Some(path) = rounded_rect_path(inner, inner_radii) {
        let paint = solid_paint(color);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, radius: f32, color: Rgba) {
    if radius <= 0.0 || color.3 == 0 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        let paint = solid_paint(color);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn stroke_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    width: f32,
    color: Rgba,
) {
    if radius <= 0.0 || width <= 0.0 || color.3 == 0 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        let paint = solid_paint(color);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Strokes a circular arc from `start_deg` to `end_deg` (screen coordinates:
/// 0 deg = 3 o'clock, 90 deg = 6 o'clock, -90 deg = 12 o'clock).
pub fn stroke_arc(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    width: f32,
    color: Rgba,
) {
    if radius <= 0.0 || width <= 0.0 || color.3 == 0 || (end_deg - start_deg).abs() < 0.1 {
        return;
    }
    let span = (end_deg - start_deg).abs();
    let steps = ((span / 5.0).ceil() as usize).max(4);
    let start_rad = start_deg * PI / 180.0;
    let end_rad = end_deg * PI / 180.0;

    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let angle = start_rad + (end_rad - start_rad) * t;
        let px = cx + radius * angle.cos();
        let py = cy + radius * angle.sin();
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        let paint = solid_paint(color);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn stroke_line(
    pixmap: &mut Pixmap,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    width: f32,
    color: Rgba,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(path) = pb.finish() {
        let paint = solid_paint(color);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

// --- Crisp geometric vector icons (no external SVG files needed at runtime) ---

pub fn draw_wifi_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let base_y = cy + size * 0.28;
    let sw = (size * 0.11).max(1.4);
    fill_circle(pixmap, cx, base_y, sw * 0.85, color);
    stroke_arc(pixmap, cx, base_y, size * 0.30, -135.0, -45.0, sw, color);
    stroke_arc(pixmap, cx, base_y, size * 0.56, -135.0, -45.0, sw, color);
    stroke_arc(pixmap, cx, base_y, size * 0.82, -135.0, -45.0, sw, color);
}

pub fn draw_bluetooth_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.42;
    let sw = (size * 0.11).max(1.4);
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.45, cy - r * 0.42);
    pb.line_to(cx + r * 0.48, cy + r * 0.42);
    pb.line_to(cx, cy + r * 0.92);
    pb.line_to(cx, cy - r * 0.92);
    pb.line_to(cx + r * 0.48, cy - r * 0.42);
    pb.line_to(cx - r * 0.45, cy + r * 0.42);
    if let Some(path) = pb.finish() {
        let paint = solid_paint(color);
        let stroke = Stroke {
            width: sw,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn draw_dnd_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.36;
    let sw = (size * 0.12).max(1.5);
    stroke_arc(pixmap, cx, cy, r, -45.0, 235.0, sw, color);
    stroke_arc(
        pixmap,
        cx + r * 0.42,
        cy - r * 0.35,
        r * 0.62,
        75.0,
        215.0,
        sw * 0.85,
        color,
    );
}

pub fn draw_night_light_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.24;
    let sw = (size * 0.10).max(1.3);
    stroke_circle(pixmap, cx, cy, r, sw, color);
    for i in 0..8 {
        let a = (i as f32) * PI * 0.25;
        let inner = r + sw * 1.4;
        let outer = inner + size * 0.12;
        stroke_line(
            pixmap,
            cx + inner * a.cos(),
            cy + inner * a.sin(),
            cx + outer * a.cos(),
            cy + outer * a.sin(),
            sw * 0.9,
            color,
        );
    }
}

pub fn draw_perf_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.38;
    let sw = (size * 0.11).max(1.4);
    stroke_arc(pixmap, cx, cy + r * 0.15, r, 155.0, 385.0, sw, color);
    stroke_line(
        pixmap,
        cx,
        cy + r * 0.15,
        cx + r * 0.55,
        cy - r * 0.42,
        sw,
        color,
    );
    fill_circle(pixmap, cx, cy + r * 0.15, sw * 0.9, color);
}

pub fn draw_volume_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, muted: bool, color: Rgba) {
    let r = size * 0.36;
    let sw = (size * 0.10).max(1.4);
    let mut pb = PathBuilder::new();
    pb.move_to(cx - r * 0.72, cy - r * 0.32);
    pb.line_to(cx - r * 0.28, cy - r * 0.32);
    pb.line_to(cx + r * 0.15, cy - r * 0.72);
    pb.line_to(cx + r * 0.15, cy + r * 0.72);
    pb.line_to(cx - r * 0.28, cy + r * 0.32);
    pb.line_to(cx - r * 0.72, cy + r * 0.32);
    pb.close();
    if let Some(path) = pb.finish() {
        let paint = solid_paint(color);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    if muted {
        stroke_line(
            pixmap,
            cx + r * 0.35,
            cy - r * 0.32,
            cx + r * 0.85,
            cy + r * 0.32,
            sw,
            color,
        );
        stroke_line(
            pixmap,
            cx + r * 0.85,
            cy - r * 0.32,
            cx + r * 0.35,
            cy + r * 0.32,
            sw,
            color,
        );
    } else {
        stroke_arc(pixmap, cx + r * 0.12, cy, r * 0.48, -48.0, 48.0, sw, color);
        stroke_arc(pixmap, cx + r * 0.12, cy, r * 0.82, -52.0, 52.0, sw, color);
    }
}

pub fn draw_power_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.35;
    let sw = (size * 0.12).max(1.5);
    stroke_arc(pixmap, cx, cy + r * 0.05, r, -55.0, 235.0, sw, color);
    stroke_line(pixmap, cx, cy - r * 1.05, cx, cy - r * 0.05, sw, color);
}

pub fn draw_reboot_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.35;
    let sw = (size * 0.12).max(1.5);
    stroke_arc(pixmap, cx, cy, r, -30.0, 280.0, sw, color);
    let ax = cx + r * (-30.0_f32 * PI / 180.0).cos();
    let ay = cy + r * (-30.0_f32 * PI / 180.0).sin();
    stroke_line(pixmap, ax, ay, ax - r * 0.32, ay - r * 0.08, sw, color);
    stroke_line(pixmap, ax, ay, ax + r * 0.06, ay - r * 0.34, sw, color);
}

pub fn draw_battery_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, percent: u8, color: Rgba) {
    let w = size * 0.92;
    let h = size * 0.50;
    let body = Rect::new(cx - w * 0.5, cy - h * 0.5, w * 0.88, h);
    stroke_rounded_rect(pixmap, body, [2.5; 4], 1.6, color);
    let tip = Rect::new(body.x + body.w + 1.0, cy - h * 0.22, w * 0.09, h * 0.44);
    fill_rounded_rect(pixmap, tip, [1.0; 4], color);
    let fill_w = ((body.w - 4.0) * (percent as f32 / 100.0)).max(2.0);
    let inner = Rect::new(body.x + 2.0, body.y + 2.0, fill_w, (body.h - 4.0).max(1.0));
    fill_rounded_rect(pixmap, inner, [1.5; 4], color);
}

pub fn draw_search_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.28;
    let sw = (size * 0.11).max(1.6);
    stroke_circle(pixmap, cx - r * 0.25, cy - r * 0.25, r, sw, color);
    let start = r * 0.5;
    let end = r * 1.15;
    stroke_line(pixmap, cx + start * 0.5, cy + start * 0.5, cx + end, cy + end, sw, color);
}

/// Draws stylized geometric dock icons matching the 5 pinned favorites + launcher.
pub fn draw_dock_favorite_glyph(
    pixmap: &mut Pixmap,
    index: usize,
    cx: f32,
    cy: f32,
    radius: f32,
    white: Rgba,
) {
    match index {
        // 0: Browser globe/ring (Chrome-inspired multi-tone orb)
        0 => {
            fill_circle(pixmap, cx, cy, radius * 0.62, Rgba(66, 133, 244, 240));
            stroke_arc(pixmap, cx, cy, radius * 0.48, -155.0, -25.0, radius * 0.26, Rgba(234, 67, 53, 255));
            stroke_arc(pixmap, cx, cy, radius * 0.48, -20.0, 95.0, radius * 0.26, Rgba(251, 188, 5, 255));
            stroke_arc(pixmap, cx, cy, radius * 0.48, 100.0, 200.0, radius * 0.26, Rgba(52, 168, 83, 255));
            fill_circle(pixmap, cx, cy, radius * 0.26, white);
            fill_circle(pixmap, cx, cy, radius * 0.18, Rgba(66, 133, 244, 255));
        }
        // 1: Files folder
        1 => {
            let fw = radius * 1.18;
            let fh = radius * 0.84;
            let tab = Rect::new(cx - fw * 0.5, cy - fh * 0.5, fw * 0.46, fh * 0.34);
            fill_rounded_rect(pixmap, tab, [4.0; 4], Rgba(41, 152, 216, 255));
            let body = Rect::new(cx - fw * 0.5, cy - fh * 0.34, fw, fh * 0.84);
            fill_rounded_rect(pixmap, body, [5.0; 4], Rgba(68, 186, 242, 255));
            stroke_line(
                pixmap,
                cx - fw * 0.24,
                cy + fh * 0.06,
                cx + fw * 0.24,
                cy + fh * 0.06,
                2.2,
                white.with_alpha(200),
            );
        }
        // 2: Messages / chat bubbles
        2 => {
            let b1 = Rect::new(cx - radius * 0.55, cy - radius * 0.42, radius * 0.82, radius * 0.56);
            fill_rounded_rect(pixmap, b1, [6.0; 4], Rgba(74, 158, 224, 255));
            let b2 = Rect::new(cx - radius * 0.22, cy - radius * 0.08, radius * 0.78, radius * 0.54);
            fill_rounded_rect(pixmap, b2, [6.0; 4], Rgba(110, 202, 232, 245));
        }
        // 3: Terminal `>_`
        3 => {
            let box_r = Rect::new(cx - radius * 0.56, cy - radius * 0.44, radius * 1.12, radius * 0.88);
            fill_rounded_rect(pixmap, box_r, [6.0; 4], Rgba(34, 42, 48, 255));
            stroke_rounded_rect(pixmap, box_r, [6.0; 4], 1.6, Rgba(124, 198, 206, 230));
            let sw = 2.4;
            stroke_line(pixmap, cx - radius * 0.30, cy - radius * 0.16, cx - radius * 0.08, cy, sw, Rgba(77, 196, 99, 255));
            stroke_line(pixmap, cx - radius * 0.30, cy + radius * 0.16, cx - radius * 0.08, cy, sw, Rgba(77, 196, 99, 255));
            stroke_line(pixmap, cx + radius * 0.04, cy + radius * 0.18, cx + radius * 0.32, cy + radius * 0.18, sw, white);
        }
        // 4: Settings / Phone dialer green badge
        _ => {
            fill_circle(pixmap, cx, cy, radius * 0.56, Rgba(36, 178, 136, 255));
            stroke_circle(pixmap, cx, cy, radius * 0.26, 2.8, white);
            for i in 0..6 {
                let a = (i as f32) * PI / 3.0;
                fill_circle(
                    pixmap,
                    cx + radius * 0.34 * a.cos(),
                    cy + radius * 0.34 * a.sin(),
                    2.6,
                    white,
                );
            }
        }
    }
}

/// Draws the Eon/Ubuntu-inspired circular launcher emblem at the bottom of the dock.
pub fn draw_launcher_emblem(pixmap: &mut Pixmap, cx: f32, cy: f32, radius: f32, open: bool, accent: Rgba) {
    let ring_color = if open { accent } else { Rgba(235, 244, 245, 240) };
    let dot_color = if open { Rgba(255, 255, 255, 255) } else { accent };
    stroke_circle(pixmap, cx, cy, radius * 0.42, 3.2, ring_color);
    for i in 0..3 {
        let a = -PI * 0.5 + (i as f32) * (2.0 * PI / 3.0);
        let dx = cx + radius * 0.44 * a.cos();
        let dy = cy + radius * 0.44 * a.sin();
        fill_circle(pixmap, dx, dy, radius * 0.14, Rgba(10, 14, 16, 255));
        fill_circle(pixmap, dx, dy, radius * 0.10, dot_color);
    }
}

/// Renders a crisp Eon-10 dark teal wave desktop wallpaper without any text or clock.
pub fn render_desktop_wallpaper(width: u32, height: u32) -> Pixmap {
    let w = width.max(1);
    let h = height.max(1);
    let mut pixmap = Pixmap::new(w, h).expect("valid wallpaper dimensions");
    let fw = w as f32;
    let fh = h as f32;

    // 1. Deep nocturnal base gradient (#070A0F -> #0C131C).
    if let Some(bg) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(fw, fh),
        vec![
            GradientStop::new(0.0, Rgba(7, 10, 15, 255).to_tiny_skia()),
            GradientStop::new(0.55, Rgba(9, 15, 23, 255).to_tiny_skia()),
            GradientStop::new(1.0, Rgba(12, 19, 28, 255).to_tiny_skia()),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint::default();
        paint.shader = bg;
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, fw, fh) {
            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    // Helper for smooth cubic wave layers anchored along the bottom edge.
    let fill_wave = |pm: &mut Pixmap,
                     y_start: f32,
                     c1x: f32,
                     c1y: f32,
                     c2x: f32,
                     c2y: f32,
                     y_end: f32,
                     color: Rgba| {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, fh);
        pb.line_to(0.0, fh * y_start);
        pb.cubic_to(fw * c1x, fh * c1y, fw * c2x, fh * c2y, fw, fh * y_end);
        pb.line_to(fw, fh);
        pb.close();
        if let Some(path) = pb.finish() {
            let paint = solid_paint(color);
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    };

    // 2. Layered deep-teal wave volumes (#103842, #1F6B76) + soft #40AEB5 upper crest.
    fill_wave(&mut pixmap, 0.72, 0.28, 0.44, 0.64, 0.86, 0.48, Rgba(16, 56, 66, 175));
    fill_wave(&mut pixmap, 0.84, 0.34, 0.60, 0.68, 0.36, 0.66, Rgba(31, 107, 118, 125));
    fill_wave(&mut pixmap, 0.90, 0.24, 0.76, 0.60, 0.94, 0.78, Rgba(64, 174, 181, 48));

    // 3. Subtle luminous #40AEB5 horizon ribbon along the primary wave crest.
    let mut ribbon = PathBuilder::new();
    ribbon.move_to(0.0, fh * 0.72);
    ribbon.cubic_to(fw * 0.28, fh * 0.44, fw * 0.64, fh * 0.86, fw, fh * 0.48);
    if let Some(path) = ribbon.finish() {
        let stroke = Stroke {
            width: (fh * 0.004).clamp(1.5, 4.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let paint = solid_paint(Rgba(64, 174, 181, 140));
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    pixmap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_non_empty_desktop_wallpaper() {
        let pm = render_desktop_wallpaper(320, 180);
        assert_eq!(pm.width(), 320);
        assert_eq!(pm.height(), 180);
        assert!(pm.data().iter().any(|&b| b != 0));
    }
}
