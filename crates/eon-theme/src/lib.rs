//! Design tokens, color palette, typography scale, and reference layout
//! constants extracted from the Eon-Shell Figma Wireframes (`0:1`).

use tiny_skia::Color;

/// 8-bit non-premultiplied RGBA color token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    /// Converts an 8-bit RGBA token to `tiny_skia::Color`.
    #[inline]
    pub fn to_tiny_skia(self) -> Color {
        Color::from_rgba8(self.0, self.1, self.2, self.3)
    }

    /// Returns `[r, g, b, a]` bytes suitable for `cosmic_text::Color::rgba`.
    #[inline]
    pub const fn to_cosmic(self) -> [u8; 4] {
        [self.0, self.1, self.2, self.3]
    }

    /// Returns a copy of this color with overridden alpha (`0..=255`).
    #[inline]
    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self(self.0, self.1, self.2, alpha)
    }
}

/// Complete visual theme for Eon-Shell Desktop.
#[derive(Debug, Clone)]
pub struct Theme {
    // Primary accents
    pub accent_teal: Rgba,
    pub ring_battery: Rgba,
    pub ring_network: Rgba,
    pub ring_devices: Rgba,
    pub ring_privacy_alert: Rgba,
    pub ring_track: Rgba,

    // Backdrop & card surfaces
    pub dock_backdrop: Rgba,
    pub control_backdrop: Rgba,
    pub apps_backdrop: Rgba,
    pub card_surface: Rgba,
    pub search_fill: Rgba,
    pub search_border: Rgba,

    // Dock & launcher icon buttons
    pub fav_fill: Rgba,
    pub fav_border: Rgba,
    pub fav_hover_fill: Rgba,
    pub app_tile_fill: Rgba,
    pub app_tile_border: Rgba,
    pub launcher_border: Rgba,

    // Control Center pills & sliders
    pub pill_active_fill: Rgba,
    pub pill_active_border: Rgba,
    pub pill_inactive_fill: Rgba,
    pub pill_inactive_border: Rgba,
    pub danger_fill: Rgba,
    pub danger_border: Rgba,
    pub slider_track: Rgba,
    pub slider_fill: Rgba,

    // Typography
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,

    // Corner radii & strokes (at 1.0 scale, 1080p reference height)
    pub card_radius: f32,
    pub pill_radius: f32,
    pub search_radius: f32,
    pub ring_stroke_width: f32,
    pub fav_border_width: f32,
}

impl Theme {
    /// Reference layout width of the collapsed dock (px at 1.0 scale).
    pub const DOCK_WIDTH: f32 = 92.0;
    /// Width of the Control Center drawer card region (px at 1.0 scale).
    pub const CONTROL_DRAWER_WIDTH: f32 = 440.0;
    /// Total shell width when Control Center is open (440 drawer + 14 gap + 80 dock).
    pub const CONTROL_TOTAL_WIDTH: f32 = 534.0;
    /// Width of the Applications menu drawer (px at 1.0 scale).
    pub const APPS_DRAWER_WIDTH: f32 = 461.0;
    /// Total shell width when Applications menu is open (92 dock + 461 drawer).
    pub const APPS_TOTAL_WIDTH: f32 = 553.0;

    /// Outer diameter of the `system status module` ring.
    pub const STATUS_RING_SIZE: f32 = 67.0;
    /// Diameter of favorite dock circles.
    pub const FAV_ICON_SIZE: f32 = 67.0;
    /// Vertical gap between favorite dock circles.
    pub const FAV_ICON_GAP: f32 = 24.0;

    /// Reference vertical height from the Figma 1080p frames.
    pub const REFERENCE_HEIGHT: f32 = 1080.0;

