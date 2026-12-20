//! Port of Eon OS 3-zone telemetry ring (from EONos/applets/eon-applet-hub/src/ring.rs)
//! rendered onto a GTK4 Cairo DrawingArea with smooth solid <-> segmented morphing
//! AND smooth 46px telemetry ring <-> 34px Power button transformation.

use std::cell::RefCell;
use std::f64::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::cairo::{self, Context, FillRule, LineCap};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, DrawingArea, EventControllerMotion, GestureClick, Label, Orientation, Overlay};

use eon_core::telemetry::TelemetrySnapshot;

const INDICATOR_REVEAL_SECS: u64 = 7;
const MORPH_OPEN_MS: f64 = 380.0;
const MORPH_CLOSE_MS: f64 = 480.0;
const POWER_MORPH_MS: f64 = 240.0;
const POWER_BTN_DIAMETER: f64 = 34.0;

#[derive(Clone, Copy)]
struct Rgba {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

impl Rgba {
    const fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f64 / 255.0,
            g: g as f64 / 255.0,
            b: b as f64 / 255.0,
            a: 1.0,
        }
    }

    const fn rgba(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self { r, g, b, a }
    }

    fn lerp(self, other: Self, t: f64) -> Self {
        let f = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * f,
            g: self.g + (other.g - self.g) * f,
            b: self.b + (other.b - self.b) * f,
            a: self.a + (other.a - self.a) * f,
        }
    }

    fn apply(self, cr: &Context) {
        cr.set_source_rgba(self.r, self.g, self.b, self.a);
    }
}

#[derive(Clone, Copy)]
struct MorphAnim {
    from: f64,
    to: f64,
    started_at: Instant,
    duration: Duration,
}

struct RingInner {
    snapshot: TelemetrySnapshot,
    morph: f64,
    anim: Option<MorphAnim>,
    power_mode: bool,
    power_morph: f64,
    power_anim: Option<MorphAnim>,
    hovered: bool,
    reveal_token: u64,
    tick_active: bool,
}

#[derive(Clone)]
pub struct TelemetryRingWidget {
    root: Overlay,
    area: DrawingArea,
    center_box: gtk4::Box,
    time_label: Label,
    layout_label: Label,
    state: Rc<RefCell<RingInner>>,
    on_click: Rc<RefCell<Option<Box<dyn Fn()>>>>,
    on_power_click: Rc<RefCell<Option<Box<dyn Fn()>>>>,
}

impl TelemetryRingWidget {
    pub fn new(size: i32) -> Self {
        let initial = TelemetrySnapshot::collect();
        let state = Rc::new(RefCell::new(RingInner {
            snapshot: initial.clone(),
            morph: 0.0,
            anim: None,
            power_mode: false,
            power_morph: 0.0,
            power_anim: None,
            hovered: false,
            reveal_token: 0,
            tick_active: false,
        }));

        let area = DrawingArea::builder()
            .content_width(size)
            .content_height(size)
            .build();

        let state_draw = Rc::clone(&state);
        area.set_draw_func(move |_area, cr, width, height| {
            let st = state_draw.borrow();
            draw_ring(
                cr,
                width as f64,
                height as f64,
                &st.snapshot,
                st.morph,
                st.power_morph,
                st.hovered,
            );
        });

        let time_label = Label::new(Some(&initial.time_str));
        time_label.add_css_class("eon-ring-time");
        time_label.set_halign(Align::Center);

        let layout_label = Label::new(Some(&initial.layout));
        layout_label.add_css_class("eon-ring-layout");
        layout_label.set_halign(Align::Center);

        let center_box = gtk4::Box::new(Orientation::Vertical, 0);
        center_box.set_valign(Align::Center);
        center_box.set_halign(Align::Center);
        center_box.set_can_target(false);
        center_box.append(&time_label);
        center_box.append(&layout_label);

        let root = Overlay::new();
        root.set_size_request(size, size);
        root.set_halign(Align::Center);
        root.set_valign(Align::Center);
        root.add_css_class("eon-ring");
        root.set_tooltip_text(Some(&initial.tooltip()));
        root.set_child(Some(&area));
        root.add_overlay(&center_box);

        let widget = Self {
            root,
            area,
            center_box,
            time_label,
            layout_label,
            state,
            on_click: Rc::new(RefCell::new(None)),
            on_power_click: Rc::new(RefCell::new(None)),
        };

        // Hover reveals 3-zone telemetry (in ring mode) or highlights crimson (in power mode).
        let motion = EventControllerMotion::new();
        let w_enter = widget.clone();
        motion.connect_enter(move |_, _, _| {
            let in_power = {
                let mut st = w_enter.state.borrow_mut();
                st.hovered = true;
                st.power_mode
            };
            if in_power {
                w_enter.area.queue_draw();
            } else {
                w_enter.trigger_reveal();
            }
        });
        let w_leave = widget.clone();
        motion.connect_leave(move |_| {
            w_leave.state.borrow_mut().hovered = false;
            w_leave.area.queue_draw();
        });
        widget.root.add_controller(motion);

        // Click toggles Control Center (in ring mode) or triggers Power Off (in power mode).
        let click = GestureClick::new();
        let w_click = widget.clone();
        click.connect_released(move |_, _, _, _| {
            let in_power = w_click.state.borrow().power_mode;
            if in_power {
                if let Some(cb) = w_click.on_power_click.borrow().as_ref() {
                    cb();
                }
            } else if let Some(cb) = w_click.on_click.borrow().as_ref() {
                cb();
            } else {
                w_click.trigger_reveal();
            }
        });
        widget.root.add_controller(click);

        widget
    }

