//! Translation of src/ports/SkTypeface_fontations.cpp and
//! SkTypeface_fontations_priv.h (Skia cacf77bdba7b): the SkTypeface backed by
//! the Fontations Rust libraries (skrifa / read-fonts), through the bridge in
//! src/ports/fontations.
//!
//! Maps typeface identity, metrics, names, tables, variations, the scaler
//! context's outline/hinting path and COLRv0/COLRv1 color glyphs (colr.rs,
//! sk_fontations::ColorPainter and BoundsPainter, drawn as ARGB32 masks or
//! glyph drawables). Embedded-bitmap glyphs (bitmap.rs) are not mapped yet;
//! until then such glyphs take the outline path.
#![allow(non_snake_case)]

use crate::include::core::SkFontArguments::{Coordinate, SkFontArguments, VariationPosition};
use crate::include::core::SkFontMetrics::SkFontMetrics;
use crate::include::core::SkFontParameters::Axis;
use crate::include::core::SkFontStyle::{SkFontStyle, Slant};
use crate::include::core::SkFontTypes::SkFontHinting;
use crate::include::core::SkRefCnt::{sk_sp, SkRefCnt, SkRefCntBase, SkRefCntObject};
use crate::include::core::SkTileMode::SkTileMode;
use crate::include::effects::SkGradient::{
    ColorSpace as GradientColorSpace, Colors, HueMethod, InPremul, Interpolation, LinearGradient,
    SkGradient, SweepGradient, TwoPointConicalGradient,
};
use crate::src::core::SkBlendMode::SkBlendMode;
use crate::src::core::SkCanvas::SkCanvas;
use crate::src::core::SkColor::{SkColor4f, SkColors};
use crate::src::core::SkData::SkData;
use crate::src::core::SkDrawable::{SkDrawable, SkDrawableState};
use crate::src::core::SkPaint::SkPaint;
use crate::src::core::SkRect::SkRect;
use crate::src::core::SkGlyph::SkGlyph;
use crate::src::core::SkMask::Format;
use crate::src::core::SkMatrix::SkMatrix;
use crate::src::core::SkPath::SkPath;
use crate::src::core::SkPoint::SkPoint;
use crate::src::core::SkScalerContext::{
    flags, GeneratedPath, GlyphMetrics, PreMatrixScale, SkScalerContext, SkScalerContextRec,
};
use crate::src::core::SkTypeface::{SkTypeface, SkTypefaceRef, SkTypefaceVirtuals};
use crate::src::ports::fontations as fontations_ffi;
use fontations_ffi::ffi::{
    AutoHintingControl, AxisWrapper as _, BridgeFontStyle, BridgeLocalizedName,
    BridgeScalerMetrics, ClipBox, ColorPainterWrapper, ColorStop, FfiPoint, FillLinearParams,
    FillRadialParams, FillSweepParams, OutlineFormat, SkiaDesignCoordinate,
    Transform as FfiTransform,
};
use fontations_ffi::{
    BridgeColorStops, BridgeFontRef, BridgeGlyphStyles, BridgeHintingInstance,
    BridgeLocalizedStrings, BridgeMappingIndex, BridgeNormalizedCoords, BridgeOutlineCollection,
};
use std::ffi::c_void;
use std::pin::Pin;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock};

const fn SkSetFourByteTag(a: u8, b: u8, c: u8, d: u8) -> u32 {
    u32::from_be_bytes([a, b, c, d])
}

// Source: src/ports/SkTypeface_fontations.cpp:49-49
const kSkShowTextBlitCoverage: bool = false;

// Source: src/ports/SkTypeface_fontations.cpp:51-64
fn streamToData(
    font_data: Option<std::pin::Pin<Box<dyn crate::src::core::SkStream::SkStreamAsset>>>,
) -> Arc<SkData> {
    let Some(mut font_data) = font_data else {
        return SkData::MakeEmpty();
    };
    // TODO(drott): Remove this once SkData::MakeFromStream is able to do this itself.
    if let Some(data) = font_data.getData() {
        return data;
    }
    use crate::src::core::SkStream::{SkStreamAsset, SkStreamRewindable};
    let length = SkStreamAsset::getLength(&*font_data);
    let base = font_data.as_mut().getMemoryBase();
    if !base.is_null() && length != 0 {
        return unsafe { SkData::MakeWithCopy(base, length) };
    }
    SkStreamRewindable::rewind(font_data.as_mut());
    SkData::MakeFromStream(font_data.as_mut(), length).unwrap_or_else(SkData::MakeEmpty)
}

/// The font bytes of an SkData that the typeface keeps alive for as long as
/// every bridge object borrowing them (the source's sk_sp<const SkData>
/// fFontData outliving fBridgeFontRef).
unsafe fn data_bytes(data: &Arc<SkData>) -> &'static [u8] {
    if data.size() == 0 {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(data.bytes(), data.size()) }
}

// Source: src/ports/SkTypeface_fontations.cpp:66-70
unsafe fn make_bridge_font_ref(font_data: &Arc<SkData>, index: u32) -> Box<BridgeFontRef<'static>> {
    fontations_ffi::make_font_ref(unsafe { data_bytes(font_data) }, index)
}

// Source: src/ports/SkTypeface_fontations.cpp:72-83: SkiaDesignCoordinate and
// VariationPosition::Coordinate have the same layout.
const _: () = assert!(
    core::mem::size_of::<SkiaDesignCoordinate>() == core::mem::size_of::<Coordinate>()
        && core::mem::offset_of!(SkiaDesignCoordinate, axis) == core::mem::offset_of!(Coordinate, axis)
        && core::mem::offset_of!(SkiaDesignCoordinate, value) == core::mem::offset_of!(Coordinate, value)
);

fn coordinates(position: &VariationPosition) -> &[SkiaDesignCoordinate] {
    if position.coordinates.is_null() || position.coordinateCount <= 0 {
        return &[];
    }
    // Cast is safe because of the layout assertion above.
    unsafe {
        std::slice::from_raw_parts(
            position.coordinates.cast::<SkiaDesignCoordinate>(),
            position.coordinateCount as usize,
        )
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:85-94
fn make_normalized_coords(
    bridgeFontRef: &BridgeFontRef,
    variationPosition: &VariationPosition,
) -> Box<BridgeNormalizedCoords> {
    fontations_ffi::resolve_into_normalized_coords(bridgeFontRef, coordinates(variationPosition))
}

// Source: src/ports/SkTypeface_fontations.cpp:222-226 and 1027-1031: the
// SkFontArguments palette overrides as the bridge's PaletteOverride slice (the
// source reinterpret_casts the layout-identical structs) resolved against the
// font's CPAL palette.
fn resolve_palette_for_arguments(bridgeFontRef: &BridgeFontRef, args: &SkFontArguments) -> Vec<u32> {
    let argPalette = args.getPalette();
    let paletteOverrides: Vec<fontations_ffi::ffi::PaletteOverride> =
        if argPalette.overrides.is_null() || argPalette.overrideCount <= 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(argPalette.overrides, argPalette.overrideCount as usize) }
                .iter()
                .map(|entry| fontations_ffi::ffi::PaletteOverride { index: entry.index, color_8888: entry.color })
                .collect()
        };
    fontations_ffi::resolve_palette(bridgeFontRef, argPalette.index as u16, &paletteOverrides)
}

// Source: src/ports/SkTypeface_fontations.cpp:96-106
fn SkMatrixFromFontationsTransform(transformArg: &fontations_ffi::ffi::Transform) -> SkMatrix {
    SkMatrix::MakeAll(
        transformArg.xx,
        -transformArg.xy,
        transformArg.dx,
        -transformArg.yx,
        transformArg.yy,
        -transformArg.dy,
        0.0,
        0.0,
        1.0,
    )
}

// Source: src/ports/SkTypeface_fontations.cpp:108-108
fn isLCD(rec: &SkScalerContextRec) -> bool {
    Format::kLCD16_Format == rec.fMaskFormat
}

// Source: src/ports/SkTypeface_fontations.cpp:110-110
fn bothZero(a: f32, b: f32) -> bool {
    0.0 == a && 0.0 == b
}

// Source: src/ports/SkTypeface_fontations.cpp:112-115
fn isAxisAligned(rec: &SkScalerContextRec) -> bool {
    0.0 == rec.fPreSkewX
        && (bothZero(rec.fPost2x2[0][1], rec.fPost2x2[1][0])
            || bothZero(rec.fPost2x2[0][0], rec.fPost2x2[1][1]))
}

// Source: src/ports/SkTypeface_fontations.cpp:119-122
pub fn SkTypeface_Make_Fontations_FromStream(
    fontData: Option<std::pin::Pin<Box<dyn crate::src::core::SkStream::SkStreamAsset>>>,
    args: &SkFontArguments,
) -> Option<SkTypefaceRef> {
    SkTypeface_Fontations::MakeFromStream(fontData, args)
}

// Source: src/ports/SkTypeface_fontations.cpp:124-127
pub fn SkTypeface_Make_Fontations(fontData: Arc<SkData>, args: &SkFontArguments) -> Option<SkTypefaceRef> {
    SkTypeface_Fontations::MakeFromData(fontData, args)
}

// Source: src/ports/SkTypeface_fontations_priv.h:188-259
// Fields that borrow the font bytes are declared before the bridge font ref and
// the data, so Rust's declaration-order drop releases them first.
pub struct SkTypeface_Fontations {
    fPalette: Vec<u32>,
    fGlyphStyles: Box<BridgeGlyphStyles>,
    fOutlines: Box<BridgeOutlineCollection<'static>>,
    fBridgeNormalizedCoords: Box<BridgeNormalizedCoords>,
    fMappingIndex: Box<BridgeMappingIndex>,
    // fBridgeFontRef accesses the data in fFontData. fFontData needs to be kept around for the
    // lifetime of fBridgeFontRef to safely request parsed data.
    fBridgeFontRef: Box<BridgeFontRef<'static>>,
    // Incoming ttc index requested when this typeface was instantiated from data.
    fTtcIndex: u32,
    fFontData: Arc<SkData>,
    fGlyphMasksMayNeedCurrentColor: OnceLock<bool>,
}

