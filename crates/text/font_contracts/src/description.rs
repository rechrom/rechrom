/// FontDescription and its keyword values. Style's font builder writes them;
/// Layout reads them.
pub use crate::font_description::{
    FontDescription, FontSynthesisSmallCaps, FontSynthesisStyle, FontSynthesisWeight,
    FontVariantCaps, FontVariantPosition, GenericFamilyType, Kerning, LigaturesState,
    StyleSyntax, VariantLigatures,
};
/// font-family lists. Style builds them.
pub use crate::font_family::{FontFamily, FontFamilyType, SharedFontFamily};
/// Primary-font metrics. Style (font-relative units) and Layout read them.
pub use crate::font_metrics::{ApplyBaselineTable, FontMetrics};
/// Ascent/descent pair. Layout's line box reads it.
pub use crate::font_height::FontHeight;
/// Baseline selection. Layout reads it.
pub use crate::font_baseline::FontBaseline;
/// Text orientation. Style sets it; Layout reads it.
pub use crate::font_orientation::{
    IsVerticalAnyUpright, IsVerticalBaseline, IsVerticalNonCJKUpright, FontOrientation,
};
/// font-weight / font-style / font-stretch values. Style's font builder
/// writes them.
pub use crate::font_selection_types::{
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
pub use crate::font_variant_alternates::FontVariantAlternates;
pub use crate::font_variant_east_asian::{
    EastAsianForm, EastAsianWidth, FontVariantEastAsian,
};
pub use crate::font_variant_emoji::FontVariantEmoji;
pub use crate::font_variant_numeric::{
    FontVariantNumeric, NumericFigure, NumericFraction, NumericSpacing, Ordinal, SlashedZero,
};
/// font-palette values. Style writes them.
pub use crate::font_palette::{
    BasePaletteValue, BasePaletteValueType, FontPalette, FontPaletteOverride, KeywordPaletteName,
    NonNormalizedPercentages,
};
/// font-optical-sizing. Style writes it.
pub use crate::font_optical_sizing::OpticalSizing;
/// font-size-adjust. Style writes it.
pub use crate::font_size_adjust::{
    FontSizeAdjust, Metric as FontSizeAdjustMetric, ValueType as FontSizeAdjustValueType,
};
/// font-feature-settings / font-variation-settings. Style writes them.
pub use crate::font_settings::{
    CreateFontFeatureSettings, CreateFontVariationSettings, FontFeature, FontFeatureSettings,
    FontSettings, FontTagValuePair, FontVariationAxis, FontVariationSettings,
};
/// Feature tag values. Style and Layout's inline features read them.
pub use crate::font_features::{FontFeatureTag, FontFeatureValue};
/// -webkit-font-smoothing and text-rendering. Style writes them; Raster reads them.
pub use crate::font_smoothing_mode::FontSmoothingMode;
pub use crate::text_rendering_mode::TextRenderingMode;
/// Vertical position (text-underline-position, emphasis). Layout reads it.
pub use crate::font_vertical_position_type::{IsLineOverSide, FontVerticalPositionType};
/// Width variants for ideographic forms. Layout reads them.
pub use crate::font_width_variant::{kFontWidthVariantWidth, FontWidthVariant};
/// Typesetting features (kerning/ligatures). Layout reads them.
pub use crate::typesetting_features::{
    kCaps, kKerning, kLigatures, kMaxTypesettingFeatureIndex, TypesettingFeature,
    TypesettingFeatures,
};
/// OpenType tag parsing for font-feature/variation settings. Style's font
/// builders read it.
pub use crate::font_settings::AtomicStringToFourByteTag;
pub use crate::text_spacing_trim::TextSpacingTrim;