    pub fn set_on_click<F: Fn() + 'static>(&self, cb: F) {
        *self.on_click.borrow_mut() = Some(Box::new(cb));
    }

    pub fn set_on_power_click<F: Fn() + 'static>(&self, cb: F) {
        *self.on_power_click.borrow_mut() = Some(Box::new(cb));
    }

    pub fn widget(&self) -> &Overlay {
        &self.root
    }

    pub fn set_power_mode(&self, active: bool) {
        let now = Instant::now();
        let tooltip = {
            let mut st = self.state.borrow_mut();
            st.power_mode = active;
            let target = if active { 1.0 } else { 0.0 };
            let dist = (target - st.power_morph).abs();
            if dist > 0.001 {
                let dur_ms = (POWER_MORPH_MS * dist).max(80.0).round() as u64;
                let from = st.power_morph;
                st.power_anim = Some(MorphAnim {
                    from,
                    to: target,
                    started_at: now,
                    duration: Duration::from_millis(dur_ms),
                });
            }
            if active && st.morph > 0.001 {
                // Smoothly fuse telemetry arcs back into a solid ring as it shrinks to Power.
                let from = st.morph;
                st.anim = Some(MorphAnim {
                    from,
                    to: 0.0,
                    started_at: now,
                    duration: Duration::from_millis(180),
                });
            }
            if active {
                "Power Off".to_string()
            } else {
                st.snapshot.tooltip()
            }
        };
        self.root.set_tooltip_text(Some(&tooltip));
        self.ensure_anim_tick();
    }

    pub fn update_snapshot(&self, snapshot: TelemetrySnapshot) {
        self.time_label.set_text(&snapshot.time_str);
        self.layout_label.set_text(&snapshot.layout);
        let in_power = self.state.borrow().power_mode;
        if !in_power {
            self.root.set_tooltip_text(Some(&snapshot.tooltip()));
        }
        self.state.borrow_mut().snapshot = snapshot;
        self.area.queue_draw();
    }

    pub fn trigger_reveal(&self) {
        if self.state.borrow().power_mode {
            return;
        }
        self.start_morph(1.0);
        let token = {
            let mut st = self.state.borrow_mut();
            st.reveal_token = st.reveal_token.wrapping_add(1);
            st.reveal_token
        };
        let w = self.clone();
        glib::timeout_add_seconds_local_once(INDICATOR_REVEAL_SECS as u32, move || {
            let st = w.state.borrow();
            if st.reveal_token == token && !st.power_mode {
                drop(st);
                w.start_morph(0.0);
            }
        });
    }

    fn start_morph(&self, target: f64) {
        let now = Instant::now();
        let clamped = target.clamp(0.0, 1.0);
        {
            let mut st = self.state.borrow_mut();
            if let Some(anim) = st.anim
                && (anim.to - clamped).abs() < 0.001
            {
                return;
            }
            let dist = (clamped - st.morph).abs();
            if st.anim.is_none() && dist < 0.001 {
                return;
            }
            let base_ms = if clamped > st.morph {
                MORPH_OPEN_MS
            } else {
                MORPH_CLOSE_MS
            };
            let dur_ms = (base_ms * dist).max(80.0).round() as u64;
            let from = st.morph;
            st.anim = Some(MorphAnim {
                from,
                to: clamped,
                started_at: now,
                duration: Duration::from_millis(dur_ms),
            });
        }
        self.ensure_anim_tick();
    }

    fn ensure_anim_tick(&self) {
        let need_tick = {
            let mut st = self.state.borrow_mut();
            if st.tick_active {
                false
            } else if st.anim.is_some() || st.power_anim.is_some() {
                st.tick_active = true;
                true
            } else {
                false
            }
        };

        if need_tick {
            let w = self.clone();
            glib::timeout_add_local(Duration::from_millis(16), move || {
                let now = Instant::now();
                let (done, text_alpha) = {
                    let mut st = w.state.borrow_mut();
                    if let Some(anim) = st.anim {
                        let total = anim.duration.as_secs_f64().max(0.001);
                        let raw = (now.saturating_duration_since(anim.started_at).as_secs_f64()
                            / total)
                            .clamp(0.0, 1.0);
                        st.morph = anim.from + (anim.to - anim.from) * ease_in_out_cubic(raw);
                        if raw >= 1.0 {
                            st.morph = anim.to;
                            st.anim = None;
                        }
                    }
                    if let Some(anim) = st.power_anim {
                        let total = anim.duration.as_secs_f64().max(0.001);
                        let raw = (now.saturating_duration_since(anim.started_at).as_secs_f64()
                            / total)
                            .clamp(0.0, 1.0);
                        st.power_morph =
                            anim.from + (anim.to - anim.from) * ease_in_out_cubic(raw);
                        if raw >= 1.0 {
                            st.power_morph = anim.to;
                            st.power_anim = None;
                        }
                    }
                    let done = st.anim.is_none() && st.power_anim.is_none();
                    if done {
                        st.tick_active = false;
                    }
                    let text_alpha = (1.0 - st.power_morph * 1.6).clamp(0.0, 1.0);
                    (done, text_alpha)
                };
                w.center_box.set_opacity(text_alpha);
                w.area.queue_draw();
                if done {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    }
}

fn ease_in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn polar(cx: f64, cy: f64, r: f64, ang: f64) -> (f64, f64) {
    let (s, c) = ang.sin_cos();
    (cx + r * c, cy + r * s)
}

fn visual_to_centerline(v0: f64, v1: f64, cap_rad: f64) -> (f64, f64) {
    let mid = (v0 + v1) * 0.5;
    ((v0 + cap_rad).min(mid), (v1 - cap_rad).max(mid))
}

fn split_visual_segments<const N: usize>(
    zone_v0: f64,
    zone_v1: f64,
    visual_gap: f64,
    cap_rad: f64,
) -> [(f64, f64); N] {
    let step = (zone_v1 - zone_v0) / (N.max(1) as f64);
    std::array::from_fn(|idx| {
        let v0 = zone_v0 + (idx as f64) * step + visual_gap * 0.5;
        let v1 = zone_v0 + ((idx + 1) as f64) * step - visual_gap * 0.5;
        visual_to_centerline(v0, v1, cap_rad)
    })
}

fn draw_ring(
    cr: &Context,
    width: f64,
    height: f64,
    snapshot: &TelemetrySnapshot,
    morph: f64,
    power_morph: f64,
    hovered: bool,
) {
    cr.set_antialias(cairo::Antialias::Best);
    let side = width.min(height);
    let cx = width * 0.5;
    let cy = height * 0.5;
    let p = power_morph.clamp(0.0, 1.0);

    // Smoothly shrink from the 46px telemetry ring down to the 34px Power button (matches Reboot/Lock).
    let ring_stroke_w = (side * 0.072).clamp(2.4, 3.4);
    let power_stroke_w = 1.6;
    let stroke_w = lerp(ring_stroke_w, power_stroke_w, p);

    let ring_radius = (side * 0.5 - ring_stroke_w * 0.5 - 1.5).max(5.0);
    let power_radius = (POWER_BTN_DIAMETER * 0.5 - power_stroke_w * 0.5).max(5.0);
    let radius = lerp(ring_radius, power_radius, p);

    let t = (morph * (1.0 - p)).clamp(0.0, 1.0);
    let accent = if p > 0.5 && hovered {
        Rgba::rgb8(0xF8, 0x71, 0x71)
    } else {
        Rgba::rgb8(0x37, 0xC7, 0xC9)
    };

    // Fade in circular Power button fill as it transforms.
    if p > 0.01 {
        let bg = if hovered {
            Rgba::rgba(0.86, 0.15, 0.15, 0.36 * p)
        } else {
            Rgba::rgba(0.17, 0.20, 0.22, 0.88 * p)
        };
        cr.new_path();
        cr.arc(cx, cy, radius, 0.0, 2.0 * PI);
        bg.apply(cr);
        let _ = cr.fill();
    }

    if t <= 0.001 {
        fill_solid_ring(cr, cx, cy, radius, stroke_w, accent);
    } else {
        let cap_roundness = t;
        let cap_rad = ((stroke_w * 0.5) * cap_roundness) / radius;
        let zone_visual_gap = 0.16 * t;
        let seg_visual_gap = 0.10 * t;
        let ghost = Rgba::rgba(0.24, 0.30, 0.34, 0.55);

        // 1. Left 180 deg: Battery (6 o'clock PI/2 clockwise to 12 o'clock 3*PI/2).
        let (bat_c0, bat_c1) = visual_to_centerline(
            PI * 0.5 + zone_visual_gap * 0.5,
            PI * 1.5 - zone_visual_gap * 0.5,
            cap_rad,
        );
        let bat_span = (bat_c1 - bat_c0).max(0.05);
        let (bat_frac, bat_color) = match snapshot.battery_pct {
            Some(pct) => {
                let f = (f64::from(pct) / 100.0).clamp(0.0, 1.0);
                let col = if pct <= 15 && !snapshot.battery_charging {
                    Rgba::rgb8(0xFF, 0x45, 0x3A)
                } else if pct <= 30 && !snapshot.battery_charging {
                    Rgba::rgb8(0xFF, 0xB3, 0x40)
                } else {
                    Rgba::rgb8(0x4C, 0xD9, 0x64)
                };
                (f, col)
            }
            None => (1.0, Rgba::rgb8(0x4C, 0xD9, 0x64)),
        };

        let vis_bat_frac = lerp(1.0, bat_frac, t);
        let track_col = accent.lerp(ghost, t);
        let active_col = accent.lerp(bat_color, t);
        let track_w = lerp(stroke_w, stroke_w * 0.72, t);

        if vis_bat_frac < 0.995 {
            fill_rounded_arc(
                cr,
                cx,
                cy,
                radius,
                bat_c0,
                bat_c1,
                track_w,
                cap_roundness,
                track_col,
            );
        }
        if vis_bat_frac > 0.0 {
            fill_rounded_arc(
                cr,
                cx,
                cy,
                radius,
                bat_c0,
                bat_c0 + bat_span * vis_bat_frac,
                stroke_w,
                cap_roundness,
                active_col,
            );
        }

        // 2. Top-right 90 deg (-PI/2 .. 0): 4 Internet strength segments.
        let net_segs = split_visual_segments::<4>(
            -PI * 0.5 + zone_visual_gap * 0.5,
            -zone_visual_gap * 0.5,
            seg_visual_gap,
            cap_rad,
        );
        let lit_bars = snapshot.net_bars();
        for (idx, (c0, c1)) in net_segs.into_iter().enumerate() {
            let target_col = if (idx as u8) < lit_bars { accent } else { ghost };
            fill_rounded_arc(
                cr,
                cx,
                cy,
                radius,
                c0,
                c1,
                stroke_w,
                cap_roundness,
                accent.lerp(target_col, t),
            );
        }

        // 3. Bottom-right 90 deg (0 .. PI/2): 3 Device/Privacy segments (BT, Camera, Mic).
        let dev_segs = split_visual_segments::<3>(
            zone_visual_gap * 0.5,
            PI * 0.5 - zone_visual_gap * 0.5,
            seg_visual_gap,
            cap_rad,
        );
        let olive_active = Rgba::rgb8(0xC2, 0xB8, 0x42);
        let olive_standby = Rgba::rgb8(0x7D, 0x82, 0x35);
        let dev_states = [
            if snapshot.bt_connected {
                Some(olive_active)
            } else if snapshot.bt_enabled {
                Some(olive_standby)
            } else {
                None
            },
            snapshot.cam_active.then_some(olive_active),
            snapshot.mic_active.then_some(olive_active),
        ];

        for ((c0, c1), dev_col) in dev_segs.into_iter().zip(dev_states) {
            fill_rounded_arc(
                cr,
                cx,
                cy,
                radius,
                c0,
                c1,
                stroke_w,
                cap_roundness,
                accent.lerp(dev_col.unwrap_or(ghost), t),
            );
        }
    }

    // Fade & scale in crisp vector Power icon inside the morphed 34px circle.
    let icon_alpha = ((p - 0.25) / 0.75).clamp(0.0, 1.0);
    if icon_alpha > 0.01 {
        let scale = 0.65 + 0.35 * icon_alpha;
        let icon_r = 6.2 * scale;
        cr.save().ok();
        cr.set_line_cap(LineCap::Round);
        cr.set_line_width(1.7 * scale);
        cr.set_source_rgba(1.0, 1.0, 1.0, icon_alpha);

        // Open circle arc (gap at 12 o'clock: -55 deg clockwise to 235 deg)
        let gap = 0.68;
        cr.new_path();
        cr.arc(cx, cy + 0.6 * scale, icon_r, -PI * 0.5 + gap, 1.5 * PI - gap);
        let _ = cr.stroke();

        // Top vertical power stem
        cr.new_path();
        cr.move_to(cx, cy - icon_r - 1.2 * scale);
        cr.line_to(cx, cy + 0.2 * scale);
        let _ = cr.stroke();
        cr.restore().ok();
    }
}

fn fill_solid_ring(cr: &Context, cx: f64, cy: f64, radius: f64, width: f64, color: Rgba) {
    let r_out = radius + width * 0.5;
    let r_in = (radius - width * 0.5).max(1.0);
    cr.save().ok();
    cr.set_fill_rule(FillRule::EvenOdd);
    cr.new_path();
    cr.arc(cx, cy, r_out, 0.0, 2.0 * PI);
    cr.close_path();
    cr.new_sub_path();
    cr.arc(cx, cy, r_in, 0.0, 2.0 * PI);
    cr.close_path();
    color.apply(cr);
    let _ = cr.fill();
    cr.restore().ok();
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_arc(
    cr: &Context,
    cx: f64,
    cy: f64,
    radius: f64,
    start_rad: f64,
    end_rad: f64,
    width: f64,
    cap_roundness: f64,
    color: Rgba,
) {
    let half_w = width * 0.5;
    let cap_extent = half_w * cap_roundness.clamp(0.0, 1.0);
    let span = end_rad - start_rad;

    if span <= 0.005 {
        let (dx, dy) = polar(cx, cy, radius, start_rad);
        cr.new_path();
        cr.arc(dx, dy, cap_extent.max(1.0), 0.0, 2.0 * PI);
        color.apply(cr);
        let _ = cr.fill();
        return;
    }

    let r_out = radius + half_w;
    let r_in = (radius - half_w).max(0.5);
    const CAP_STEPS: usize = 8;

    let (end_cx, end_cy) = polar(cx, cy, radius, end_rad);
    let (start_cx, start_cy) = polar(cx, cy, radius, start_rad);
    let (end_sin, end_cos) = end_rad.sin_cos();
    let (start_sin, start_cos) = start_rad.sin_cos();

    cr.new_path();
    cr.arc(cx, cy, r_out, start_rad, end_rad);
    if cap_extent <= 0.01 {
        let (ix, iy) = polar(cx, cy, r_in, end_rad);
        cr.line_to(ix, iy);
    } else {
        for i in 1..=CAP_STEPS {
            let theta = PI * (i as f64 / CAP_STEPS as f64);
            let (st, ct) = theta.sin_cos();
            let x = end_cx + end_cos * (half_w * ct) - end_sin * (cap_extent * st);
            let y = end_cy + end_sin * (half_w * ct) + end_cos * (cap_extent * st);
            cr.line_to(x, y);
        }
    }
    cr.arc_negative(cx, cy, r_in, end_rad, start_rad);
    if cap_extent > 0.01 {
        for i in 1..CAP_STEPS {
            let theta = PI * (i as f64 / CAP_STEPS as f64);
            let (st, ct) = theta.sin_cos();
            let x = start_cx - start_cos * (half_w * ct) + start_sin * (cap_extent * st);
            let y = start_cy - start_sin * (half_w * ct) - start_cos * (cap_extent * st);
            cr.line_to(x, y);
        }
    }
    cr.close_path();
    color.apply(cr);
    let _ = cr.fill();
}
