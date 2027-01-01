//! Per-cache contracts. A computation can only use services selected at assembly.
use crate::fonts::font_platform_data::FontPlatformData;
use crate::resolver::{FontFace, FontRequest};
use crate::{FontBackend, FontVariation, IFontRasterEngine, SharedFontBytes};
use std::{cmp::Ordering, ops::Range, sync::Arc};

pub use crate::fonts::shaping::font_features::FontFeatureRange;

/// Direction of a plain `shape_run` (hb_direction_t). The translated Blink
/// shaper stores the same four values.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextDirection {
    #[default]
    kLtr,
    kRtl,
    kTtb,
    kBtt,
}

/// One shaped glyph in HarfBuzz's 16.16 `hb_glyph_position_t` units, with
/// the UTF-16 code-unit cluster of `hb_buffer_add_utf16`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utf16Glyph {
    pub id: u32,
    pub cluster: u32,
    pub unsafe_to_break: bool,
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Utf16Run {
    pub glyphs: Vec<Utf16Glyph>,
    /// The resolved `hb_direction_t`.
    pub direction: u32,
    /// The resolved `hb_script_t` tag; zero (HB_SCRIPT_INVALID) when the range
    /// holds only Common, Inherited or Unknown characters.
    pub script: u32,
}

/// With no matcher the host's catalog order breaks ties. A cache without
/// shaping can resolve CSS metrics. Layout requires a shaper. Without a
/// raster service, the admitted face supplies its own metrics and advances.
#[derive(Clone)]
pub struct FontComponents {
    pub typefaces: Option<Arc<dyn super::typeface::ITypefaceEngine>>,
    pub matching: Option<Arc<dyn IFontMatchingEngine>>,
    pub shaping: Option<Arc<dyn IFontShapingEngine>>,
    pub raster: Option<Arc<dyn IFontRasterEngine>>,
    /// Vector text for SVG clips and patterns, independent of raster strikes.
    pub outlines: Option<Arc<dyn crate::clip_text_outline::IFontOutlineEngine>>,
}

impl FontComponents {
    /// Layout can reuse an environment only when it refers to the same services.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        fn same<T: ?Sized>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        same(&self.typefaces, &other.typefaces)
            && same(&self.matching, &other.matching)
            && same(&self.shaping, &other.shaping)
            && same(&self.raster, &other.raster)
            && same(&self.outlines, &other.outlines)
    }
}

/// CSS FontSelectionAlgorithm within one family and platform priority.
/// Family ordering, Unicode coverage and fallback stay in FontFallbackList.
/// Equal candidates keep their original catalog order.
pub trait IFontMatchingEngine: Send + Sync {
    fn Compare(&self, request: &FontRequest<'_>, a: &FontFace, b: &FontFace) -> Ordering;
}

/// The final segment passed to hb_shape_full, after Blink has selected a
/// face and resolved feature ranges. Cluster offsets index the full text.
pub struct FontRun<'a> {
    pub text: &'a [u16],
    pub range: Range<u32>,
    pub direction: TextDirection,
    pub language: Option<&'a str>,
    pub script: Option<&'a str>,
    pub features: &'a [FontFeatureRange],
    pub(crate) platform: &'a FontPlatformData,
    pub(crate) use_parent: bool,
}

impl FontRun<'_> {
    pub(crate) fn Shape(&self) -> Utf16Run {
        let engine = self
            .platform
            .shaping
            .as_deref()
            .expect("text layout requires a shaping engine");
        let result = engine.Shape(self);
        assert!(
            result
                .glyphs
                .iter()
                .all(|g| self.range.contains(&g.cluster)),
            "shaper returned a cluster outside the requested UTF-16 range"
        );
        result
    }

    /// The backing may be mapped, owned, or a host platform typeface.
    pub fn Source(&self) -> &SharedFontBytes {
        self.platform.RawFont().Source()
    }

    pub fn FaceIndex(&self) -> u32 {
        self.platform.RawFont().FaceIndex()
    }

    pub fn Size(&self) -> f32 {
        self.platform.size()
    }

    pub fn SpecifiedSize(&self) -> f64 {
        self.platform.RawFont().SpecifiedSize()
    }

    pub fn Variations(&self) -> &[FontVariation] {
        self.platform.ResourceVariations()
    }

    pub fn SyntheticBold(&self) -> bool {
        self.platform.SyntheticBold()
    }

    pub fn SyntheticItalic(&self) -> bool {
        self.platform.SyntheticItalic()
    }

    /// Selector runs use the OpenType parent, just like HarfBuzzFace.
    pub fn Strike(&self) -> Option<&dyn FontBackend> {
        if self.use_parent {
            None
        } else {
            self.platform.Backend()
        }
    }
}

/// Return the glyphs in visual order with 16.16 advances and offsets.
/// Blink retains ownership of fallback, cluster repair and shape caching.
pub trait IFontShapingEngine: Send + Sync {
    fn Shape(&self, run: &FontRun<'_>) -> Utf16Run;

    /// Measure a complete string with its resolved font. The default follows
    /// Blink's segmentation and fallback, invoking Shape for each selected run.
    /// A host can instead provide the width directly for caret and control sizing.
    fn TextWidth(&self, text: &foundation::StringView, font: &crate::description::Font) -> f32 {
        crate::fonts::shaping::text_width::MeasureWithFallback(text, font)
    }
}