// The bridge objects are immutable after construction (skrifa's lazily
// initialized caches are synchronized), as the source relies on when sharing
// the typeface across threads.
unsafe impl Send for SkTypeface_Fontations {}
unsafe impl Sync for SkTypeface_Fontations {}

impl SkTypeface_Fontations {
    // Source: src/ports/SkTypeface_fontations_priv.h:212-212
    pub const FactoryId: u32 = SkSetFourByteTag(b'f', b'n', b't', b'a');

    // Source: src/ports/SkTypeface_fontations_priv.h:201-210
    pub fn getBridgeFontRef(&self) -> &BridgeFontRef<'static> {
        &self.fBridgeFontRef
    }
    pub fn getBridgeNormalizedCoords(&self) -> &BridgeNormalizedCoords {
        &self.fBridgeNormalizedCoords
    }
    pub fn getOutlines(&self) -> &BridgeOutlineCollection<'static> {
        &self.fOutlines
    }
    pub fn getGlyphStyles(&self) -> &BridgeGlyphStyles {
        &self.fGlyphStyles
    }
    pub fn getMappingIndex(&self) -> &BridgeMappingIndex {
        &self.fMappingIndex
    }
    pub fn getPalette(&self) -> &[u32] {
        &self.fPalette
    }

    // Source: src/ports/SkTypeface_fontations.cpp:157-160
    pub fn MakeFromStream(
        stream: Option<std::pin::Pin<Box<dyn crate::src::core::SkStream::SkStreamAsset>>>,
        args: &SkFontArguments,
    ) -> Option<SkTypefaceRef> {
        Self::MakeFromData(streamToData(stream), args)
    }

    // Source: src/ports/SkTypeface_fontations.cpp:162-237
    pub fn MakeFromData(data: Arc<SkData>, args: &SkFontArguments) -> Option<SkTypefaceRef> {
        let ttcIndex = (args.getCollectionIndex() as u32) & 0xFFFF;
        let bridgeFontRef = unsafe { make_bridge_font_ref(&data, ttcIndex) };
        if !fontations_ffi::font_ref_is_valid(&bridgeFontRef) {
            return None;
        }

        let mappingIndex = fontations_ffi::make_mapping_index(&bridgeFontRef);

        let mut variationPosition = args.getVariationDesignPosition();
        let mut concatenatedCoords: Vec<Coordinate> = Vec::new();
        // Handle FreeType behaviour of upper 15 bits of collection index
        // representing a named instance choice. If so, prepopulate the variation
        // coordinates with the values from the named instance and append the user
        // coordinates after that so they can override the named instance's
        // coordinates.
        if (args.getCollectionIndex() as u32) & 0xFFFF0000 != 0 {
            let numNamedInstanceCoords = fontations_ffi::coordinates_for_shifted_named_instance_index(
                &bridgeFontRef,
                args.getCollectionIndex() as u32,
                &mut [],
            )
            .max(0) as usize;
            let mut namedCoords = vec![SkiaDesignCoordinate::default(); numNamedInstanceCoords];
            let retrievedNamedInstanceCoords =
                fontations_ffi::coordinates_for_shifted_named_instance_index(
                    &bridgeFontRef,
                    args.getCollectionIndex() as u32,
                    &mut namedCoords,
                );
            if numNamedInstanceCoords as isize != retrievedNamedInstanceCoords {
                return None;
            }
            concatenatedCoords.extend(
                namedCoords
                    .iter()
                    .map(|coord| Coordinate { axis: coord.axis, value: coord.value }),
            );
            concatenatedCoords.extend(coordinates(&variationPosition).iter().map(|coord| Coordinate {
                axis: coord.axis,
                value: coord.value,
            }));
            variationPosition.coordinateCount = concatenatedCoords.len() as i32;
            variationPosition.coordinates = concatenatedCoords.as_ptr();
        }

        let normalizedCoords = make_normalized_coords(&bridgeFontRef, &variationPosition);
        let mut style = SkFontStyle::default();
        let mut fontStyle = BridgeFontStyle::default();
        if fontations_ffi::get_font_style(&bridgeFontRef, &normalizedCoords, &mut fontStyle) {
            let slant = match fontStyle.slant {
                1 => Slant::kItalic_Slant,
                2 => Slant::kOblique_Slant,
                _ => Slant::kUpright_Slant,
            };
            style = SkFontStyle::new(fontStyle.weight, fontStyle.width, slant);
        }
        // The outline collection borrows the boxed font ref, whose address is
        // stable and which the typeface keeps alive (see field order).
        let fontRefStatic: &'static BridgeFontRef<'static> =
            unsafe { &*(&*bridgeFontRef as *const BridgeFontRef<'static>) };
        let outlines = fontations_ffi::get_outline_collection(fontRefStatic);

        // Container for precomputed work for autohinting, see Skrifa's GlyphStyles.
        let glyphStyles = fontations_ffi::get_bridge_glyph_styles();

        // Source: src/ports/SkTypeface_fontations.cpp:222-226
        let palette = resolve_palette_for_arguments(&bridgeFontRef, args);

        Some(crate::include::core::SkRefCnt::sk_sp::new(SkTypeface::new(
            style,
            true,
            Box::new(SkTypeface_Fontations {
                fPalette: palette,
                fGlyphStyles: glyphStyles,
                fOutlines: outlines,
                fBridgeNormalizedCoords: normalizedCoords,
                fMappingIndex: mappingIndex,
                fBridgeFontRef: bridgeFontRef,
                fTtcIndex: ttcIndex,
                fFontData: data,
                fGlyphMasksMayNeedCurrentColor: OnceLock::new(),
            }),
        )))
    }
}

// Source: src/ports/SkTypeface_fontations_priv.h:34-46 and
// src/ports/SkTypeface_fontations.cpp:239-260
struct AxisWrapperImpl<'a> {
    fAxisArray: &'a mut [Axis],
}

