//! The Web host has opaque system fonts. Blink's Font::DrawText
//! (platform/fonts/font.cc:91-109) draws positioned glyphs through the
//! platform strike. Our SVG clip/pattern interface consumes paths, so
//! represent the coverage of the same Canvas strike as horizontal spans.
use super::{strike, FontFace};
use font_engine::embedder::{
    ClipTextRequest, IFontOutlineEngine, OutlineCommand, OutlineVerb, OutlinedGlyph, TextDirection,
};
use std::sync::Arc;

pub(super) struct WebOutlines(pub(super) Arc<dyn IFontOutlineEngine>);

impl IFontOutlineEngine for WebOutlines {
    fn Shape(
        &self,
        request: &ClipTextRequest<'_>,
        faces: &[FontFace],
    ) -> Result<Vec<OutlinedGlyph>, String> {
        if !request.size.is_finite() || request.size <= 0.0 {
            return Ok(Vec::new());
        }
        // Keep real curves, shaping and variation axes for file-backed text.
        if let Ok(glyphs) = self.0.Shape(request, faces) {
            return Ok(glyphs);
        }
        let mut css = String::new();
        for family in request.families {
            if family.is_empty() || family.chars().any(char::is_control) {
                continue;
            }
            match family.as_str() {
                "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui" => {
                    css.push_str(family)
                }
                _ => {
                    css.push('"');
                    css.push_str(&family.replace('\\', "\\\\").replace('"', "\\\""));
                    css.push('"');
                }
            }
            css.push(',');
        }
        css.push_str("sans-serif");
        let language = request.language;
        let weight = request.weight.round().clamp(1., 1000.) as u32;
        // Sample at twice the requested resolution for small text. Bound the
        // scratch surface independently of the authored CSS size and scale
        // every coordinate, including spaces, back to glyph-local CSS px.
        let size = (request.size * 2.).clamp(16., 64.) as f32;
        let scale = request.size / f64::from(size);
        let mut glyphs = Vec::new();
        let mut pixels = Vec::new();
        for (cluster, ch) in request.text.char_indices() {
            let mut metrics = [0_f32; 5];
            unsafe {
                strike::measure(
                    css.as_ptr(),
                    css.len(),
                    language.as_ptr(),
                    language.len(),
                    size,
                    weight,
                    request.italic,
                    ch as u32,
                    metrics.as_mut_ptr(),
                    std::ptr::null(),
                    0,
                );
            }
            let [advance, l, t, r, b] = metrics;
            let (left, top) = (l.floor(), t.floor());
            let (w, h) = ((r.ceil() - left) as i32, (b.ceil() - top) as i32);
            let mut commands = Vec::new();
            if (1..=4096).contains(&w) && (1..=4096).contains(&h) {
                pixels.clear();
                pixels.resize((w * h) as usize, 0u8);
                // Synchronous A8 readback. The caller owns all w*h bytes and
                // the worker retains no reference to the Wasm slice.
                unsafe {
                    strike::mask(
                        css.as_ptr(),
                        css.len(),
                        language.as_ptr(),
                        language.len(),
                        size,
                        weight,
                        request.italic,
                        ch as u32,
                        1.,
                        0.,
                        0.,
                        1.,
                        -left,
                        -top,
                        w,
                        h,
                        w as usize,
                        pixels.as_mut_ptr().cast(),
                        false,
                        std::ptr::null(),
                        0,
                    );
                }
                for (y, row) in pixels.chunks_exact(w as usize).enumerate() {
                    let mut x = 0;
                    while x < row.len() {
                        if row[x] < 128 {
                            x += 1;
                            continue;
                        }
                        let start = x;
                        while x < row.len() && row[x] >= 128 {
                            x += 1;
                        }
                        for (verb, col, line) in [
                            (OutlineVerb::MoveTo, start, y),
                            (OutlineVerb::LineTo, x, y),
                            (OutlineVerb::LineTo, x, y + 1),
                            (OutlineVerb::LineTo, start, y + 1),
                            (OutlineVerb::Close, 0, 0),
                        ] {
                            commands.push(OutlineCommand {
                                verb,
                                values: [col as f64 * scale, line as f64 * scale, 0., 0., 0., 0.],
                            });
                        }
                    }
                }
            }
            glyphs.push(OutlinedGlyph {
                commands,
                cluster: cluster as u32,
                x_offset: f64::from(left) * scale,
                y_offset: f64::from(top) * scale,
                advance: f64::from(advance) * scale,
            });
        }
        if matches!(request.direction, TextDirection::kRtl) {
            glyphs.reverse();
        }
        Ok(glyphs)
    }
}
