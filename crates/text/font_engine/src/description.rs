//! `font_engine::description`: font description and resolved-font values
//! (third_party/blink/renderer/platform/fonts at Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Style builds FontDescription
//! from the cascade; Layout and Paint read Font, metrics and SimpleFontData.

/// FontDescription and its keyword values. Style's font builder writes them;
/// Layout reads them.
pub use crate::fonts::font_description::{
    FontDescription, FontSynthesisSmallCaps, FontSynthesisStyle, FontSynthesisWeight,
    FontVariantCaps, FontVariantPosition, GenericFamilyType, Kerning, LigaturesState,
    StyleSyntax, VariantLigatures,
};
/// The resolved Font (FontEngine::ResolveFont). Layout and Paint read it.
pub use crate::fonts::font::Font;
/// Blink's FontSelector, which `Font::new_with_selector` resolves through.
/// The layout pass implements it on its font resolvers and installs the
/// current one with `FontSelectorScope`.
pub use crate::fonts::font_selector::{FontSelector, FontSelectorScope};
/// font-family lists. Style builds them.
pub use crate::fonts::font_family::{FontFamily, FontFamilyType, SharedFontFamily};
/// Primary-font metrics. Style (font-relative units) and Layout read them.
pub use crate::fonts::font_metrics::{ApplyBaselineTable, FontMetrics};
/// Ascent/descent pair. Layout's line box reads it.
pub use crate::fonts::font_height::FontHeight;
/// Baseline selection. Layout reads it.
pub use crate::fonts::font_baseline::FontBaseline;
/// Text orientation. Style sets it; Layout reads it.
pub use crate::fonts::font_orientation::{
    IsVerticalAnyUpright, IsVerticalBaseline, IsVerticalNonCJKUpright, FontOrientation,
};
/// font-weight / font-style / font-stretch values. Style's font builder
/// writes them.
pub use crate::fonts::font_selection_types::{
    isFontWeightBold, isItalic, FontSelectionCapabilities, FontSelectionRange,
    FontSelectionRequest, FontSelectionRequestKey, FontSelectionValue, RangeType, kBlackWeightValue,
    kBoldThreshold, kBoldWeightValue, kCondensedWidthValue, kExpandedWidthValue,
    kExtraBoldWeightValue, kExtraCondensedWidthValue, kExtraExpandedWidthValue,
    kExtraLightWeightValue, kFontSelectionZeroValue, kItalicSlopeValue, kItalicThreshold,
    kLightWeightValue, kMaxObliqueValue, kMaxWeightValue, kMediumWeightValue, kMinObliqueValue,
    kMinWeightValue, kNormalSlopeValue, kNormalWeightValue, kNormalWidthValue,
    kSemiBoldWeightValue, kSemiCondensedWidthValue, kSemiExpandedWidthValue,
    kThinWeightValue, kUltraCondensedWidthValue, kUltraExpandedWidthValue,
};
/// font-variant-* values. Style's font builder writes them.
pub use crate::fonts::font_variant_alternates::FontVariantAlternates;
pub use crate::fonts::font_variant_east_asian::{
    EastAsianForm, EastAsianWidth, FontVariantEastAsian,
};
pub use crate::fonts::font_variant_emoji::FontVariantEmoji;
pub use crate::fonts::font_variant_numeric::{
    FontVariantNumeric, NumericFigure, NumericFraction, NumericSpacing, Ordinal, SlashedZero,
};
/// font-palette values. Style writes them.
pub use crate::fonts::font_palette::{
    BasePaletteValue, BasePaletteValueType, FontPalette, FontPaletteOverride, KeywordPaletteName,
    NonNormalizedPercentages,
};
/// font-optical-sizing. Style writes it.
pub use crate::fonts::font_optical_sizing::OpticalSizing;
/// font-size-adjust. Style writes it.
pub use crate::fonts::font_size_adjust::{
    FontSizeAdjust, Metric as FontSizeAdjustMetric, ValueType as FontSizeAdjustValueType,
};
/// font-feature-settings / font-variation-settings. Style writes them.
pub use crate::fonts::opentype::font_settings::{
    CreateFontFeatureSettings, CreateFontVariationSettings, FontFeature, FontFeatureSettings,
    FontSettings, FontTagValuePair, FontVariationAxis, FontVariationSettings,
};
/// Feature tag values. Style and Layout's inline features read them.
pub use crate::fonts::shaping::font_features::{FontFeatureTag, FontFeatureValue};
/// -webkit-font-smoothing and text-rendering. Style writes them; Raster reads them.
pub use crate::fonts::font_smoothing_mode::FontSmoothingMode;
pub use crate::fonts::text_rendering_mode::TextRenderingMode;
/// Vertical position (text-underline-position, emphasis). Layout reads it.
pub use crate::fonts::font_vertical_position_type::{IsLineOverSide, FontVerticalPositionType};
/// Width variants for ideographic forms. Layout reads them.
pub use crate::fonts::font_width_variant::{kFontWidthVariantWidth, FontWidthVariant};
/// Typesetting features (kerning/ligatures). Layout reads them.
pub use crate::fonts::typesetting_features::{
    kCaps, kKerning, kLigatures, kMaxTypesettingFeatureIndex, TypesettingFeature,
    TypesettingFeatures,
};
/// Fallback role and priority of a face. Browser's system font provider
/// and Layout read them.
pub use crate::fonts::font_fallback_metadata::{FontFallbackMetadata, FontFallbackRole};
pub use crate::fonts::font_fallback_priority::FontFallbackPriority;
/// Glyph id. Layout and Paint read it.
pub use crate::fonts::glyph::Glyph;
/// SimpleFontData, borrowed from the engine through a resolved Font.
/// Layout, Paint and Raster read it; they never own one.
pub use crate::fonts::simple_font_data::SimpleFontData;
/// A face's variation axis values. Raster and Paint read them.
pub use crate::fonts::font_backend::FontVariation;
/// Smoothing request of a FontRequest. Layout passes it.
pub use crate::resolver::FontSmoothing;
/// Decoded faces, their unicode-range and the resolved catalog. Document
/// resources build faces; Layout, Paint and Raster read the catalog.
pub use crate::resolver::{FontFace, FontFaceCatalog, FontUnicodeRange};
/// `FontEngine::ResolveFont`'s request. Layout's font adapter builds it.
pub use crate::resolver::FontRequest;
/// OpenType tag parsing for font-feature/variation settings. Style's font
/// builders read it.
pub use crate::fonts::opentype::font_settings::AtomicStringToFourByteTag;
