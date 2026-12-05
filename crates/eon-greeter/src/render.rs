//! Ultra-minimal Eon-Shell welcome-circle greeter renderer (`tiny-skia` + `cosmic-text`).

use eon_services::SystemSnapshot;
use eon_theme::{Rgba, Theme};
use eon_ui::draw::{
    draw_dnd_icon, draw_power_icon, draw_reboot_icon, fill_circle, fill_rounded_rect, stroke_arc,
    stroke_circle, stroke_line, stroke_rounded_rect, Rect,
};
use eon_ui::text::TextEngine;
use std::path::Path;
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint,
    PathBuilder, Pixmap, PixmapPaint, Point, SpreadMode, Stroke, Transform,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GreeterHit {
    Avatar,
    PasswordField,
    Submit,
    TogglePowerMenu,
    SleepAction,
    RebootAction,
    PowerAction,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GreeterAction {
    Submit,
    PowerMenuToggled,
    Sleep,
    Reboot,
    PowerOff,
    PowerPrompted,
    SessionChanged(&'static str),
}

pub struct GreeterState {
    pub username: String,
    pub password: String,
    pub sessions: Vec<(&'static str, &'static str)>,
    pub session_idx: usize,
    pub status_message: Option<(String, bool)>,
    pub power_menu_open: bool,
    pub power_confirm_armed: bool,
    pub hovered: Option<GreeterHit>,
    pub snapshot: SystemSnapshot,
    pub dirty: bool,
}

fn first_human_user_from_passwd(contents: &str) -> Option<String> {
    for line in contents.lines() {
        let mut fields = line.split(':');
        let Some(name) = fields.next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let _pw = fields.next();
        let Some(uid) = fields.next().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let _gid = fields.next();
        let _gecos = fields.next();
        let _home = fields.next();
        let shell = fields.next().unwrap_or("");
        if (1000..60000).contains(&uid)
            && !shell.ends_with("/nologin")
            && !shell.ends_with("/false")
        {
            return Some(name.to_string());
        }
    }
    None
}

fn detect_login_username() -> String {
    if let Ok(u) = std::env::var("EON_GREETER_USER") {
        let trimmed = u.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(u) = std::env::var("USER") {
        let trimmed = u.trim();
        if !trimmed.is_empty() && !matches!(trimmed, "greeter" | "_greetd" | "root" | "nobody") {
            return trimmed.to_string();
        }
    }
    if let Ok(passwd) = std::fs::read_to_string("/etc/passwd") {
        if let Some(user) = first_human_user_from_passwd(&passwd) {
            return user;
        }
    }
    "andrii".to_string()
}

impl GreeterState {
    pub fn new(snapshot: SystemSnapshot) -> Self {
        let username = detect_login_username();
        Self {
            username,
            password: String::new(),
            sessions: vec![
                ("Eon-Shell (Wayland)", "eon-session"),
                ("Eon-Shell (Labwc)", "eon-session --compositor labwc"),
                ("Eon-Shell (Niri)", "eon-session --compositor niri"),
            ],
            session_idx: 0,
            status_message: None,
            power_menu_open: false,
            power_confirm_armed: false,
            hovered: None,
            snapshot,
            dirty: true,
        }
    }

    pub fn active_session(&self) -> (&'static str, &'static str) {
        self.sessions[self.session_idx % self.sessions.len()]
    }

    pub fn apply_demo_typing(&mut self) {
        self.password = "eon-demo".to_string();
        self.dirty = true;
    }
}

pub struct GreeterRenderer {
    pub theme: Theme,
    text: TextEngine,
    wallpaper: Option<Pixmap>,
    hit_regions: Vec<(Rect, GreeterHit)>,
}

impl GreeterRenderer {
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            text: TextEngine::new(),
            wallpaper: None,
            hit_regions: Vec::with_capacity(12),
        }
    }

    pub fn load_wallpaper_png(&mut self, path: &Path) -> Result<(), String> {
        let pm = Pixmap::load_png(path)
            .map_err(|e| format!("failed to load PNG wallpaper '{}': {e}", path.display()))?;
        self.wallpaper = Some(pm);
        Ok(())
    }

    pub fn render(&mut self, state: &GreeterState, width: u32, height: u32) -> Pixmap {
        let w = width.max(320);
        let h = height.max(320);
        let mut pixmap = Pixmap::new(w, h).expect("valid greeter pixmap dimensions");
        self.hit_regions.clear();

        let fw = w as f32;
        let fh = h as f32;
        let scale = Theme::scale_for_height(h);

        // 1. Full-bleed wallpaper (user PNG override or procedural EON 10 dark wave)
        if let Some(wp) = self.wallpaper.as_ref() {
            draw_cover_pixmap(&mut pixmap, wp, fw, fh);
        } else {
            draw_eon_wave_wallpaper(&mut pixmap, fw, fh);
        }

        // 2. Center Translucent Frosted Glass Welcome Circle (HH:MM + DD.MM.YYYY)
        let circle_d = 314.0 * scale;
        let circle_r = circle_d * 0.5;
        let cx = fw * 0.5;
        let cy = fh * 0.38;

        if let Some(circle_path) = PathBuilder::from_circle(cx, cy, circle_r) {
            if let Some(shader) = LinearGradient::new(
                Point::from_xy(cx - circle_r, cy - circle_r),
                Point::from_xy(cx + circle_r, cy + circle_r),
                vec![
                    GradientStop::new(0.0, Rgba(56, 126, 138, 92).to_tiny_skia()),
                    GradientStop::new(0.55, Rgba(22, 58, 70, 120).to_tiny_skia()),
                    GradientStop::new(1.0, Rgba(10, 26, 34, 140).to_tiny_skia()),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let paint = Paint {
                    shader,
                    anti_alias: true,
                    ..Default::default()
                };
                pixmap.fill_path(&circle_path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        stroke_circle(
            &mut pixmap,
            cx,
            cy,
            circle_r - 0.6,
            1.2,
            Rgba(210, 240, 246, 68),
        );

        let time_sz = 74.0 * scale;
        let date_sz = 26.0 * scale;
        let text_w = circle_d - 28.0 * scale;
        let text_x = cx - text_w * 0.5;
        self.text.draw_text(
            &mut pixmap,
            &state.snapshot.time_hhmm,
            text_x,
            cy - 62.0 * scale,
            text_w,
            time_sz,
            true,
            true,
            self.theme.text_primary,
        );
        self.text.draw_text(
            &mut pixmap,
            &state.snapshot.date_dmy,
            text_x,
            cy + 26.0 * scale,
            text_w,
            date_sz,
            false,
            true,
            self.theme.text_primary.with_alpha(235),
        );

        // 3. Compact 3-part inline login row: [Avatar] [Password Pill] [Submit Button]
        let elem_h = 44.0 * scale;
        let gap = 14.0 * scale;
        let pass_w = (296.0 * scale).min((fw - 160.0 * scale).max(160.0));
        let total_w = elem_h + gap + pass_w + gap + elem_h;
        let row_x = (fw - total_w) * 0.5;
        let row_cy = fh * 0.665;
        let row_y = row_cy - elem_h * 0.5;

        // 3a. Circular User Avatar (click cycles session)
        let avatar_rect = Rect::new(row_x, row_y, elem_h, elem_h);
        let (acx, acy) = avatar_rect.center();
        let ar = elem_h * 0.5;
        let avatar_hover = state.hovered == Some(GreeterHit::Avatar);
        fill_circle(&mut pixmap, acx, acy, ar, Rgba(28, 46, 54, 236));
        // Subtle warm portrait accent inside avatar circle
        fill_circle(
            &mut pixmap,
            acx,
            acy - ar * 0.16,
            ar * 0.30,
            Rgba(218, 228, 232, 235),
        );
        stroke_arc(
            &mut pixmap,
            acx,
            acy + ar * 0.70,
            ar * 0.48,
            205.0,
            335.0,
            3.8 * scale,
            Rgba(195, 224, 230, 235),
        );
        stroke_circle(
            &mut pixmap,
            acx,
            acy,
            ar - 0.8 * scale,
            1.5 * scale,
            if avatar_hover {
                self.theme.accent_teal
            } else {
                Rgba(220, 242, 245, 170)
            },
        );
        self.hit_regions.push((avatar_rect, GreeterHit::Avatar));

        // 3b. Frosted Neutral-Grey Password Pill (completely clean when empty)
        let pass_rect = Rect::new(row_x + elem_h + gap, row_y, pass_w, elem_h);
        let pass_r = elem_h * 0.5;
        let has_err = matches!(state.status_message, Some((_, true)));
        fill_rounded_rect(&mut pixmap, pass_rect, [pass_r; 4], Rgba(155, 162, 168, 112));
        stroke_rounded_rect(
            &mut pixmap,
            pass_rect,
            [pass_r; 4],
            1.2 * scale,
            if has_err {
                self.theme.ring_privacy_alert
            } else if !state.password.is_empty() {
                self.theme.accent_teal.with_alpha(200)
            } else {
                Rgba(225, 236, 240, 86)
            },
        );
        self.hit_regions.push((pass_rect, GreeterHit::PasswordField));

        if !state.password.is_empty() {
            let dot_count = state.password.chars().count().min(16);
            let dot_r = 4.2 * scale;
            let step = 14.5 * scale;
            let start_x = pass_rect.x + 22.0 * scale;
            for i in 0..dot_count {
                fill_circle(
                    &mut pixmap,
                    start_x + (i as f32) * step,
                    row_cy,
                    dot_r,
                    self.theme.text_primary,
                );
            }
            let caret_x = start_x + (dot_count as f32) * step - 2.0 * scale;
            stroke_line(
                &mut pixmap,
                caret_x,
                row_cy - 10.0 * scale,
                caret_x,
                row_cy + 10.0 * scale,
                1.8 * scale,
                self.theme.accent_teal,
            );
        }

        // 3c. Circular Login Submit Button ([-> icon)
        let submit_rect = Rect::new(pass_rect.x + pass_w + gap, row_y, elem_h, elem_h);
        let (scx, scy) = submit_rect.center();
        let sr = elem_h * 0.5;
        let submit_hover = state.hovered == Some(GreeterHit::Submit);
        fill_circle(
            &mut pixmap,
            scx,
            scy,
            sr,
            if submit_hover {
                self.theme.pill_active_fill
            } else {
                Rgba(16, 28, 34, 152)
            },
        );
        stroke_circle(
            &mut pixmap,
            scx,
            scy,
            sr - 0.7 * scale,
            1.2 * scale,
            if submit_hover {
                self.theme.accent_teal
            } else {
                Rgba(195, 235, 240, 96)
            },
        );
        draw_login_enter_icon(&mut pixmap, scx, scy, 18.0 * scale, self.theme.text_primary);
        self.hit_regions.push((submit_rect, GreeterHit::Submit));

        // 4. Conditional subtle status/error line (only shown when non-empty)
        if let Some((txt, is_err)) = &state.status_message {
            self.text.draw_text(
                &mut pixmap,
                txt,
                cx - 240.0 * scale,
                row_y + elem_h + 14.0 * scale,
                480.0 * scale,
                13.5 * scale,
                false,
                true,
                if *is_err {
                    self.theme.ring_privacy_alert
                } else {
                    self.theme.text_secondary
                },
            );
        }

        // 5. Bottom-right minimal circular Power trigger (+ optional expanded pill when clicked)
        let pwr_sz = 38.0 * scale;
        let pwr_rect = Rect::new(fw - pwr_sz - 22.0 * scale, fh - pwr_sz - 20.0 * scale, pwr_sz, pwr_sz);
        let pwr_hover = state.hovered == Some(GreeterHit::TogglePowerMenu);
        fill_circle(
            &mut pixmap,
            pwr_rect.center().0,
            pwr_rect.center().1,
            pwr_sz * 0.5,
            if state.power_menu_open || pwr_hover {
                self.theme.pill_active_fill
            } else {
                Rgba(8, 14, 18, 128)
            },
        );
        stroke_circle(
            &mut pixmap,
            pwr_rect.center().0,
            pwr_rect.center().1,
            pwr_sz * 0.5 - 0.7,
            1.4 * scale,
            if state.power_menu_open || pwr_hover {
                self.theme.accent_teal
            } else {
                Rgba(220, 236, 240, 184)
            },
        );
        draw_power_icon(
            &mut pixmap,
            pwr_rect.center().0,
            pwr_rect.center().1,
            18.0 * scale,
            self.theme.text_primary,
        );
        self.hit_regions.push((pwr_rect, GreeterHit::TogglePowerMenu));

        if state.power_menu_open {
            let menu_w = 136.0 * scale;
            let menu_h = 44.0 * scale;
            let menu_rect = Rect::new(
                pwr_rect.x - menu_w - 12.0 * scale,
                pwr_rect.center().1 - menu_h * 0.5,
                menu_w,
                menu_h,
            );
            fill_rounded_rect(&mut pixmap, menu_rect, [menu_h * 0.5; 4], Rgba(12, 18, 22, 206));
            stroke_rounded_rect(
                &mut pixmap,
                menu_rect,
                [menu_h * 0.5; 4],
                1.2,
                self.theme.accent_teal.with_alpha(120),
            );

            let btn_sz = 34.0 * scale;
            let btn_y = menu_rect.center().1 - btn_sz * 0.5;
            let sleep_r = Rect::new(menu_rect.x + 8.0 * scale, btn_y, btn_sz, btn_sz);
            let reboot_r = Rect::new(sleep_r.x + btn_sz + 8.0 * scale, btn_y, btn_sz, btn_sz);
            let off_r = Rect::new(reboot_r.x + btn_sz + 8.0 * scale, btn_y, btn_sz, btn_sz);

            draw_inline_action(
                &mut pixmap,
                sleep_r,
                false,
                state.hovered == Some(GreeterHit::SleepAction),
                &self.theme,
                |pm, cx, cy, col| draw_dnd_icon(pm, cx, cy, 17.0 * scale, col),
            );
            draw_inline_action(
                &mut pixmap,
                reboot_r,
                false,
                state.hovered == Some(GreeterHit::RebootAction),
                &self.theme,
                |pm, cx, cy, col| draw_reboot_icon(pm, cx, cy, 17.0 * scale, col),
            );
            draw_inline_action(
                &mut pixmap,
                off_r,
                state.power_confirm_armed,
                state.hovered == Some(GreeterHit::PowerAction),
                &self.theme,
                |pm, cx, cy, col| draw_power_icon(pm, cx, cy, 17.0 * scale, col),
            );
            self.hit_regions.push((sleep_r, GreeterHit::SleepAction));
            self.hit_regions.push((reboot_r, GreeterHit::RebootAction));
            self.hit_regions.push((off_r, GreeterHit::PowerAction));
        }

        pixmap
    }

    pub fn handle_hover(&self, state: &mut GreeterState, x: f32, y: f32) -> bool {
        let next = self.hit_test(x, y);
        if next != state.hovered {
            state.hovered = next;
            state.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn handle_click(&self, state: &mut GreeterState, x: f32, y: f32) -> Option<GreeterAction> {
        let hit = self.hit_test(x, y)?;
        if hit != GreeterHit::PowerAction {
            state.power_confirm_armed = false;
        }
        state.dirty = true;

        match hit {
            GreeterHit::Avatar => {
                state.session_idx = (state.session_idx + 1) % state.sessions.len();
                let name = state.active_session().0;
                state.status_message = Some((format!("Session: {name}"), false));
                Some(GreeterAction::SessionChanged(name))
            }
            GreeterHit::PasswordField => None,
            GreeterHit::Submit => Some(GreeterAction::Submit),
            GreeterHit::TogglePowerMenu => {
                state.power_menu_open = !state.power_menu_open;
                if !state.power_menu_open {
                    state.power_confirm_armed = false;
                    state.status_message = None;
                }
                Some(GreeterAction::PowerMenuToggled)
            }
            GreeterHit::SleepAction => Some(GreeterAction::Sleep),
            GreeterHit::RebootAction => Some(GreeterAction::Reboot),
            GreeterHit::PowerAction => {
                if state.power_confirm_armed {
                    state.power_confirm_armed = false;
                    Some(GreeterAction::PowerOff)
                } else {
                    state.power_confirm_armed = true;
                    Some(GreeterAction::PowerPrompted)
                }
            }
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<GreeterHit> {
        self.hit_regions
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| *hit)
    }
}

fn draw_cover_pixmap(dst: &mut Pixmap, src: &Pixmap, dst_w: f32, dst_h: f32) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    if sw <= 0.0 || sh <= 0.0 {
        return;
    }
    let scale = (dst_w / sw).max(dst_h / sh);
    let tx = (dst_w - sw * scale) * 0.5;
    let ty = (dst_h - sh * scale) * 0.5;
    let transform = Transform::from_scale(scale, scale).post_translate(tx, ty);
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    dst.draw_pixmap(0, 0, src.as_ref(), &paint, transform, None);
}

fn draw_inline_action<F>(
    pixmap: &mut Pixmap,
    rect: Rect,
    armed: bool,
    hovered: bool,
    theme: &Theme,
    draw_icon: F,
) where
    F: FnOnce(&mut Pixmap, f32, f32, Rgba),
{
    let (cx, cy) = rect.center();
    let r = rect.w * 0.5;
    let fill = if armed {
        theme.danger_fill
    } else if hovered {
        theme.pill_active_fill
    } else {
        Rgba(255, 255, 255, 22)
    };
    let border = if armed {
        theme.danger_border
    } else if hovered {
        theme.accent_teal
    } else {
        Rgba(255, 255, 255, 48)
    };
    fill_circle(pixmap, cx, cy, r, fill);
    stroke_circle(pixmap, cx, cy, r - 0.6, 1.0, border);
    draw_icon(
        pixmap,
        cx,
        cy,
        if armed {
            theme.ring_privacy_alert
        } else {
            theme.text_primary
        },
    );
}

/// Crisp `[->` login-door-with-arrow icon matching the mockup's submit circle.
fn draw_login_enter_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, color: Rgba) {
    let half = size * 0.42;
    let sw = (size * 0.11).max(1.5);
    let frame = Rect::new(cx - half * 0.25, cy - half, half * 1.15, half * 2.0);
    stroke_rounded_rect(pixmap, frame, [2.5; 4], sw, color);
    // Horizontal arrow entering from left
    stroke_line(pixmap, cx - half * 1.05, cy, cx + half * 0.35, cy, sw, color);
    stroke_line(
        pixmap,
        cx + half * 0.02,
        cy - half * 0.38,
        cx + half * 0.38,
        cy,
        sw,
        color,
    );
    stroke_line(
        pixmap,
        cx + half * 0.02,
        cy + half * 0.38,
        cx + half * 0.38,
        cy,
        sw,
        color,
    );
}

fn draw_eon_wave_wallpaper(pixmap: &mut Pixmap, w: f32, h: f32) {
    // Pitch-black upper-left base matching the Lomiri EON 10 desktop wallpaper
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, h),
        vec![
            GradientStop::new(0.0, Rgba(3, 5, 8, 255).to_tiny_skia()),
            GradientStop::new(0.58, Rgba(5, 13, 18, 255).to_tiny_skia()),
            GradientStop::new(1.0, Rgba(3, 10, 14, 255).to_tiny_skia()),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0);
        pb.line_to(w, 0.0);
        pb.line_to(w, h);
        pb.line_to(0.0, h);
        pb.close();
        if let Some(path) = pb.finish() {
            let paint = Paint {
                shader,
                anti_alias: false,
                ..Default::default()
            };
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Ribbon 1: Deep cobalt-blue sweeping lower-left fold
    let mut r1 = PathBuilder::new();
    r1.move_to(0.0, h * 0.60);
    r1.cubic_to(w * 0.22, h * 0.50, w * 0.34, h * 0.86, w * 0.66, h * 0.96);
    r1.line_to(w * 0.66, h);
    r1.line_to(0.0, h);
    r1.close();
    fill_wave_ribbon(
        pixmap,
        r1.finish(),
        Point::from_xy(0.0, h * 0.54),
        Point::from_xy(w * 0.58, h),
        Rgba(18, 66, 188, 232),
        Rgba(10, 108, 174, 195),
        Some((
            Point::from_xy(0.0, h * 0.60),
            Point::from_xy(w * 0.22, h * 0.50),
            Point::from_xy(w * 0.34, h * 0.86),
            Point::from_xy(w * 0.66, h * 0.96),
            Rgba(124, 196, 255, 145),
        )),
    );

    // Ribbon 2: Luminous diagonal cyan-teal crest arching behind the welcome circle
    let mut r2 = PathBuilder::new();
    r2.move_to(w * 0.14, h);
    r2.cubic_to(w * 0.38, h * 0.56, w * 0.50, h * 0.04, w * 0.78, h * 0.20);
    r2.cubic_to(w * 0.90, h * 0.28, w * 0.95, h * 0.38, w, h * 0.42);
    r2.line_to(w, h);
    r2.close();
    fill_wave_ribbon(
        pixmap,
        r2.finish(),
        Point::from_xy(w * 0.22, h * 0.94),
        Point::from_xy(w * 0.86, h * 0.18),
        Rgba(12, 88, 152, 220),
        Rgba(20, 212, 186, 224),
        Some((
            Point::from_xy(w * 0.14, h),
            Point::from_xy(w * 0.38, h * 0.56),
            Point::from_xy(w * 0.50, h * 0.04),
            Point::from_xy(w * 0.78, h * 0.20),
            Rgba(168, 248, 244, 175),
        )),
    );

    // Ribbon 3: Foreground emerald-teal fold at lower-right
    let mut r3 = PathBuilder::new();
    r3.move_to(w * 0.38, h);
    r3.cubic_to(w * 0.56, h * 0.64, w * 0.74, h * 0.36, w, h * 0.48);
    r3.line_to(w, h);
    r3.close();
    fill_wave_ribbon(
        pixmap,
        r3.finish(),
        Point::from_xy(w * 0.42, h),
        Point::from_xy(w, h * 0.44),
        Rgba(8, 56, 64, 238),
        Rgba(34, 186, 172, 212),
        Some((
            Point::from_xy(w * 0.38, h),
            Point::from_xy(w * 0.56, h * 0.64),
            Point::from_xy(w * 0.74, h * 0.36),
            Point::from_xy(w, h * 0.48),
            Rgba(175, 250, 242, 160),
        )),
    );
}

fn fill_wave_ribbon(
    pixmap: &mut Pixmap,
    path: Option<tiny_skia::Path>,
    p0: Point,
    p1: Point,
    c0: Rgba,
    c1: Rgba,
    crest: Option<(Point, Point, Point, Point, Rgba)>,
) {
    if let Some(path) = path {
        if let Some(shader) = LinearGradient::new(
            p0,
            p1,
            vec![
                GradientStop::new(0.0, c0.to_tiny_skia()),
                GradientStop::new(1.0, c1.to_tiny_skia()),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Default::default()
            };
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    if let Some((a, b, c, d, col)) = crest {
        let mut cb = PathBuilder::new();
        cb.move_to(a.x, a.y);
        cb.cubic_to(b.x, b.y, c.x, c.y, d.x, d.y);
        if let Some(cpath) = cb.finish() {
            let mut paint = Paint::default();
            paint.set_color(col.to_tiny_skia());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: 2.2,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pixmap.stroke_path(&cpath, &paint, &stroke, Transform::identity(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_welcome_circle_and_handles_power_menu_and_avatar_session() {
        let snap = SystemSnapshot::capture();
        let mut state = GreeterState::new(snap);
        let mut renderer = GreeterRenderer::new(Theme::eon_dark());

        let pm = renderer.render(&state, 1920, 1080);
        assert_eq!(pm.width(), 1920);
        assert_eq!(pm.height(), 1080);
        assert!(pm.data().iter().any(|&b| b != 0));
        assert!(!state.power_menu_open);

        // Clicking Avatar cycles session
        let avatar_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, h)| *h == GreeterHit::Avatar)
            .map(|(r, _)| *r)
            .unwrap();
        let act = renderer.handle_click(&mut state, avatar_rect.center().0, avatar_rect.center().1);
        assert!(matches!(act, Some(GreeterAction::SessionChanged(_))));

        // Clicking bottom-right power trigger opens power menu
        let toggle_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, h)| *h == GreeterHit::TogglePowerMenu)
            .map(|(r, _)| *r)
            .unwrap();
        assert_eq!(
            renderer.handle_click(&mut state, toggle_rect.center().0, toggle_rect.center().1),
            Some(GreeterAction::PowerMenuToggled)
        );
        assert!(state.power_menu_open);

        // Re-render exposes inline PowerAction; clicking arms confirmation
        let _ = renderer.render(&state, 1920, 1080);
        let pwr_rect = renderer
            .hit_regions
            .iter()
            .find(|(_, h)| *h == GreeterHit::PowerAction)
            .map(|(r, _)| *r)
            .unwrap();
        assert_eq!(
            renderer.handle_click(&mut state, pwr_rect.center().0, pwr_rect.center().1),
            Some(GreeterAction::PowerPrompted)
        );
        assert!(state.power_confirm_armed);
    }

    #[test]
    fn selects_first_human_user_skipping_greetd_and_system_accounts() {
        let passwd = "\
root:x:0:0:root:/root:/bin/bash
_greetd:x:977:977:System Greeter:/var/lib/greetd:/usr/sbin/nologin
svc:x:1001:1001::/nonexistent:/usr/sbin/nologin
falseuser:x:1002:1002::/home/falseuser:/bin/false
andrii:x:1000:1000:Andrii:/home/andrii:/bin/bash
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin
";
        assert_eq!(
            first_human_user_from_passwd(passwd).as_deref(),
            Some("andrii")
        );
    }
}