impl fontations_ffi::ffi::AxisWrapper for AxisWrapperImpl<'_> {
    fn populate_axis(&mut self, i: usize, axisTag: u32, min: f32, def: f32, max: f32, hidden: bool) -> bool {
        if i >= self.fAxisArray.len() {
            return false;
        }
        let axis = &mut self.fAxisArray[i];
        axis.tag = axisTag;
        axis.min = min;
        axis.def = def;
        axis.max = max;
        axis.setHidden(hidden);
        true
    }
    fn size(&self) -> usize {
        self.fAxisArray.len()
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:333-352
struct SkrifaLocalizedStrings {
    fBridgeLocalizedStrings: Box<BridgeLocalizedStrings<'static>>,
}

impl crate::src::core::SkTypeface::LocalizedStrings for SkrifaLocalizedStrings {
    fn next(&mut self, localized_string: &mut crate::src::core::SkTypeface::LocalizedString) -> bool {
        let mut localizedName = BridgeLocalizedName::default();
        if !fontations_ffi::localized_name_next(&mut self.fBridgeLocalizedStrings, &mut localizedName) {
            return false;
        }
        localized_string.fString = localizedName.string;
        localized_string.fLanguage = localizedName.language;
        true
    }
}

impl SkTypefaceVirtuals for SkTypeface_Fontations {
    // Source: src/ports/SkTypeface_fontations.cpp:992-1041
    unsafe fn onMakeClone(&self, owner: &SkTypefaceRef, args: &SkFontArguments) -> Option<SkTypefaceRef> {
        // Matching DWrite implementation, return self if ttc index mismatches.
        if self.fTtcIndex != args.getCollectionIndex() as u32 {
            return Some(owner.clone());
        }

        let numAxes = unsafe { self.onGetVariationDesignPosition(std::ptr::null_mut(), 0) };
        let mut fusedDesignPosition = vec![Coordinate { axis: 0, value: 0.0 }; numAxes.max(0) as usize];
        let retrievedAxes = unsafe {
            self.onGetVariationDesignPosition(fusedDesignPosition.as_mut_ptr(), fusedDesignPosition.len())
        };
        if numAxes != retrievedAxes {
            return None;
        }

        // We know the internally retrieved axes are normalized, contain a value for every possible
        // axis, other axes do not exist, so we only need to override any of those.
        let argPosition = args.getVariationDesignPosition();
        for coordinate in fusedDesignPosition.iter_mut() {
            for argCoordinate in coordinates(&argPosition) {
                if coordinate.axis == argCoordinate.axis {
                    coordinate.value = argCoordinate.value;
                }
            }
        }

        let mut fusedArgs = SkFontArguments::new();
        fusedArgs.setVariationDesignPosition(VariationPosition {
            coordinates: fusedDesignPosition.as_ptr(),
            coordinateCount: numAxes,
        });
        fusedArgs.setPalette(args.getPalette());

        let normalized_args =
            make_normalized_coords(&self.fBridgeFontRef, &fusedArgs.getVariationDesignPosition());

        if !fontations_ffi::normalized_coords_equal(&normalized_args, &self.fBridgeNormalizedCoords) {
            return Self::MakeFromData(self.fFontData.clone(), &fusedArgs);
        }

        // TODO(skbug.com/330149870): Palette differences are not fused, see DWrite backend impl.
        // Source: src/ports/SkTypeface_fontations.cpp:1026-1036
        let newPalette = resolve_palette_for_arguments(&self.fBridgeFontRef, args);
        if self.fPalette != newPalette {
            return Self::MakeFromData(self.fFontData.clone(), &fusedArgs);
        }

        Some(owner.clone())
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1043-1057
    unsafe fn onCreateScalerContext(
        &self,
        typeface: NonNull<SkTypeface>,
        effects: &crate::src::core::SkScalerContext::SkScalerContextEffects<'_>,
        desc: &crate::src::core::SkDescriptor::SkDescriptor,
        path_owner: &crate::include::core::SkRefCnt::sk_sp<dyn crate::src::core::SkPathEffect::SkPathEffect>,
        mask_owner: Option<&Arc<dyn crate::src::core::SkMaskFilter::SkMaskFilter>>,
    ) -> Box<dyn crate::src::core::SkScalerContext::SkScalerContextVirtual> {
        Box::new(unsafe {
            SkFontationsScalerContext::new(self, effects, desc, typeface, path_owner, mask_owner)
        })
    }

    // Source: src/ports/SkTypeface_fontations.cpp:310-331
    fn onFilterRec(&self, rec: &mut SkScalerContextRec) {
        rec.useStrokeForFakeBold();

        // See https://issues.skia.org/issues/396360753
        // We would like Fontations anti-aliasing on a surface with unknown pixel geometry to
        // look like the FreeType backend in order to avoid perceived regressions
        // in sharpness, so we ignore SkScalerContext::kGenA8FromLCD_Flag in fRec.fFlags.
        rec.fFlags &= !flags::GEN_A8_FROM_LCD;

        // Opportunistic hinting downgrades copied from SkFontHost_FreeType.cpp
        let mut h = rec.get_hinting();
        if SkFontHinting::kFull == h && !isLCD(rec) {
            // Collapse full->normal hinting if we're not doing LCD.
            h = SkFontHinting::kNormal;
        }

        // Rotated text looks bad with hinting, so we disable it as needed.
        if !isAxisAligned(rec) {
            h = SkFontHinting::kNone;
        }
        rec.set_hinting(h);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1059-1120
    fn onGetAdvancedMetrics(&self) -> Option<Box<crate::src::core::SkAdvancedTypefaceMetrics::SkAdvancedTypefaceMetrics>> {
        use crate::src::core::SkAdvancedTypefaceMetrics::{FontFlags, FontType, SkAdvancedTypefaceMetrics, StyleFlags};
        let mut info = Box::new(SkAdvancedTypefaceMetrics::default());

        if !fontations_ffi::is_embeddable(&self.fBridgeFontRef) {
            info.fFlags |= FontFlags::kNotEmbeddable_FontFlag;
        }

        if !fontations_ffi::is_subsettable(&self.fBridgeFontRef) {
            info.fFlags |= FontFlags::kNotSubsettable_FontFlag;
        }

        if fontations_ffi::table_data(&self.fBridgeFontRef, SkSetFourByteTag(b'f', b'v', b'a', b'r'), 0, &mut []) != 0 {
            info.fFlags |= FontFlags::kVariable_FontFlag;
        }

        match fontations_ffi::outline_format(&self.fOutlines) {
            OutlineFormat::Glyf => info.fType = FontType::kTrueType_Font,
            OutlineFormat::Cff => info.fType = FontType::kCFF_Font,
            // leave info->fType SkAdvancedTypefaceMetrics::kOther;
            _ => {}
        }

        // Metrics information.
        let metrics = fontations_ffi::get_unscaled_metrics(&self.fBridgeFontRef, &self.fBridgeNormalizedCoords);
        info.fAscent = metrics.ascent as i16;
        info.fDescent = metrics.descent as i16;
        info.fCapHeight = metrics.cap_height as i16;

        info.fBBox = crate::src::core::SkRect::SkIRect::MakeLTRB(
            metrics.x_min as i32,
            metrics.top as i32,
            metrics.x_max as i32,
            metrics.bottom as i32,
        );

        // Style information.
        if fontations_ffi::is_fixed_pitch(&self.fBridgeFontRef) {
            info.fStyle |= StyleFlags::kFixedPitch_Style;
        }

        let mut fontStyle = BridgeFontStyle::default();
        if fontations_ffi::get_font_style(&self.fBridgeFontRef, &self.fBridgeNormalizedCoords, &mut fontStyle)
            && fontStyle.slant == 1
        // SkFontStyle::Slant::kItalic_Slant
        {
            info.fStyle |= StyleFlags::kItalic_Style;
        }

        if fontations_ffi::is_serif_style(&self.fBridgeFontRef) {
            info.fStyle |= StyleFlags::kSerif_Style;
        } else if fontations_ffi::is_script_style(&self.fBridgeFontRef) {
            info.fStyle |= StyleFlags::kScript_Style;
        }

        info.fItalicAngle = fontations_ffi::italic_angle(&self.fBridgeFontRef) as i16;

        Some(info)
    }

    // Source: src/ports/SkTypeface_fontations_priv.h:231-231
    fn getPostScriptGlyphNames(&self, _: &mut [crate::src::core::SkString::SkString]) {}

    // Source: src/ports/SkTypeface_fontations.cpp:303-308
    fn getGlyphToUnicodeMap(&self, codepointForGlyphMap: &mut [i32]) {
        let numGlyphs = (self.onCountGlyphs().max(0) as usize).min(codepointForGlyphMap.len());
        let codepointForGlyphSlice = unsafe {
            std::slice::from_raw_parts_mut(codepointForGlyphMap.as_mut_ptr().cast::<u32>(), numGlyphs)
        };
        fontations_ffi::fill_glyph_to_unicode_map(&self.fBridgeFontRef, codepointForGlyphSlice);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:987-990
    fn onOpenStream(
        &self,
        _owner: &SkTypeface,
        ttcIndex: &mut i32,
    ) -> Option<std::pin::Pin<Box<dyn crate::src::core::SkStream::SkStreamAsset>>> {
        *ttcIndex = self.fTtcIndex as i32;
        Some(Box::pin(crate::src::core::SkStream::SkMemoryStream::from_data(Some(self.fFontData.clone()))))
    }

    // Source: src/ports/SkTypeface_fontations.cpp:283-289
    fn onGlyphMaskNeedsCurrentColor(&self) -> bool {
        *self.fGlyphMasksMayNeedCurrentColor.get_or_init(|| {
            const COLRTag: u32 = SkSetFourByteTag(b'C', b'O', b'L', b'R');
            // getTableSize(COLRTag) > 0
            fontations_ffi::table_data(&self.fBridgeFontRef, COLRTag, 0, &mut []) > 0
        })
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1164-1173
    unsafe fn onGetVariationDesignPosition(&self, coordinates: *mut Coordinate, capacity: usize) -> i32 {
        let copyToCoordinates: &mut [SkiaDesignCoordinate] = if capacity == 0 || coordinates.is_null() {
            &mut []
        } else {
            unsafe { std::slice::from_raw_parts_mut(coordinates.cast::<SkiaDesignCoordinate>(), capacity) }
        };
        fontations_ffi::variation_position(&self.fBridgeNormalizedCoords, copyToCoordinates) as i32
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1175-1179
    fn onGetVariationDesignParameters(&self, parameters: &mut [Axis]) -> i32 {
        let mut axisWrapper = AxisWrapperImpl { fAxisArray: parameters };
        fontations_ffi::populate_axes(&self.fBridgeFontRef, &mut axisWrapper) as i32
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1122-1140
    fn onGetFontDescriptor(
        &self,
        owner: &SkTypeface,
        desc: &mut crate::src::core::SkFontDescriptor::SkFontDescriptor,
        serialize: &mut bool,
    ) {
        let mut familyName = String::new();
        self.onGetFamilyName(&mut familyName);
        desc.setFamilyName(familyName.as_bytes());
        desc.setStyle(owner.fontStyle());
        desc.setFactoryId(Self::FactoryId);

        // TODO: keep the index to emit here
        desc.setPaletteIndex(0);
        let palette = self.getPalette();
        // TODO: omit override when palette[n] == CPAL[paletteIndex][n]
        let paletteOverrideCount = palette.len();
        let overrides = desc.setPaletteEntryOverrides(paletteOverrideCount as i32);
        for (i, color) in palette.iter().enumerate() {
            unsafe {
                let entry = overrides.add(i);
                (*entry).index = i as u16;
                (*entry).color = *color;
            }
        }

        *serialize = true;
    }

    // Source: src/ports/SkTypeface_fontations.cpp:291-298
    fn onCharsToGlyphs(&self, chars: &[i32], glyphs: &mut [u16]) {
        debug_assert_eq!(chars.len(), glyphs.len());
        let codepointSlice = unsafe { std::slice::from_raw_parts(chars.as_ptr().cast::<u32>(), chars.len()) };
        fontations_ffi::lookup_glyph_or_zero(&self.fBridgeFontRef, &self.fMappingIndex, codepointSlice, glyphs);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:299-301
    fn onCountGlyphs(&self) -> i32 {
        i32::from(fontations_ffi::num_glyphs(&self.fBridgeFontRef))
    }

    // Source: src/ports/SkTypeface_fontations.cpp:262-264
    fn onGetUPEM(&self) -> i32 {
        i32::from(fontations_ffi::units_per_em_or_zero(&self.fBridgeFontRef))
    }

    // Source: src/ports/SkTypeface_fontations.cpp:266-269
    fn onGetFamilyName(&self, familyName: &mut String) {
        *familyName = fontations_ffi::family_name(&self.fBridgeFontRef);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:271-281
    fn onGetPostScriptName(&self, postscriptName: &mut String) -> bool {
        let mut readPsName = String::new();
        if fontations_ffi::postscript_name(&self.fBridgeFontRef, &mut readPsName) {
            *postscriptName = readPsName;
            return true;
        }
        false
    }

    // Source: src/ports/SkTypeface_fontations.cpp:354-356. As in the source, the
    // iterator reads the typeface's font ref and must not outlive the typeface.
    fn onCreateFamilyNameIterator(
        &self,
        _owner: &SkTypeface,
    ) -> Option<Box<dyn crate::src::core::SkTypeface::LocalizedStrings>> {
        let fontRef: &'static BridgeFontRef<'static> =
            unsafe { &*(&*self.fBridgeFontRef as *const BridgeFontRef<'static>) };
        Some(Box::new(SkrifaLocalizedStrings {
            fBridgeLocalizedStrings: fontations_ffi::get_localized_strings(fontRef),
        }))
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1155-1162
    fn onGetTableTags(&self, tags: &mut [u32]) -> i32 {
        let numTables = fontations_ffi::table_tags(&self.fBridgeFontRef, &mut []);
        if tags.is_empty() {
            return i32::from(numTables);
        }
        let n = (numTables as usize).min(tags.len());
        i32::from(fontations_ffi::table_tags(&self.fBridgeFontRef, &mut tags[..n]))
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1142-1153
    fn onGetTableData(&self, tag: u32, offset: usize, length: usize, data: Option<&mut [u8]>) -> usize {
        let dataSlice: &mut [u8] = match data {
            Some(data) => {
                let length = length.min(data.len());
                &mut data[..length]
            }
            None => &mut [],
        };
        let copied = fontations_ffi::table_data(&self.fBridgeFontRef, tag, offset, dataSlice);
        // If data is nullptr, the Rust side doesn't see a length limit.
        copied.min(length)
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:519-525
#[allow(non_snake_case)]
mod ScalerContextBits {
    pub const PATH: u16 = 1;
    pub const COLRv0: u16 = 2;
    pub const COLRv1: u16 = 3;
    pub const BITMAP: u16 = 4;
}

// Source: src/ports/SkTypeface_fontations.cpp:358-985
pub struct SkFontationsScalerContext {
    fBase: SkScalerContext,
    // The real Fontations typeface, owned by the proxy typeface the base holds.
    fTypeface: NonNull<SkTypeface_Fontations>,
    fScale: SkPoint,
    fRemainingMatrix: SkMatrix,
    fHintingInstance: Box<BridgeHintingInstance>,
    fDoLinearMetrics: bool,
    // Keeping the path extraction target buffers around significantly avoids
    // allocation churn. (fPathMutex, fPathVerbs, fPathPoints)
    fPath: Mutex<(Vec<u8>, Vec<FfiPoint>)>,
}

impl SkFontationsScalerContext {
    fn real(&self) -> &SkTypeface_Fontations {
        // The typeface outlives every scaler it creates (SkScalerContext contract).
        unsafe { self.fTypeface.as_ref() }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:360-459
    unsafe fn new(
        realTypeface: &SkTypeface_Fontations,
        effects: &crate::src::core::SkScalerContext::SkScalerContextEffects<'_>,
        desc: &crate::src::core::SkDescriptor::SkDescriptor,
        proxyTypeface: NonNull<SkTypeface>,
        path_owner: &crate::include::core::SkRefCnt::sk_sp<dyn crate::src::core::SkPathEffect::SkPathEffect>,
        mask_owner: Option<&Arc<dyn crate::src::core::SkMaskFilter::SkMaskFilter>>,
    ) -> Self {
        // proxyTypeface owns the realTypeface
        let base = unsafe { SkScalerContext::new(proxyTypeface, effects, desc, path_owner, mask_owner) };
        let mut fScale = SkPoint::make(0.0, 0.0);
        let mut fRemainingMatrix = SkMatrix::default();
        base.getRec()
            .compute_matrices(PreMatrixScale::Vertical, &mut fScale, &mut fRemainingMatrix, None, None, None);

        let mut fDoLinearMetrics = base.isLinearMetrics();
        let fRec = *base.getRec();
        let fOutlines = realTypeface.getOutlines();
        let fGlyphStyles = realTypeface.getGlyphStyles();
        let fBridgeNormalizedCoords = realTypeface.getBridgeNormalizedCoords();

        // See below for the exception for SkFontHinting::kSlight.
        let forceAutoHinting = fRec.fFlags & flags::FORCE_AUTOHINTING != 0;
        let mut autoHintingControl = if forceAutoHinting {
            AutoHintingControl::ForceForGlyfAndCff
        } else {
            AutoHintingControl::Fallback
        };

        let fHintingInstance;
        unsafe {
            // Hinting-reliant fonts exist that display incorrect contours when not executing their
            // hinting instructions. Detect those and force-enable hinting for them.
            if fontations_ffi::hinting_reliant(fOutlines) {
                fHintingInstance =
                    fontations_ffi::make_mono_hinting_instance(fOutlines, fScale.fY, fBridgeNormalizedCoords);
                fDoLinearMetrics = false;
            } else if Format::kBW_Format == fRec.fMaskFormat {
                if fRec.get_hinting() == SkFontHinting::kNone {
                    fHintingInstance = fontations_ffi::no_hinting_instance();
                    fDoLinearMetrics = true;
                } else {
                    fHintingInstance =
                        fontations_ffi::make_mono_hinting_instance(fOutlines, fScale.fY, fBridgeNormalizedCoords);
                    fDoLinearMetrics = false;
                }
            } else {
                let hinting = fRec.get_hinting();
                if hinting == SkFontHinting::kNone {
                    fHintingInstance = fontations_ffi::no_hinting_instance();
                    fDoLinearMetrics = true;
                } else if hinting == SkFontHinting::kSlight {
                    // Unhinted metrics.
                    if autoHintingControl != AutoHintingControl::ForceForGlyfAndCff
                        && autoHintingControl != AutoHintingControl::ForceOff
                    {
                        autoHintingControl = AutoHintingControl::ForceForGlyf;
                    }
                    fHintingInstance = fontations_ffi::make_hinting_instance(
                        fOutlines,
                        fGlyphStyles,
                        fScale.fY,
                        fBridgeNormalizedCoords,
                        true,  /* do_light_hinting */
                        false, /* do_lcd_antialiasing */
                        false, /* lcd_orientation_vertical */
                        autoHintingControl,
                    );
                    fDoLinearMetrics = true;
                } else if hinting == SkFontHinting::kNormal {
                    // No hinting to subpixel coordinates.
                    fHintingInstance = fontations_ffi::make_hinting_instance(
                        fOutlines,
                        fGlyphStyles,
                        fScale.fY,
                        fBridgeNormalizedCoords,
                        false, /* do_light_hinting */
                        false, /* do_lcd_antialiasing */
                        false, /* lcd_orientation_vertical */
                        autoHintingControl,
                    );
                } else {
                    // SkFontHinting::kFull: attempt to make use of hinting to subpixel coordinates.
                    fHintingInstance = fontations_ffi::make_hinting_instance(
                        fOutlines,
                        fGlyphStyles,
                        fScale.fY,
                        fBridgeNormalizedCoords,
                        false,        /* do_light_hinting */
                        isLCD(&fRec), /* do_lcd_antialiasing */
                        fRec.fFlags & flags::LCD_VERTICAL != 0, /* lcd_orientation_vertical */
                        autoHintingControl,
                    );
                }
            }
        }

        Self {
            fBase: base,
            fTypeface: NonNull::from(realTypeface),
            fScale,
            fRemainingMatrix,
            fHintingInstance,
            fDoLinearMetrics,
            fPath: Mutex::new((Vec::new(), Vec::new())),
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:461-476
    fn getContourHeightForLetter(&self, letter: i32) -> Option<f32> {
        let real = self.real();
        let mut glyphId = [0u16; 1];
        fontations_ffi::lookup_glyph_or_zero(
            real.getBridgeFontRef(),
            real.getMappingIndex(),
            &[letter as u32],
            &mut glyphId,
        );
        if glyphId[0] == 0 {
            return None;
        }
        let mut scalerMetrics = BridgeScalerMetrics::default();
        let glyphPath =
            self.generatePathForGlyphId(glyphId[0], self.fScale.fY, &self.fHintingInstance, &mut scalerMetrics)?;
        let bounds = glyphPath.getBounds();
        Some(bounds.fBottom - bounds.fTop)
    }

    // Source: src/ports/SkTypeface_fontations.cpp:478-516
    // yScale is only used if hintinInstance is set to Unhinted,
    // otherwise the size is controlled by the configured hintingInstance.
    fn generatePathForGlyphId(
        &self,
        glyphId: u16,
        yScale: f32,
        hintingInstance: &BridgeHintingInstance,
        scalerMetrics: &mut BridgeScalerMetrics,
    ) -> Option<SkPath> {
        let real = self.real();
        // See https://crbug.com/390889644 - path extraction must be thread-safe.
        let mut guard = self.fPath.lock().unwrap_or_else(|error| error.into_inner());
        let (fPathVerbs, fPathPoints) = &mut *guard;
        let extracted = fontations_ffi::get_path_verbs_points(
            real.getOutlines(),
            glyphId,
            yScale,
            real.getBridgeNormalizedCoords(),
            hintingInstance,
            fPathVerbs,
            fPathPoints,
            scalerMetrics,
        );
        // See https://issues.skia.org/345178242 for details:
        // The FreeType backend performs a path simplification here based on the
        // equivalent of what we have here as scalerMetrics.has_overlaps
        // Since PathOps::Simplify fails or at times produces incorrect simplified
        // contours, skip that step here.
        let path = extracted.then(|| {
            // FfiPoint and SkPoint are both #[repr(C)] { f32, f32 }.
            let points = unsafe {
                std::slice::from_raw_parts(fPathPoints.as_ptr().cast::<SkPoint>(), fPathPoints.len())
            };
            SkPath::Make(
                points,
                fPathVerbs,
                &[],
                crate::include::core::SkPathTypes::SkPathFillType::kWinding,
                false,
            )
        });
        // Keep allocations in check (SK_AT_SCOPE_EXIT in the source).
        fontations_ffi::shrink_verbs_points_if_needed(fPathVerbs, fPathPoints);
        path
    }

    // Source: src/ports/SkTypeface_fontations.cpp:831-843
    fn generatePathImpl(&self, glyphId: u16, scalerMetrics: &mut BridgeScalerMetrics) -> Option<GeneratedPath> {
        let path = self.generatePathForGlyphId(glyphId, self.fScale.fY, &self.fHintingInstance, scalerMetrics)?;
        let newpath = path.tryMakeTransform(&self.fRemainingMatrix)?;
        Some(GeneratedPath {
            path: newpath,
            modified: !self.fRemainingMatrix.isIdentity(),
        })
    }

    // Source: src/ports/SkTypeface_fontations.cpp:853-873
    /// Safety: canvas is a live pinned Canvas under the caller's exclusive
    /// raw drawing lease for the whole call.
    unsafe fn drawCOLRGlyph(
        &self,
        glyphId: u16,
        foregroundColor: u32,
        canvas: NonNull<SkCanvas<'_>>,
    ) -> Result<bool, crate::RasterError> {
        let real = self.real();
        let upem = fontations_ffi::units_per_em_or_zero(real.getBridgeFontRef());
        if upem == 0 {
            return Ok(false);
        }

        let mut scalerMatrix = self.fBase.getRec().get_single_matrix();
        // SkAutoCanvasRestore autoRestore(canvas, true /* doSave */);
        let saveCount = unsafe { Pin::new_unchecked(&mut *canvas.as_ptr()).save() };

        // Scale down so that COLR operations can happen in glyph coordinates.
        let upemToPpem = SkMatrix::Scale(1.0 / f32::from(upem), 1.0 / f32::from(upem));
        scalerMatrix.preConcat(&upemToPpem);
        unsafe { Pin::new_unchecked(&mut *canvas.as_ptr()).concat(&scalerMatrix) };
        let mut colorPainter = ColorPainter::new(
            self,
            canvas,
            real.getPalette(),
            foregroundColor,
            Format::kBW_Format != self.fBase.getRec().fMaskFormat,
            upem,
        );
        let result = fontations_ffi::draw_colr_glyph(
            real.getBridgeFontRef(),
            real.getBridgeNormalizedCoords(),
            glyphId,
            &mut colorPainter,
        );
        let painted = colorPainter.fResult.take();
        let restored = unsafe { SkCanvas::restoreToCount_raw(canvas, saveCount) };
        if let Some(error) = painted {
            return Err(error);
        }
        restored?;
        Ok(result)
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:876-898 (GlyphDrawable and
// ColrGlyphDrawable). As in the source, the drawable keeps a raw pointer to
// the scaler context that created it, which outlives the glyph's drawable.
struct ColrGlyphDrawable {
    fSelf: NonNull<SkFontationsScalerContext>,
    // The glyph copy reduced to what the drawable reads: its id and rect.
    fGlyphId: u16,
    fGlyphRect: SkRect,
    inherited: SkDrawableState,
    fRefCnt: SkRefCnt,
}

unsafe impl SkRefCntObject for ColrGlyphDrawable {
    fn internal_dispose_raw_proc(&self) -> crate::include::core::SkRefCnt::SkRawDisposeProc {
        crate::include::core::SkRefCnt::SkRefCntDispose::<Self>
    }
    fn ref_cnt_base(&self) -> &SkRefCntBase {
        self.fRefCnt.ref_cnt_base()
    }
    fn ref_(&self) {
        self.fRefCnt.ref_();
    }
}

impl SkDrawable for ColrGlyphDrawable {
    fn drawable_state(&self) -> &SkDrawableState {
        &self.inherited
    }
    fn onGetBounds(&self) -> SkRect {
        self.fGlyphRect
    }
    fn onApproximateBytesUsed(&self) -> usize {
        std::mem::size_of::<ColrGlyphDrawable>()
    }
    unsafe fn onDraw(&self, canvas: NonNull<SkCanvas<'_>>) -> Result<(), crate::RasterError> {
        // maybeShowTextBlitCoverage
        if kSkShowTextBlitCoverage {
            let mut paint = SkPaint::default();
            paint.setColor(0x3300FF00);
            paint.setStyle(crate::src::core::SkPaint::Style::kFill_Style);
            unsafe { SkCanvas::drawRect_raw(canvas, &self.onGetBounds(), &paint) }?;
        }
        let context = unsafe { self.fSelf.as_ref() };
        unsafe { context.drawCOLRGlyph(self.fGlyphId, context.fBase.getRec().fForegroundColor, canvas) }?;
        Ok(())
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:1185
const kForegroundColorPaletteIndex: u16 = 0xFFFF;

// Source: src/ports/SkTypeface_fontations.cpp:1187-1212
fn populateStopsAndColors(
    dest_stops: &mut Vec<f32>,
    dest_colors: &mut Vec<SkColor4f>,
    palette: &[u32],
    foregroundColor: u32,
    color_stops: &mut BridgeColorStops<'_>,
) {
    debug_assert!(dest_stops.is_empty());
    debug_assert!(dest_colors.is_empty());
    let num_color_stops = fontations_ffi::num_color_stops(color_stops);
    dest_stops.reserve(num_color_stops);
    dest_colors.reserve(num_color_stops);

    let mut color_stop = ColorStop::default();
    while fontations_ffi::next_color_stop(color_stops, &mut color_stop) {
        dest_stops.push(color_stop.stop);
        let mut dest_color = if color_stop.palette_index == kForegroundColorPaletteIndex {
            SkColor4f::FromColor(foregroundColor)
        } else if usize::from(color_stop.palette_index) >= palette.len() {
            SkColors::kMagenta
        } else {
            SkColor4f::FromColor(palette[usize::from(color_stop.palette_index)])
        };
        dest_color.fA *= color_stop.alpha;
        dest_colors.push(dest_color);
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:1214-1231
fn lerpSkColor(c0: SkColor4f, c1: SkColor4f, t: f32) -> SkColor4f {
    // Due to the floating point calculation in the caller, when interpolating between very
    // narrow stops, we may get values outside the interpolation range, guard against these.
    if t < 0.0 {
        return c0;
    }
    if t > 1.0 {
        return c1;
    }

    let mut l = c0;
    for i in 0..4 {
        l.vec_mut()[i] = c0.vec()[i] + (c1.vec()[i] - c0.vec()[i]) * t;
    }
    l
}

// Source: src/ports/SkTypeface_fontations.cpp:1233-1233
#[derive(Clone, Copy, PartialEq, Eq)]
enum TruncateStops {
    TruncateStart,
    TruncateEnd,
}

// Source: src/ports/SkTypeface_fontations.cpp:1235-1265
// Truncate a vector of color stops at a previously computed stop position and insert at that
// position the color interpolated between the surrounding stops.
fn truncateToStopInterpolating(
    zeroRadiusStop: f32,
    colors: &mut Vec<SkColor4f>,
    stops: &mut Vec<f32>,
    truncateStops: TruncateStops,
) {
    if stops.len() <= 1 || zeroRadiusStop < stops[0] || stops[stops.len() - 1] < zeroRadiusStop {
        return;
    }

    let afterIndex = if truncateStops == TruncateStops::TruncateStart {
        // std::lower_bound
        stops.partition_point(|stop| *stop < zeroRadiusStop)
    } else {
        // std::upper_bound
        stops.partition_point(|stop| *stop <= zeroRadiusStop)
    };
    // The source indexes stops[afterIndex - 1] and stops[afterIndex] unchecked; keep both
    // in range where the bound lands on the first or past the last stop.
    let afterIndex = afterIndex.clamp(1, stops.len() - 1);

    let t = (zeroRadiusStop - stops[afterIndex - 1]) / (stops[afterIndex] - stops[afterIndex - 1]);
    let lerpColor = lerpSkColor(colors[afterIndex - 1], colors[afterIndex], t);

    if truncateStops == TruncateStops::TruncateStart {
        stops.drain(0..afterIndex);
        colors.drain(0..afterIndex);
        stops.insert(0, 0.0);
        colors.insert(0, lerpColor);
    } else {
        stops.truncate(afterIndex);
        colors.truncate(afterIndex);
        stops.push(1.0);
        colors.push(lerpColor);
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:1267-1329
// https://learn.microsoft.com/en-us/typography/opentype/spec/colr#format-32-paintcomposite
fn ToSkBlendMode(colrV1CompositeMode: u16) -> SkBlendMode {
    match colrV1CompositeMode {
        0 => SkBlendMode::kClear,
        1 => SkBlendMode::kSrc,
        2 => SkBlendMode::kDst,
        3 => SkBlendMode::kSrcOver,
        4 => SkBlendMode::kDstOver,
        5 => SkBlendMode::kSrcIn,
        6 => SkBlendMode::kDstIn,
        7 => SkBlendMode::kSrcOut,
        8 => SkBlendMode::kDstOut,
        9 => SkBlendMode::kSrcATop,
        10 => SkBlendMode::kDstATop,
        11 => SkBlendMode::kXor,
        12 => SkBlendMode::kPlus,
        13 => SkBlendMode::kScreen,
        14 => SkBlendMode::kOverlay,
        15 => SkBlendMode::kDarken,
        16 => SkBlendMode::kLighten,
        17 => SkBlendMode::kColorDodge,
        18 => SkBlendMode::kColorBurn,
        19 => SkBlendMode::kHardLight,
        20 => SkBlendMode::kSoftLight,
        21 => SkBlendMode::kDifference,
        22 => SkBlendMode::kExclusion,
        23 => SkBlendMode::kMultiply,
        24 => SkBlendMode::kHue,
        25 => SkBlendMode::kSaturation,
        26 => SkBlendMode::kColor,
        27 => SkBlendMode::kLuminosity,
        _ => SkBlendMode::kDst,
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:1331-1340
fn ToSkTileMode(extendMode: u8) -> SkTileMode {
    match extendMode {
        1 => SkTileMode::kRepeat,
        2 => SkTileMode::kMirror,
        _ => SkTileMode::kClamp,
    }
}

// Source: src/ports/SkTypeface_fontations.cpp:1437-1439 (and 1594-1596,
// 1654-1656): COLR gradients interpolate unpremultiplied in sRGB.
fn colrGradient<'a>(colors: &'a [SkColor4f], stops: &'a [f32], tileMode: SkTileMode) -> SkGradient<'a> {
    SkGradient::new(
        Colors::new(colors, stops, tileMode, None),
        Interpolation {
            fInPremul: InPremul::kNo,
            fColorSpace: GradientColorSpace::kSRGB,
            fHueMethod: HueMethod::kShorter,
        },
    )
}

const SK_ColorBLACK: u32 = 0xFF000000;
const SK_ColorTRANSPARENT: u32 = 0x00000000;

// Source: src/ports/SkTypeface_fontations_priv.h:48-123 and
// src/ports/SkTypeface_fontations.cpp:1343-1692 (sk_fontations::ColorPainter).
// The source's void canvas calls cannot fail; Rechrom's raster calls return a
// RasterError, so the first one is kept in fResult for drawCOLRGlyph to report.
struct ColorPainter<'a, 'c> {
    fScalerContext: &'a SkFontationsScalerContext,
    fCanvas: NonNull<SkCanvas<'c>>,
    fPalette: &'a [u32],
    fForegroundColor: u32,
    fAntialias: bool,
    fUpem: u16,
    fResult: Option<crate::RasterError>,
}

impl<'a, 'c> ColorPainter<'a, 'c> {
    // Source: src/ports/SkTypeface_fontations.cpp:1343-1354
    fn new(
        scaler_context: &'a SkFontationsScalerContext,
        canvas: NonNull<SkCanvas<'c>>,
        palette: &'a [u32],
        foregroundColor: u32,
        antialias: bool,
        upem: u16,
    ) -> Self {
        Self {
            fScalerContext: scaler_context,
            fCanvas: canvas,
            fPalette: palette,
            fForegroundColor: foregroundColor,
            fAntialias: antialias,
            fUpem: upem,
            fResult: None,
        }
    }

    /// The canvas drawCOLRGlyph lends for the whole traversal.
    fn canvas(&mut self) -> Pin<&mut SkCanvas<'c>> {
        unsafe { Pin::new_unchecked(&mut *self.fCanvas.as_ptr()) }
    }

    fn record(&mut self, result: Result<(), crate::RasterError>) {
        if let Err(error) = result {
            if self.fResult.is_none() {
                self.fResult = Some(error);
            }
        }
    }

    fn drawPaint(&mut self, paint: &SkPaint) {
        let result = unsafe { SkCanvas::drawPaint_raw(self.fCanvas, paint) };
        self.record(result);
    }

    fn drawPath(&mut self, path: &SkPath, paint: &SkPaint) {
        let result = unsafe { SkCanvas::drawPath_raw(self.fCanvas, path, paint) };
        self.record(result);
    }

    fn restore(&mut self) {
        let result = unsafe { SkCanvas::restore_raw(self.fCanvas) };
        self.record(result);
    }

    fn unhintedPath(&self, glyph_id: u16) -> Option<SkPath> {
        let mut scalerMetrics = BridgeScalerMetrics::default();
        self.fScalerContext.generatePathForGlyphId(
            glyph_id,
            f32::from(self.fUpem),
            &*unsafe { fontations_ffi::no_hinting_instance() },
            &mut scalerMetrics,
        )
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1380-1393
    fn configure_solid_paint(&self, palette_index: u16, alpha: f32, paint: &mut SkPaint) {
        paint.setAntiAlias(self.fAntialias);
        let mut color = if palette_index == kForegroundColorPaletteIndex {
            SkColor4f::FromColor(self.fForegroundColor)
        } else if usize::from(palette_index) >= self.fPalette.len() {
            SkColors::kMagenta
        } else {
            SkColor4f::FromColor(self.fPalette[usize::from(palette_index)])
        };
        color.fA *= alpha;
        paint.setShader(None);
        paint.setColor4f(&color, None);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1412-1446
    fn configure_linear_paint(
        &mut self,
        linear_params: &FillLinearParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
        paint: &mut SkPaint,
        paintTransform: Option<&SkMatrix>,
    ) {
        paint.setAntiAlias(self.fAntialias);

        let mut stops: Vec<f32> = Vec::new();
        let mut colors: Vec<SkColor4f> = Vec::new();

        populateStopsAndColors(&mut stops, &mut colors, self.fPalette, self.fForegroundColor, bridge_stops);

        if stops.len() == 1 {
            paint.setColor4f(&colors[0], None);
            return;
        }

        let linePositions = [
            SkPoint::make(linear_params.x0, -linear_params.y0),
            SkPoint::make(linear_params.x1, -linear_params.y1),
        ];
        let tileMode = ToSkTileMode(extend_mode);

        let shader = LinearGradient(
            Some(&linePositions),
            &colrGradient(&colors, &stops, tileMode),
            paintTransform,
        );

        debug_assert!(shader.is_some());
        // An opaque color is needed to ensure the gradient is not modulated by alpha.
        paint.setColor(SK_ColorBLACK);
        paint.setShader(shader);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1474-1598
    fn configure_radial_paint(
        &mut self,
        fill_radial_params: &FillRadialParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
        paint: &mut SkPaint,
        paintTransform: Option<&SkMatrix>,
    ) {
        paint.setAntiAlias(self.fAntialias);

        let mut start = SkPoint::make(fill_radial_params.x0, -fill_radial_params.y0);
        let mut end = SkPoint::make(fill_radial_params.x1, -fill_radial_params.y1);

        let mut startRadius = fill_radial_params.r0;
        let mut endRadius = fill_radial_params.r1;

        let mut stops: Vec<f32> = Vec::new();
        let mut colors: Vec<SkColor4f> = Vec::new();

        populateStopsAndColors(&mut stops, &mut colors, self.fPalette, self.fForegroundColor, bridge_stops);

        // Draw single color if there's only one stop.
        if stops.len() == 1 {
            paint.setColor4f(&colors[0], None);
            self.drawPaint(paint);
            return;
        }

        let tileMode = ToSkTileMode(extend_mode);

        // For negative radii, interpolation is needed to prepare parameters suitable
        // for invoking the shader. Implementation below as resolution discussed in
        // https://github.com/googlefonts/colr-gradients-spec/issues/367.
        // Truncate to manually interpolated color for tile mode clamp, otherwise
        // calculate positive projected circles.
        if startRadius < 0.0 || endRadius < 0.0 {
            if startRadius == endRadius && startRadius < 0.0 {
                paint.setColor(SK_ColorTRANSPARENT);
                // return true;
                return;
            }

            if tileMode == SkTileMode::kClamp {
                let startToEnd = end - start;
                let radiusDiff = endRadius - startRadius;
                let mut zeroRadiusStop = 0.0f32;
                let mut truncateSide = TruncateStops::TruncateStart;
                if startRadius < 0.0 {
                    truncateSide = TruncateStops::TruncateStart;

                    // Compute color stop position where radius is = 0.  After the scaling
                    // of stop positions to the normal 0,1 range that we have done above,
                    // the size of the radius as a function of the color stops is: r(x) = r0
                    // + x*(r1-r0) Solving this function for r(x) = 0, we get: x = -r0 /
                    // (r1-r0)
                    zeroRadiusStop = -startRadius / (endRadius - startRadius);
                    startRadius = 0.0;
                    let mut startEndDiff = end - start;
                    startEndDiff.scale(zeroRadiusStop);
                    start = start + startEndDiff;
                }

                if endRadius < 0.0 {
                    truncateSide = TruncateStops::TruncateEnd;
                    zeroRadiusStop = -startRadius / (endRadius - startRadius);
                    endRadius = 0.0;
                    let mut startEndDiff = end - start;
                    startEndDiff.scale(1.0 - zeroRadiusStop);
                    end = end - startEndDiff;
                }

                if !(startRadius == 0.0 && endRadius == 0.0) {
                    truncateToStopInterpolating(zeroRadiusStop, &mut colors, &mut stops, truncateSide);
                } else {
                    // If both radii have become negative and where clamped to 0, we need to
                    // produce a single color cone, otherwise the shader colors the whole
                    // plane in a single color when two radii are specified as 0.
                    if radiusDiff > 0.0 {
                        end = start + startToEnd;
                        endRadius = radiusDiff;
                        colors.drain(0..colors.len() - 1);
                        stops.drain(0..stops.len() - 1);
                    } else {
                        start -= startToEnd;
                        startRadius = -radiusDiff;
                        colors.truncate(1);
                        stops.truncate(1);
                    }
                }
            } else if startRadius < 0.0 || endRadius < 0.0 {
                let roundIntegerMultiple = |factorZeroCrossing: f32, tileMode: SkTileMode| -> i32 {
                    let mut roundedMultiple = if factorZeroCrossing > 0.0 {
                        factorZeroCrossing.ceil() as i32
                    } else {
                        (factorZeroCrossing.floor() - 1.0) as i32
                    };
                    if tileMode == SkTileMode::kMirror && roundedMultiple % 2 != 0 {
                        roundedMultiple += if roundedMultiple < 0 { -1 } else { 1 };
                    }
                    roundedMultiple
                };

                let mut startToEnd = end - start;
                let radiusDiff = endRadius - startRadius;
                let factorZeroCrossing = startRadius / (startRadius - endRadius);
                let inRange = 0.0 <= factorZeroCrossing && factorZeroCrossing <= 1.0;
                let direction = if inRange && radiusDiff < 0.0 { -1.0f32 } else { 1.0f32 };
                let circleProjectionFactor =
                    roundIntegerMultiple(factorZeroCrossing * direction, tileMode) as f32;
                startToEnd.scale(circleProjectionFactor);
                startRadius += circleProjectionFactor * radiusDiff;
                endRadius += circleProjectionFactor * radiusDiff;
                start += startToEnd;
                end += startToEnd;
            }
        }

        // An opaque color is needed to ensure the gradient is not modulated by alpha.
        paint.setColor(SK_ColorBLACK);

        paint.setShader(TwoPointConicalGradient(
            start,
            startRadius,
            end,
            endRadius,
            &colrGradient(&colors, &stops, tileMode),
            paintTransform,
        ));
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1626-1658
    fn configure_sweep_paint(
        &mut self,
        sweep_params: &FillSweepParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
        paint: &mut SkPaint,
        paintTransform: Option<&SkMatrix>,
    ) {
        paint.setAntiAlias(self.fAntialias);

        let center = SkPoint::make(sweep_params.x0, -sweep_params.y0);

        let mut stops: Vec<f32> = Vec::new();
        let mut colors: Vec<SkColor4f> = Vec::new();

        populateStopsAndColors(&mut stops, &mut colors, self.fPalette, self.fForegroundColor, bridge_stops);

        if stops.len() == 1 {
            paint.setColor4f(&colors[0], None);
            self.drawPaint(paint);
            return;
        }

        // An opaque color is needed to ensure the gradient is not modulated by alpha.
        paint.setColor(SK_ColorBLACK);
        let tileMode = ToSkTileMode(extend_mode);

        paint.setColor(SK_ColorBLACK);
        paint.setShader(SweepGradient(
            center,
            sweep_params.start_angle,
            sweep_params.end_angle,
            &colrGradient(&colors, &stops, tileMode),
            paintTransform,
        ));
    }
}

impl ColorPainterWrapper for ColorPainter<'_, '_> {
    // Source: src/ports/SkTypeface_fontations_priv.h:59-59
    fn is_bounds_mode(&mut self) -> bool {
        false
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1356-1359
    fn push_transform(&mut self, transform_arg: &FfiTransform) {
        unsafe {
            self.canvas().save();
            self.canvas().concat(&SkMatrixFromFontationsTransform(transform_arg));
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1361-1361
    fn pop_transform(&mut self) {
        self.restore();
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1363-1370
    fn push_clip_glyph(&mut self, glyph_id: u16) {
        unsafe { self.canvas().save() };
        let path = self.unhintedPath(glyph_id).unwrap_or_default();
        let antialias = self.fAntialias;
        unsafe { self.canvas().clipPath_intersect(&path, antialias) };
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1372-1376
    fn push_clip_rectangle(&mut self, x_min: f32, y_min: f32, x_max: f32, y_max: f32) {
        unsafe { self.canvas().save() };
        let clipRect = SkRect::MakeLTRB(x_min, -y_min, x_max, -y_max);
        let antialias = self.fAntialias;
        unsafe { self.canvas().clipRect_intersect(&clipRect, antialias) };
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1378-1378
    fn pop_clip(&mut self) {
        self.restore();
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1395-1399
    fn fill_solid(&mut self, palette_index: u16, alpha: f32) {
        let mut paint = SkPaint::default();
        self.configure_solid_paint(palette_index, alpha, &mut paint);
        self.drawPaint(&paint);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1448-1456
    fn fill_linear(
        &mut self,
        linear_params: &FillLinearParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
    ) {
        let mut paint = SkPaint::default();

        self.configure_linear_paint(linear_params, bridge_stops, extend_mode, &mut paint, None);

        self.drawPaint(&paint);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1600-1608
    fn fill_radial(
        &mut self,
        fill_radial_params: &FillRadialParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
    ) {
        let mut paint = SkPaint::default();

        self.configure_radial_paint(fill_radial_params, bridge_stops, extend_mode, &mut paint, None);

        self.drawPaint(&paint);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1660-1668
    fn fill_sweep(
        &mut self,
        sweep_params: &FillSweepParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
    ) {
        let mut paint = SkPaint::default();

        self.configure_sweep_paint(sweep_params, bridge_stops, extend_mode, &mut paint, None);

        self.drawPaint(&paint);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1401-1410
    fn fill_glyph_solid(&mut self, glyph_id: u16, palette_index: u16, alpha: f32) {
        if let Some(path) = self.unhintedPath(glyph_id) {
            let mut paint = SkPaint::default();
            self.configure_solid_paint(palette_index, alpha, &mut paint);
            self.drawPath(&path, &paint);
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1458-1472
    fn fill_glyph_linear(
        &mut self,
        glyph_id: u16,
        transform: &FfiTransform,
        linear_params: &FillLinearParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
    ) {
        if let Some(path) = self.unhintedPath(glyph_id) {
            let mut paint = SkPaint::default();
            let paintTransform = SkMatrixFromFontationsTransform(transform);
            self.configure_linear_paint(linear_params, bridge_stops, extend_mode, &mut paint, Some(&paintTransform));
            self.drawPath(&path, &paint);
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1610-1624
    fn fill_glyph_radial(
        &mut self,
        glyph_id: u16,
        transform: &FfiTransform,
        fill_radial_params: &FillRadialParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
    ) {
        if let Some(path) = self.unhintedPath(glyph_id) {
            let mut paint = SkPaint::default();
            let paintTransform = SkMatrixFromFontationsTransform(transform);
            self.configure_radial_paint(
                fill_radial_params,
                bridge_stops,
                extend_mode,
                &mut paint,
                Some(&paintTransform),
            );
            self.drawPath(&path, &paint);
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1670-1684
    fn fill_glyph_sweep(
        &mut self,
        glyph_id: u16,
        transform: &FfiTransform,
        sweep_params: &FillSweepParams,
        bridge_stops: &mut BridgeColorStops<'_>,
        extend_mode: u8,
    ) {
        if let Some(path) = self.unhintedPath(glyph_id) {
            let mut paint = SkPaint::default();
            let paintTransform = SkMatrixFromFontationsTransform(transform);
            self.configure_sweep_paint(sweep_params, bridge_stops, extend_mode, &mut paint, Some(&paintTransform));
            self.drawPath(&path, &paint);
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1686-1690
    fn push_layer(&mut self, compositeMode: u8) {
        let mut paint = SkPaint::default();
        paint.setBlendMode(ToSkBlendMode(u16::from(compositeMode)));
        let result = unsafe { self.canvas().saveLayer_bounds(None, Some(&paint)) }.map(|_| ());
        self.record(result);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1692-1692
    fn pop_layer(&mut self) {
        self.restore();
    }
}

// Source: src/ports/SkTypeface_fontations_priv.h:125-183 and
// src/ports/SkTypeface_fontations.cpp:1694-1759 (sk_fontations::BoundsPainter):
// tracks transforms and clips to compute a bounding box without drawing pixels.
struct BoundsPainter<'a> {
    fScalerContext: &'a SkFontationsScalerContext,
    fMatrixStack: Vec<SkMatrix>,
    fUpem: u16,
    fBounds: SkRect,
}

impl<'a> BoundsPainter<'a> {
    // Source: src/ports/SkTypeface_fontations.cpp:1694-1700
    fn new(scaler_context: &'a SkFontationsScalerContext, initialTransfom: SkMatrix, upem: u16) -> Self {
        Self {
            fScalerContext: scaler_context,
            fMatrixStack: vec![initialTransfom],
            fUpem: upem,
            fBounds: SkRect::MakeEmpty(),
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1702-1702
    fn getBoundingBox(&self) -> SkRect {
        self.fBounds
    }

    fn top(&self) -> &SkMatrix {
        self.fMatrixStack.last().expect("BoundsPainter keeps its initial transform")
    }
}

impl ColorPainterWrapper for BoundsPainter<'_> {
    // Source: src/ports/SkTypeface_fontations_priv.h:136-136
    fn is_bounds_mode(&mut self) -> bool {
        true
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1705-1709
    fn push_transform(&mut self, transform_arg: &FfiTransform) {
        let mut newTop = self.top().clone();
        newTop.preConcat(&SkMatrixFromFontationsTransform(transform_arg));
        self.fMatrixStack.push(newTop);
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1710-1712
    fn pop_transform(&mut self) {
        self.fMatrixStack.pop();
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1714-1723
    fn push_clip_glyph(&mut self, glyph_id: u16) {
        let mut scalerMetrics = BridgeScalerMetrics::default();
        if let Some(path) = self.fScalerContext.generatePathForGlyphId(
            glyph_id,
            f32::from(self.fUpem),
            &*unsafe { fontations_ffi::no_hinting_instance() },
            &mut scalerMetrics,
        ) {
            if let Some(newpath) = path.tryMakeTransform(self.top()) {
                let bounds = *newpath.getBounds();
                self.fBounds.join(&bounds);
            }
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:1725-1728
    fn push_clip_rectangle(&mut self, x_min: f32, y_min: f32, x_max: f32, y_max: f32) {
        let clipRect = SkRect::MakeLTRB(x_min, -y_min, x_max, -y_max);
        let mapped = self.top().mapRect_value(&clipRect);
        self.fBounds.join(&mapped);
    }

    // Source: src/ports/SkTypeface_fontations_priv.h:141-156 (empty overrides)
    fn pop_clip(&mut self) {}
    fn fill_solid(&mut self, _palette_index: u16, _alpha: f32) {}
    fn fill_radial(&mut self, _: &FillRadialParams, _: &mut BridgeColorStops<'_>, _: u8) {}
    fn fill_linear(&mut self, _: &FillLinearParams, _: &mut BridgeColorStops<'_>, _: u8) {}
    fn fill_sweep(&mut self, _: &FillSweepParams, _: &mut BridgeColorStops<'_>, _: u8) {}
    fn push_layer(&mut self, _: u8) {}
    fn pop_layer(&mut self) {}

    // Source: src/ports/SkTypeface_fontations.cpp:1730-1759: stubs for the
    // optimized calls forward to push_clip_glyph(), as only the bounds matter.
    fn fill_glyph_solid(&mut self, glyph_id: u16, _: u16, _: f32) {
        self.push_clip_glyph(glyph_id);
        self.pop_clip();
    }
    fn fill_glyph_radial(
        &mut self,
        glyph_id: u16,
        _: &FfiTransform,
        _: &FillRadialParams,
        _: &mut BridgeColorStops<'_>,
        _: u8,
    ) {
        self.push_clip_glyph(glyph_id);
        self.pop_clip();
    }
    fn fill_glyph_linear(
        &mut self,
        glyph_id: u16,
        _: &FfiTransform,
        _: &FillLinearParams,
        _: &mut BridgeColorStops<'_>,
        _: u8,
    ) {
        self.push_clip_glyph(glyph_id);
        self.pop_clip();
    }
    fn fill_glyph_sweep(
        &mut self,
        glyph_id: u16,
        _: &FfiTransform,
        _: &FillSweepParams,
        _: &mut BridgeColorStops<'_>,
        _: u8,
    ) {
        self.push_clip_glyph(glyph_id);
        self.pop_clip();
    }
}

impl crate::src::core::SkScalerContext::SkScalerContextVirtual for SkFontationsScalerContext {
    fn base(&self) -> &SkScalerContext {
        &self.fBase
    }
    fn base_mut(&mut self) -> &mut SkScalerContext {
        &mut self.fBase
    }

    // Source: src/ports/SkTypeface_fontations.cpp:527-720 (outline and COLR
    // branches; the embedded-bitmap branch awaits bitmap.rs, so has_bitmap_glyph
    // stays false).
    unsafe fn generateMetrics(
        &mut self,
        glyph: &SkGlyph,
        _alloc: &mut crate::src::core::SkArenaAlloc::SkArenaAlloc,
    ) -> GlyphMetrics {
        let mut mx = GlyphMetrics::new(glyph.maskFormat());

        let real = self.real();
        let mut has_colrv1_glyph = false;
        let mut has_colrv0_glyph = false;
        if fontations_ffi::has_any_color_table(real.getBridgeFontRef()) {
            has_colrv1_glyph = fontations_ffi::has_colrv1_glyph(real.getBridgeFontRef(), glyph.getGlyphID());
            has_colrv0_glyph = fontations_ffi::has_colrv0_glyph(real.getBridgeFontRef(), glyph.getGlyphID());
        }

        // Local overrides for color fonts etc. may alter the request for linear metrics.
        let mut doLinearMetrics = self.fDoLinearMetrics;

        if has_colrv0_glyph || has_colrv1_glyph {
            // We prefer color vector glyphs, and hinting is disabled for those.
            doLinearMetrics = true;
        }

        let mut x_advance = fontations_ffi::unhinted_advance_width_or_zero(
            real.getBridgeFontRef(),
            self.fScale.fY,
            real.getBridgeNormalizedCoords(),
            glyph.getGlyphID(),
        );
        if !doLinearMetrics {
            let mut scalerMetrics = BridgeScalerMetrics::default();
            if let Some(generatedPath) = self.generatePathImpl(glyph.getGlyphID(), &mut scalerMetrics) {
                mx.generatedPath = Some(generatedPath);

                if scalerMetrics.has_adjusted_advance {
                    // FreeType rounds the advance to full pixels when in hinting modes.
                    // Match FreeType and round here.
                    let hinted_advance = scalerMetrics.adjusted_advance.round();
                    // TODO(drott): Remove this workaround for fontations returning 0
                    // for a space glyph without contours, compare
                    // https://github.com/googlefonts/fontations/issues/905
                    if hinted_advance != x_advance && hinted_advance != 0.0 {
                        x_advance = hinted_advance;
                    }
                }
            }
        }
        mx.advance = self.fRemainingMatrix.mapPoint(SkPoint::make(x_advance, 0.0));

        if has_colrv1_glyph || has_colrv0_glyph {
            mx.extraBits = if has_colrv1_glyph { ScalerContextBits::COLRv1 } else { ScalerContextBits::COLRv0 };
            mx.maskFormat = Format::kARGB32_Format;
            mx.neverRequestPath = true;

            let mut clipBox = ClipBox::default();
            if has_colrv1_glyph
                && fontations_ffi::get_colrv1_clip_box(
                    real.getBridgeFontRef(),
                    real.getBridgeNormalizedCoords(),
                    glyph.getGlyphID(),
                    self.fScale.fY,
                    &mut clipBox,
                )
            {
                // Flip y.
                let mut boundsRect = SkRect::MakeLTRB(clipBox.x_min, -clipBox.y_max, clipBox.x_max, -clipBox.y_min);

                if !self.fRemainingMatrix.isIdentity() {
                    boundsRect = self.fRemainingMatrix.mapRect_value(&boundsRect);
                }

                boundsRect.roundOutRectTo(&mut mx.bounds);
            } else {
                let upem = fontations_ffi::units_per_em_or_zero(real.getBridgeFontRef());
                if upem == 0 {
                    mx.bounds = SkRect::MakeEmpty();
                } else {
                    let mut fullTransform = self.fBase.getRec().get_single_matrix();
                    fullTransform.preScale(1.0 / f32::from(upem), 1.0 / f32::from(upem));

                    let mut boundsPainter = BoundsPainter::new(&*self, fullTransform, upem);
                    let result = fontations_ffi::draw_colr_glyph(
                        real.getBridgeFontRef(),
                        real.getBridgeNormalizedCoords(),
                        glyph.getGlyphID(),
                        &mut boundsPainter,
                    );
                    if result {
                        boundsPainter.getBoundingBox().roundOutRectTo(&mut mx.bounds);
                    } else {
                        mx.bounds = SkRect::MakeEmpty();
                    }
                }
            }
        } else {
            mx.extraBits = ScalerContextBits::PATH;
            mx.computeFromPath = true;
        }
        mx
    }

    // Source: src/ports/SkTypeface_fontations.cpp:802-829 (the BITMAP branch
    // awaits bitmap.rs; generateMetrics never assigns it).
    unsafe fn generateImage(&mut self, glyph: &SkGlyph, imageBuffer: *mut c_void) {
        let format = glyph.extraBits();
        if format == ScalerContextBits::PATH {
            let _ = unsafe { self.fBase.generateImageFromPath(glyph, imageBuffer) };
        } else if format == ScalerContextBits::COLRv1 || format == ScalerContextBits::COLRv0 {
            debug_assert!(glyph.maskFormat() == Format::kARGB32_Format);
            // SkBitmap::installPixels(N32 premul, imageBuffer, rowBytes) + SkCanvas(dstBitmap).
            let Some(mut canvas) = (unsafe {
                SkCanvas::MakeRasterDirectN32(glyph.width(), glyph.height(), imageBuffer.cast(), glyph.rowBytes())
            }) else {
                return;
            };
            let raw = unsafe { NonNull::from(canvas.as_mut().get_unchecked_mut()) };
            let clear = if kSkShowTextBlitCoverage { 0x33FF0000 } else { 0 /* SK_ColorTRANSPARENT */ };
            if unsafe { SkCanvas::clear_raw(raw, clear) }.is_err() {
                return;
            }
            unsafe { canvas.as_mut().translate(-glyph.left() as f32, -glyph.top() as f32) };

            let _ = unsafe { self.drawCOLRGlyph(glyph.getGlyphID(), self.fBase.getRec().fForegroundColor, raw) };
        } else {
            panic!("Bad format");
        }
    }

    // Source: src/ports/SkTypeface_fontations.cpp:875-904
    unsafe fn generateDrawable(&mut self, glyph: &SkGlyph) -> sk_sp<dyn SkDrawable> {
        let format = glyph.extraBits();
        if format == ScalerContextBits::COLRv1 || format == ScalerContextBits::COLRv0 {
            let owner: Box<dyn SkDrawable> = Box::new(ColrGlyphDrawable {
                fSelf: NonNull::from(&*self),
                fGlyphId: glyph.getGlyphID(),
                fGlyphRect: glyph.rect(),
                inherited: SkDrawableState::new(),
                fRefCnt: SkRefCnt::new(),
            });
            return unsafe { sk_sp::from_raw(Box::into_raw(owner)) };
        }
        sk_sp::default()
    }

    // Source: src/ports/SkTypeface_fontations.cpp:845-851
    // For hinted glyphs, generateMetrics provides a shortcut to set a generated path on
    // SkGlyph - so this method will not be called when a path has already been set.
    unsafe fn generatePath(&mut self, glyph: &SkGlyph) -> Option<GeneratedPath> {
        debug_assert_eq!(glyph.extraBits(), ScalerContextBits::PATH);
        let mut scalerMetrics = BridgeScalerMetrics::default();
        self.generatePathImpl(glyph.getGlyphID(), &mut scalerMetrics)
    }

    // Source: src/ports/SkTypeface_fontations.cpp:906-964
    unsafe fn generateFontMetrics(&mut self, out_metrics: &mut SkFontMetrics) {
        let real = self.real();
        let metrics =
            fontations_ffi::get_skia_metrics(real.getBridgeFontRef(), self.fScale.fY, real.getBridgeNormalizedCoords());
        out_metrics.fTop = -metrics.top;
        out_metrics.fAscent = -metrics.ascent;
        out_metrics.fDescent = -metrics.descent;
        out_metrics.fBottom = -metrics.bottom;
        out_metrics.fLeading = metrics.leading;
        out_metrics.fAvgCharWidth = metrics.avg_char_width;
        out_metrics.fMaxCharWidth = metrics.max_char_width;
        out_metrics.fXMin = metrics.x_min;
        out_metrics.fXMax = metrics.x_max;
        out_metrics.fXHeight = -metrics.x_height;
        out_metrics.fCapHeight = -metrics.cap_height;
        out_metrics.fFlags = 0;

        // Cap height synthesis.
        if out_metrics.fCapHeight == 0.0 {
            out_metrics.fCapHeight = self.getContourHeightForLetter('H' as i32).unwrap_or(metrics.ascent);
        }

        if out_metrics.fXHeight == 0.0 {
            out_metrics.fXHeight = self.getContourHeightForLetter('x' as i32).unwrap_or(metrics.ascent);
        }

        if fontations_ffi::table_data(real.getBridgeFontRef(), SkSetFourByteTag(b'f', b'v', b'a', b'r'), 0, &mut []) != 0 {
            out_metrics.fFlags |= SkFontMetrics::kBoundsInvalid_Flag;
        }
        let setMetric = |dstMetric: &mut f32, srcMetric: f32, flags: &mut u32, flag: u32| {
            if srcMetric.is_nan() {
                *dstMetric = 0.0;
            } else {
                *dstMetric = srcMetric;
                *flags |= flag;
            }
        };
        setMetric(
            &mut out_metrics.fUnderlinePosition,
            -metrics.underline_position,
            &mut out_metrics.fFlags,
            SkFontMetrics::kUnderlinePositionIsValid_Flag,
        );
        setMetric(
            &mut out_metrics.fUnderlineThickness,
            metrics.underline_thickness,
            &mut out_metrics.fFlags,
            SkFontMetrics::kUnderlineThicknessIsValid_Flag,
        );

        setMetric(
            &mut out_metrics.fStrikeoutPosition,
            -metrics.strikeout_position,
            &mut out_metrics.fFlags,
            SkFontMetrics::kStrikeoutPositionIsValid_Flag,
        );
        setMetric(
            &mut out_metrics.fStrikeoutThickness,
            metrics.strikeout_thickness,
            &mut out_metrics.fFlags,
            SkFontMetrics::kStrikeoutThicknessIsValid_Flag,
        );
    }
}
