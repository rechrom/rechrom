// C++: platform/fonts/glyph_metrics_map.h (Chromium
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). The first 256 glyphs keep a
// dedicated page; other pages are allocated only when first queried.
// Chromium's template has one instantiation, SimpleFontData's Apple
// GlyphMetricsMap<gfx::RectF> bounds map, so the map stores RectF directly.
use super::glyph::Glyph;
use foundation::gfx::{PointF, SizeF};
use foundation::RectF;
use std::collections::HashMap;

// cpp: platform/fonts/glyph_metrics_map.h:118-121
fn UnknownMetrics() -> RectF {
    RectF::new(PointF::new(f32::MIN_POSITIVE, 0.0), SizeF::new(0.0, 0.0))
}

// cpp: platform/fonts/glyph_metrics_map.h:45-111
pub struct GlyphMetricsMap {
    filled_primary_page_: bool,
    primary_page_: [RectF; 256],
    pages_: Option<HashMap<u32, Box<[RectF; 256]>>>,
}

impl Default for GlyphMetricsMap {
    fn default() -> Self {
        Self {
            filled_primary_page_: false,
            primary_page_: [UnknownMetrics(); 256],
            pages_: None,
        }
    }
}

impl GlyphMetricsMap {
    pub fn new() -> Self {
        Self::default()
    }

    // cpp: platform/fonts/glyph_metrics_map.h:53-60,73-90
    pub fn MetricsForGlyph(&mut self, glyph: Glyph) -> Option<RectF> {
        let value = self.LocatePage((glyph as u32) / 256)[glyph as usize % 256];
        (value != UnknownMetrics()).then_some(value)
    }

    pub fn SetMetricsForGlyph(&mut self, glyph: Glyph, metrics: RectF) {
        self.LocatePage((glyph as u32) / 256)[glyph as usize % 256] = metrics;
    }

    // cpp: platform/fonts/glyph_metrics_map.h:97-103,123-150
    fn LocatePage(&mut self, page_number: u32) -> &mut [RectF; 256] {
        if page_number == 0 {
            if !self.filled_primary_page_ {
                self.primary_page_.fill(UnknownMetrics());
                self.filled_primary_page_ = true;
            }
            return &mut self.primary_page_;
        }
        self.pages_
            .get_or_insert_with(HashMap::new)
            .entry(page_number)
            .or_insert_with(|| Box::new([UnknownMetrics(); 256]))
    }
}