    /// Default Eon-Shell dark glass theme matching the Figma Wireframes (`0:1`).
    pub fn eon_dark() -> Self {
        Self {
            accent_teal: Rgba(64, 174, 181, 255),          // #40AEB5
            ring_battery: Rgba(77, 196, 99, 255),          // #4DC463
            ring_network: Rgba(19, 175, 186, 255),         // #13AFBA
            ring_devices: Rgba(168, 181, 64, 255),         // #A8B540
            ring_privacy_alert: Rgba(242, 112, 92, 255),   // Distinct coral dot for active mic/cam
            ring_track: Rgba(255, 255, 255, 36),

            dock_backdrop: Rgba(10, 14, 16, 224),
            control_backdrop: Rgba(12, 16, 18, 228),
            apps_backdrop: Rgba(22, 24, 26, 230),
            card_surface: Rgba(184, 183, 183, 56),         // rgba(184,183,183,0.22)
            search_fill: Rgba(255, 255, 255, 26),          // rgba(255,255,255,0.10)
            search_border: Rgba(64, 174, 181, 128),        // rgba(64,174,181,0.50)

            fav_fill: Rgba(64, 174, 181, 64),              // rgba(64,174,181,0.25)
            fav_border: Rgba(64, 174, 181, 102),           // rgba(64,174,181,0.40)
            fav_hover_fill: Rgba(64, 174, 181, 110),
            app_tile_fill: Rgba(64, 174, 181, 64),         // rgba(64,174,181,0.25)
            app_tile_border: Rgba(64, 174, 181, 77),       // rgba(64,174,181,0.30)
            launcher_border: Rgba(64, 174, 181, 128),

            pill_active_fill: Rgba(64, 174, 181, 153),     // rgba(64,174,181,0.60)
            pill_active_border: Rgba(64, 174, 181, 204),   // rgba(64,174,181,0.80)
            pill_inactive_fill: Rgba(255, 255, 255, 26),
            pill_inactive_border: Rgba(255, 255, 255, 52),
            danger_fill: Rgba(214, 78, 78, 84),
            danger_border: Rgba(235, 104, 104, 160),
            slider_track: Rgba(146, 140, 140, 128),        // rgba(146,140,140,0.50)
            slider_fill: Rgba(64, 174, 181, 255),          // #40AEB5

            text_primary: Rgba(255, 255, 255, 255),        // #FFFFFF
            text_secondary: Rgba(208, 216, 217, 255),      // #D0D8D9
            text_muted: Rgba(210, 210, 210, 153),          // rgba(210,210,210,0.60)

            card_radius: 9.0,
            pill_radius: 21.0,
            search_radius: 28.5,
            ring_stroke_width: 3.7,
            fav_border_width: 1.875,
        }
    }

    /// Computes proportional UI scale factor for a given surface height, clamped
    /// to keep panels crisp on smaller preview windows as well as 1080p+ outputs.
    #[inline]
    pub fn scale_for_height(height: u32) -> f32 {
        (height as f32 / Self::REFERENCE_HEIGHT).clamp(0.65, 1.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_conversion_preserves_channels() {
        let teal = Theme::eon_dark().accent_teal;
        assert_eq!(teal.to_cosmic(), [64, 174, 181, 255]);
        let skia = teal.to_tiny_skia();
        assert!((skia.red() - 64.0 / 255.0).abs() < 1e-4);
        assert!((skia.green() - 174.0 / 255.0).abs() < 1e-4);
        assert!((skia.blue() - 181.0 / 255.0).abs() < 1e-4);
        assert!((skia.alpha() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn layout_widths_match_wireframe_proportions() {
        assert_eq!(Theme::DOCK_WIDTH, 92.0);
        assert_eq!(Theme::CONTROL_TOTAL_WIDTH, 534.0);
        assert_eq!(Theme::APPS_TOTAL_WIDTH, 553.0);
        assert!(Theme::CONTROL_DRAWER_WIDTH < Theme::CONTROL_TOTAL_WIDTH);
        assert!((Theme::DOCK_WIDTH + Theme::APPS_DRAWER_WIDTH - Theme::APPS_TOTAL_WIDTH).abs() < f32::EPSILON);
    }
}
