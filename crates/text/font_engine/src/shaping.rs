//! `font_engine::shaping`: the shaping outputs Layout reads, as Chromium's
//! inline layout reads platform/fonts/shaping directly
//! (third_party/blink/renderer/core/layout/inline at Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).

/// `FontEngine::Shape`'s request. Layout's font adapter builds it.
pub use crate::engine::FontShapeRequest;
/// `FontEngine::Shape`'s result, retained by the engine. Layout reads it.
pub use crate::engine::RetainedShapeResult;
/// `FontEngine::MeasureTextForStyle`'s result. Style reads it.
pub use crate::engine::StyleTextMeasurement;
/// Run direction of a shape request (foundation::TextDirection). Layout and
/// Paint pass it.
pub use foundation::TextDirection as RunDirection;

/// ShapeResult and its run, character and range values. Layout's inline
/// items, line breaker and Paint's text painter read them.
pub use crate::fonts::shaping::shape_result::{
    OffsetWithSpacing, ShapeRange, ShapeResult, ShapeResultCharacterData,
};
/// One glyph run inside a ShapeResult. Paint and Layout walk it.
pub use crate::fonts::shaping::shape_result_run::ShapeResultRun;
/// ShapeResultView over a line's slice of ShapeResults. Layout's
/// FragmentItem text and Paint read it.
pub use crate::fonts::shaping::shape_result_view::{Segment, ShapeResultView};
/// Glyph enumeration callback of ShapeResult / ShapeResultView. Paint reads it.
pub use crate::fonts::shaping::forward::GlyphCallback;
/// Shaping options and cluster / break enums. Layout's inline shaping reads them.
pub use crate::fonts::shaping::shape_options::ShapeOptions;
pub use crate::fonts::shaping::shape_result_types::{AdjustMidCluster, BreakGlyphsOption};
/// Letter/word spacing and justification expansion. Layout's justification
/// and line breaker read them.
pub use crate::fonts::shaping::shape_result_spacing::{ExpansionSetup, ShapeResultSpacing};
/// HarfBuzzShaper. Layout's inline item shaping (InlineNode::ShapeText) calls it.
pub use crate::fonts::shaping::harfbuzz_shaper::HarfBuzzShaper;
/// ShapingLineBreaker. Layout's LineBreaker calls it.
pub use crate::fonts::shaping::shaping_line_breaker::{
    Result as ShapingLineBreakerResult, ShapingLineBreaker,
};
/// RunSegmenter. Layout's inline segments and `FontShapeRequest::segments` use it.
pub use crate::fonts::shaping::run_segmenter_types::{RunSegmenter, RunSegmenterRange};
/// NGShapeCache keys and entries. Layout's inline node caches short texts.
pub use crate::fonts::shaping::ng_shape_cache::{ShapeCacheKey, ShaperResult};
/// text-spacing-trim. Layout's inline items read it.
pub use crate::fonts::shaping::text_spacing_trim::{
    kTextSpacingTrimBitCount, ShouldTrimAdjacent, ShouldTrimEnd, ShouldTrimStartOfParagraph,
    ShouldTrimStartOfWrappedLine, TextSpacingTrim,
};
/// HanKerning (text-spacing-trim kerning). Layout's inline items hold it.
pub use crate::fonts::shaping::han_kerning::HanKerning;
/// Plain text width (platform/fonts/shaping/text_width.h). Layout and forms read it.
pub use crate::fonts::shaping::text_width::ComputeTextWidth;
/// Glyph orientation for vertical text. Layout's inline segments read them.
pub use crate::fonts::canvas_rotation_in_vertical::{
    CanvasRotationInVertical, IsCanvasRotationInVerticalUpright, IsCanvasRotationOblque,
};
pub use crate::fonts::orientation_iterator::OrientationIterator;
pub use crate::fonts::orientation_iterator_types::RenderOrientation;
/// Text paint input (platform/fonts/text_fragment_paint_info.h). Paint's
/// text painter reads it.
pub use crate::fonts::text_fragment_paint_info::TextFragmentPaintInfo;
/// Emphasis mark height (font_services.cc). Layout's inline box state and
/// ink overflow call it.
pub use crate::fonts::font_services::FontEmphasisMarkHeight;
/// OpenType math operator sizing and glyph construction.
pub use crate::fonts::opentype::open_type_math_stretch_data::StretchAxis;
pub use crate::fonts::shaping::stretchy_operator_shaper::{StretchMetrics, StretchyOperatorShaper};
/// OpenType MATH table queries. Layout's MathML algorithms read them.
pub use crate::fonts::opentype::open_type_math_support::{MathConstants, OpenTypeMathSupport};
/// Fallback priority of a shaped run (font_fallback_priority.h). Layout
/// inline segmentation reads it with the run segments.
pub use crate::fonts::font_fallback_priority::FontFallbackPriority;
