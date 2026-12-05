//! Pure-Rust text shaping and rasterization via `cosmic-text` onto `tiny_skia::Pixmap`.

use cosmic_text::{Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use eon_theme::Rgba;
use tiny_skia::Pixmap;

/// Wraps `cosmic-text` font discovery and glyph rasterization cache.
pub struct TextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
}

impl TextEngine {
    pub fn new() -> Self {
        Self {
            font_system: FontSystem::new(),
            swash_cache: SwashCache::new(),
        }
    }

    /// Draws single- or multi-line text clipped cleanly within `max_w`, with optional
    /// horizontal centering and bold weight.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        max_w: f32,
        font_size: f32,
        bold: bool,
        center: bool,
        color: Rgba,
    ) {
        if text.is_empty() || max_w <= 2.0 || font_size <= 1.0 {
            return;
        }

        let line_height = (font_size * 1.25).ceil();
        let metrics = Metrics::new(font_size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(&mut self.font_system, Wrap::None);
        buffer.set_size(&mut self.font_system, Some(max_w), Some(line_height * 2.0));

        let weight = if bold { Weight::BOLD } else { Weight::NORMAL };
        let [r, g, b, a] = color.to_cosmic();
        let text_color = Color::rgba(r, g, b, a);
        let attrs = Attrs::new()
            .family(Family::SansSerif)
            .weight(weight)
            .color(text_color);

        buffer.set_text(&mut self.font_system, text, attrs, Shaping::Advanced);
        for line in buffer.lines.iter_mut() {
            line.set_align(if center { Some(Align::Center) } else { Some(Align::Left) });
        }
        buffer.shape_until_scroll(&mut self.font_system, false);

        let origin_x = x.round() as i32;
        let origin_y = y.round() as i32;
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let clip_right = (x + max_w).ceil() as i32;
        let data = pixmap.data_mut();

        buffer.draw(
            &mut self.font_system,
            &mut self.swash_cache,
            text_color,
            |gx, gy, w, h, glyph_color| {
                let px = origin_x + gx;
                let py = origin_y + gy;
                let ga = glyph_color.a();
                if ga == 0 || w == 0 || h == 0 {
                    return;
                }
                let max_x = pw.min(clip_right);
                for dy in 0..(h as i32) {
                    let yy = py + dy;
                    if yy < 0 || yy >= ph {
                        continue;
                    }
                    for dx in 0..(w as i32) {
                        let xx = px + dx;
                        if xx < origin_x.max(0) || xx >= max_x {
                            continue;
                        }
                        let idx = ((yy * pw + xx) * 4) as usize;
                        blend_pixel_premul(
                            &mut data[idx..idx + 4],
                            glyph_color.r(),
                            glyph_color.g(),
                            glyph_color.b(),
                            ga,
                        );
                    }
                }
            },
        );
    }
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Source-over alpha blending into premultiplied RGBA `tiny_skia` pixel bytes.
#[inline]
fn blend_pixel_premul(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 255 {
        dst[0] = sr;
        dst[1] = sg;
        dst[2] = sb;
        dst[3] = 255;
        return;
    }
    let a = sa as u32;
    let inv_a = 255 - a;
    let src_r = (sr as u32 * a + 127) / 255;
    let src_g = (sg as u32 * a + 127) / 255;
    let src_b = (sb as u32 * a + 127) / 255;

    dst[0] = (src_r + (dst[0] as u32 * inv_a + 127) / 255).min(255) as u8;
    dst[1] = (src_g + (dst[1] as u32 * inv_a + 127) / 255).min(255) as u8;
    dst[2] = (src_b + (dst[2] as u32 * inv_a + 127) / 255).min(255) as u8;
    dst[3] = (a + (dst[3] as u32 * inv_a + 127) / 255).min(255) as u8;
}
