//! Translation of src/ports/SkTypeface_win_dw.h and SkTypeface_win_dw.cpp
//! (Skia cacf77bdba7b): DWriteFontTypeface, the Windows SkTypeface backed by
//! an IDWriteFontFace, and its stream-backed construction
//! (DWriteFontTypeface::MakeFromStream with the StreamFontFileLoader /
//! StreamFontFileEnumerator / StreamFontCollectionLoader custom collection).
//!
//! Chromium creates every Windows SkTypeface through Skia's DirectWrite font
//! manager (skia/ext/font_utils.cc fontmgr_factory -> SkFontMgr_New_
//! DirectWrite); web fonts reach this file through SkFontMgr::makeFromData
//! (third_party/blink/renderer/platform/fonts/web_font_typeface_factory.cc
//! MakeTypefaceDefaultFontMgr) -> SkFontMgr_DirectWrite::onMakeFromStreamIndex
//! -> MakeFromStream. Rechrom's raster receives every face (system and web)
//! as the selected face's bytes, so it builds each typeface through that same
//! stream path (`MakeFromData`).
//!
//! Color glyph palettes (initializePalette, fPalette, fDWPalette) feed only the
//! COLR/COLRv1/SVG/PNG glyph paths of SkScalerContext_win_dw.cpp, which are
//! not mapped yet (see that file); the requested palette is retained for
//! cloning and font descriptors.
#![cfg(windows)]

use crate::include::core::SkFontArguments::{Coordinate, PaletteOverride, SkFontArguments};
use crate::include::core::SkFontParameters::Axis;
use crate::include::core::SkFontStyle::{SkFontStyle, Slant};
use crate::include::core::SkFontTypes::SkFontHinting;
use crate::src::core::SkData::SkData;
use crate::src::core::SkMask::Format;
use crate::src::core::SkScalerContext::{flags, SkScalerContextRec};
use crate::src::core::SkTypeface::{LocalizedString, LocalizedStrings, SkTypeface, SkTypefaceRef, SkTypefaceVirtuals};
use crate::src::ports::SkScalerContext_win_dw::SkScalerContext_DW;
use crate::src::utils::win::SkDWrite::*;
use crate::src::utils::win::SkDWriteFontFileStream::SkDWriteFontFileStreamWrapper;
use crate::src::utils::win::SkTScopedComPtr::{
    ComInterface, SkRefComPtr, SkTScopedComPtr, BOOL, E_NOINTERFACE, E_NOT_SUFFICIENT_BUFFER,
    FAILED, GUID, HRESULT, IID_IUnknown, SK_TRACEHR, S_OK, E_FAIL,
};
use core::ffi::c_void;
use core::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

const fn SkSetFourByteTag(a: u8, b: u8, c: u8, d: u8) -> u32 {
    u32::from_be_bytes([a, b, c, d])
}

/// HRN / HRV / HRB: return on a failed HRESULT, tracing it (SkHRESULT.h).
macro_rules! hr_or {
    ($hr:expr, $msg:expr, $ret:expr) => {{
        let hr: HRESULT = $hr;
        if FAILED(hr) {
            SK_TRACEHR(hr, $msg);
            return $ret;
        }
    }};
}

// Source: src/ports/SkTypeface_win_dw.h:41-58 DWriteFontTypeface::Loaders.
/// The custom file and collection loaders a stream-backed typeface registered
/// with the factory; unregistered when the last typeface sharing them goes.
/// Rechrom also keeps the loader's font data here: it is the data the
/// registered StreamFontFileLoader serves, and what onOpenStream returns.
pub struct Loaders {
    fFactory: SkTScopedComPtr<IDWriteFactory>,
    fDWriteFontFileLoader: SkTScopedComPtr<IDWriteFontFileLoader>,
    fDWriteFontCollectionLoader: SkTScopedComPtr<IDWriteFontCollectionLoader>,
    fData: Arc<SkData>,
}

// Source: src/ports/SkTypeface_win_dw.cpp:239-252 Loaders::~Loaders.
impl Drop for Loaders {
    fn drop(&mut self) {
        // Don't return if any fail, just keep going to free up as much as possible.
        unsafe {
            let hr = self
                .fFactory
                .UnregisterFontCollectionLoader(self.fDWriteFontCollectionLoader.get());
            if FAILED(hr) {
                SK_TRACEHR(hr, "FontCollectionLoader");
            }
            let hr = self
                .fFactory
                .UnregisterFontFileLoader(self.fDWriteFontFileLoader.get());
            if FAILED(hr) {
                SK_TRACEHR(hr, "FontFileLoader");
            }
        }
    }
}

// Source: src/ports/SkTypeface_win_dw.h:39-150
// Owning fields are declared in reverse of the source's member order where
// it matters: fLoaders (reset first by weak_dispose) drops before the faces.
pub struct DWriteFontTypeface {
    fLoaders: Option<Arc<Loaders>>,
    pub fFactory: SkTScopedComPtr<IDWriteFactory>,
    pub fFactory2: SkTScopedComPtr<IDWriteFactory2>,
    pub fDWriteFontFamily: SkTScopedComPtr<IDWriteFontFamily>,
    pub fDWriteFont: SkTScopedComPtr<IDWriteFont>,
    pub fDWriteFontFace: SkTScopedComPtr<IDWriteFontFace>,
    pub fDWriteFontFace1: SkTScopedComPtr<IDWriteFontFace1>,
    pub fDWriteFontFace2: SkTScopedComPtr<IDWriteFontFace2>,
    pub fDWriteFontFace3: SkTScopedComPtr<IDWriteFontFace3>,
    pub fDWriteFontFace4: SkTScopedComPtr<IDWriteFontFace4>,
    pub fDWriteFontFace5: SkTScopedComPtr<IDWriteFontFace5>,
    pub fIsColorFont: bool,
    fRequestedPaletteEntryOverrides: Vec<PaletteOverride>,
    fRequestedPaletteIndex: i32,
}

// DirectWrite font objects are agile; the Skia-side state is immutable after
// construction, as the source relies on when sharing typefaces across threads.
unsafe impl Send for DWriteFontTypeface {}
unsafe impl Sync for DWriteFontTypeface {}

impl DWriteFontTypeface {
    // Source: src/ports/SkTypeface_win_dw.h:60
    pub const FactoryId: u32 = SkSetFourByteTag(b'd', b'w', b'r', b't');

    // Source: src/ports/SkTypeface_win_dw.cpp:39-98 GetStyle.
    pub fn GetStyle(font: Option<&IDWriteFont>, font_face: &IDWriteFontFace) -> SkFontStyle {
        unsafe {
            let mut ff3 = SkTScopedComPtr::<IDWriteFontFace3>::default();
            let _ = font_face.QueryInterface(&mut ff3);

            let mut weight;
            let mut width;
            let dw_font_style;
            if let Some(ff3) = ff3.as_ref() {
                weight = ff3.GetWeight();
                width = ff3.GetStretch();
                dw_font_style = ff3.GetStyle();
            } else if let Some(font) = font {
                weight = font.GetWeight();
                width = font.GetStretch();
                dw_font_style = font.GetStyle();
            } else {
                weight = 400;
                width = 5;
                dw_font_style = DWRITE_FONT_STYLE_NORMAL;
            }
            let mut slant = match dw_font_style {
                DWRITE_FONT_STYLE_NORMAL => Slant::kUpright_Slant,
                DWRITE_FONT_STYLE_OBLIQUE => Slant::kOblique_Slant,
                DWRITE_FONT_STYLE_ITALIC => Slant::kItalic_Slant,
                _ => {
                    debug_assert!(false);
                    Slant::kUpright_Slant
                }
            };

            (|| {
                let mut font_face5 = SkTScopedComPtr::<IDWriteFontFace5>::default();
                if FAILED(font_face.QueryInterface(&mut font_face5)) || font_face5.is_null() {
                    return;
                }
                if font_face5.HasVariations() == 0 {
                    return;
                }
                let font_axis_count = font_face5.GetFontAxisValueCount();
                let mut font_resource = SkTScopedComPtr::<IDWriteFontResource>::default();
                hr_or!(font_face5.GetFontResource(font_resource.put()), "GetFontResource", ());
                let mut font_axis_value =
                    vec![DWRITE_FONT_AXIS_VALUE::default(); font_axis_count as usize];
                hr_or!(
                    font_face5.GetFontAxisValues(font_axis_value.as_mut_ptr(), font_axis_count),
                    "GetFontAxisValues",
                    ()
                );
                for value in &font_axis_value {
                    if value.axisTag == DWRITE_FONT_AXIS_TAG_WEIGHT {
                        weight = value.value as i32;
                    }
                    if value.axisTag == DWRITE_FONT_AXIS_TAG_WIDTH {
                        width = crate::src::core::SkFontDescriptor::SkFontDescriptor::SkFontStyleWidthForWidthAxisValue(value.value);
                    }
                    if value.axisTag == DWRITE_FONT_AXIS_TAG_SLANT && slant != Slant::kItalic_Slant {
                        slant = if value.value == 0.0 {
                            Slant::kUpright_Slant
                        } else {
                            Slant::kOblique_Slant
                        };
                    }
                }
            })();
            SkFontStyle::new(weight, width, slant)
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:100-110 Make, with the
    // constructor of cpp:171-229.
    fn Make(
        factory: &IDWriteFactory,
        font_face: &IDWriteFontFace,
        font: Option<&IDWriteFont>,
        font_family: Option<&IDWriteFontFamily>,
        loaders: Option<Arc<Loaders>>,
        palette: &crate::include::core::SkFontArguments::Palette,
    ) -> SkTypefaceRef {
        let style = Self::GetStyle(font, font_face);
        let overrides = if palette.overrideCount > 0 && !palette.overrides.is_null() {
            unsafe {
                core::slice::from_raw_parts(palette.overrides, palette.overrideCount as usize)
                    .to_vec()
            }
        } else {
            Vec::new()
        };
        let mut typeface = DWriteFontTypeface {
            fLoaders: loaders,
            fFactory: SkRefComPtr(factory),
            fFactory2: SkTScopedComPtr::default(),
            fDWriteFontFamily: crate::src::utils::win::SkTScopedComPtr::SkSafeRefComPtr(font_family),
            fDWriteFont: crate::src::utils::win::SkTScopedComPtr::SkSafeRefComPtr(font),
            fDWriteFontFace: SkRefComPtr(font_face),
            fDWriteFontFace1: SkTScopedComPtr::default(),
            fDWriteFontFace2: SkTScopedComPtr::default(),
            fDWriteFontFace3: SkTScopedComPtr::default(),
            fDWriteFontFace4: SkTScopedComPtr::default(),
            fDWriteFontFace5: SkTScopedComPtr::default(),
            fIsColorFont: false,
            fRequestedPaletteEntryOverrides: overrides,
            fRequestedPaletteIndex: palette.index,
        };
        // IUnknown::QueryInterface states that if it fails, punk will be set
        // to nullptr (SkTScopedComPtr stays null on failure).
        unsafe {
            let face = &*typeface.fDWriteFontFace;
            let _ = face.QueryInterface(&mut typeface.fDWriteFontFace1);
            let _ = face.QueryInterface(&mut typeface.fDWriteFontFace2);
            let _ = face.QueryInterface(&mut typeface.fDWriteFontFace3);
            let _ = face.QueryInterface(&mut typeface.fDWriteFontFace4);
            let _ = face.QueryInterface(&mut typeface.fDWriteFontFace5);
            let _ = typeface.fFactory.QueryInterface(&mut typeface.fFactory2);
        }

        // Before FontFace3, need Font and Family for names.
        debug_assert!(
            !typeface.fDWriteFontFace3.is_null()
                || (!typeface.fDWriteFont.is_null() && !typeface.fDWriteFontFamily.is_null())
        );

        let is_fixed_pitch = typeface
            .fDWriteFontFace1
            .as_ref()
            .is_some_and(|face1| unsafe { face1.IsMonospacedFont() } != 0);
        typeface.fIsColorFont = !typeface.fFactory2.is_null()
            && typeface
                .fDWriteFontFace2
                .as_ref()
                .is_some_and(|face2| unsafe { face2.IsColorFont() } != 0);

        crate::include::core::SkRefCnt::sk_sp::new(SkTypeface::new(
            style,
            is_fixed_pitch,
            Box::new(typeface),
        ))
    }

    fn face(&self) -> &IDWriteFontFace {
        &self.fDWriteFontFace
    }

    fn family_names(&self) -> SkTScopedComPtr<IDWriteLocalizedStrings> {
        let mut family_names = SkTScopedComPtr::<IDWriteLocalizedStrings>::default();
        unsafe {
            let hr = if let Some(face3) = self.fDWriteFontFace3.as_ref() {
                face3.GetFamilyNames(family_names.put())
            } else if let Some(family) = self.fDWriteFontFamily.as_ref() {
                family.GetFamilyNames(family_names.put())
            } else {
                E_FAIL
            };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not obtain family names.");
                return SkTScopedComPtr::default();
            }
        }
        family_names
    }

    /// The bytes of the stream this typeface was made from.
    fn stream_data(&self) -> Option<&Arc<SkData>> {
        self.fLoaders.as_ref().map(|loaders| &loaders.fData)
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:1206-1316 MakeFromStream, entered
    // as SkFontMgr::makeFromData does (src/core/SkFontMgr.cpp: an
    // SkMemoryStream over the data -> onMakeFromStreamIndex -> MakeFromStream
    // with the collection index in the arguments).
    pub fn MakeFromData(data: Arc<SkData>, args: &SkFontArguments) -> Option<SkTypefaceRef> {
        // TODO: do we need to use some user provided factory?
        let factory = sk_get_dwrite_factory()?;
        unsafe {
            let font_file_loader = StreamFontFileLoader::Create(data.clone());
            hr_or!(
                factory.RegisterFontFileLoader(font_file_loader.get()),
                "RegisterFontFileLoader",
                None
            );
            let mut auto_unregister_font_file_loader =
                SkAutoIDWriteUnregister::FileLoader(factory, font_file_loader.get());

            let font_collection_loader = StreamFontCollectionLoader::Create(&font_file_loader);
            hr_or!(
                factory.RegisterFontCollectionLoader(font_collection_loader.get()),
                "RegisterFontCollectionLoader",
                None
            );
            let mut auto_unregister_font_collection_loader =
                SkAutoIDWriteUnregister::CollectionLoader(factory, font_collection_loader.get());

            let mut font_collection = SkTScopedComPtr::<IDWriteFontCollection>::default();
            hr_or!(
                factory.CreateCustomFontCollection(
                    font_collection_loader.get(),
                    core::ptr::null(),
                    0,
                    font_collection.put(),
                ),
                "CreateCustomFontCollection",
                None
            );

            #[derive(Clone, Copy)]
            struct BestMatch {
                familyIndex: u32,
                fontIndex: u32,
                distance: u8,
            }
            let mut best_match: Option<BestMatch> = None;

            // R is the request (known), A is the actual (for each font).
            // Value is distance from match.
            // As with CSS3 Oblique matches tighter than Weight.
            // "Don't care" prefers no simulation.
            const simulationDistances: [[u8; 4]; 9] = [
                //  R\A  ob oB Ob OB
                /*--*/ [0, 1, 2, 3],
                /*-b*/ [0, 1, 2, 3],
                /*-B*/ [2, 0, 3, 1],
                /*o-*/ [0, 1, 2, 3],
                /*ob*/ [0, 1, 2, 3],
                /*oB*/ [1, 0, 3, 2],
                /*O-*/ [2, 3, 0, 1],
                /*Ob*/ [2, 3, 0, 1],
                /*OB*/ [3, 2, 1, 0],
            ];
            let mut simulation_request_index = 0usize;
            if let Some(bold) = args.getSyntheticBold() {
                simulation_request_index += if bold { 2 } else { 1 };
            }
            if let Some(oblique) = args.getSyntheticOblique() {
                simulation_request_index += if oblique { 2 * 3 } else { 3 };
            }
            let actual_simulation_distances = simulationDistances[simulation_request_index];

            // Find the first non-simulated font which has the given ttc index.
            let family_count = font_collection.GetFontFamilyCount();
            for family_index in 0..family_count {
                let mut font_family = SkTScopedComPtr::<IDWriteFontFamily>::default();
                hr_or!(
                    font_collection.GetFontFamily(family_index, font_family.put()),
                    "GetFontFamily",
                    None
                );
                let font_count = font_family.GetFontCount();
                for font_index in 0..font_count {
                    let mut font = SkTScopedComPtr::<IDWriteFont>::default();
                    hr_or!(font_family.GetFont(font_index, font.put()), "GetFont", None);
                    let mut font_face = SkTScopedComPtr::<IDWriteFontFace>::default();
                    hr_or!(font.CreateFontFace(font_face.put()), "CreateFontFace", None);
                    let face_index = font_face.GetIndex() as i32;
                    let ttc_index = args.getCollectionIndex();

                    // Skip if the current face index does not match the ttcIndex
                    if face_index != ttc_index {
                        continue;
                    }

                    // Find match the lowest distance from the request.
                    let distance =
                        actual_simulation_distances[(font.GetSimulations() & 0x3) as usize];
                    match best_match {
                        Some(best) if distance >= best.distance => {}
                        _ => {
                            best_match = Some(BestMatch {
                                familyIndex: family_index,
                                fontIndex: font_index,
                                distance,
                            })
                        }
                    }
                }
            }
            let best = best_match?;
            let mut font_family = SkTScopedComPtr::<IDWriteFontFamily>::default();
            hr_or!(
                font_collection.GetFontFamily(best.familyIndex, font_family.put()),
                "GetFontFamily",
                None
            );
            let mut font = SkTScopedComPtr::<IDWriteFont>::default();
            hr_or!(font_family.GetFont(best.fontIndex, font.put()), "GetFont", None);
            let mut font_face = SkTScopedComPtr::<IDWriteFontFace>::default();
            hr_or!(font.CreateFontFace(font_face.put()), "CreateFontFace", None);

            let _ = apply_fontargument_variation(&mut font_face, args);

            let loaders = Arc::new(Loaders {
                fFactory: SkRefComPtr(factory),
                // The registered loaders stay referenced by font_file_loader /
                // font_collection_loader until this function returns.
                fDWriteFontFileLoader: SkRefComPtr(&*auto_unregister_font_file_loader.release_file()),
                fDWriteFontCollectionLoader: SkRefComPtr(
                    &*auto_unregister_font_collection_loader.release_collection(),
                ),
                fData: data,
            });
            Some(Self::Make(
                factory,
                &font_face,
                font.as_ref(),
                font_family.as_ref(),
                Some(loaders),
                &args.getPalette(),
            ))
        }
    }
}

// Source: src/ports/SkTypeface_win_dw.cpp:387-424
// LocalizedStrings_IDWriteLocalizedStrings.
struct LocalizedStrings_IDWriteLocalizedStrings {
    fIndex: u32,
    fStrings: SkTScopedComPtr<IDWriteLocalizedStrings>,
}

impl LocalizedStrings for LocalizedStrings_IDWriteLocalizedStrings {
    fn next(&mut self, localized_string: &mut LocalizedString) -> bool {
        unsafe {
            if self.fIndex >= self.fStrings.GetCount() {
                return false;
            }
            // String
            let mut string_len = 0u32;
            hr_or!(
                self.fStrings.GetStringLength(self.fIndex, &mut string_len),
                "Could not get string length.",
                false
            );
            let mut w_string = vec![0u16; string_len as usize + 1];
            hr_or!(
                self.fStrings
                    .GetString(self.fIndex, w_string.as_mut_ptr(), string_len + 1),
                "Could not get string.",
                false
            );
            sk_wchar_to_skstring(&w_string[..string_len as usize], &mut localized_string.fString);

            // Locale
            let mut locale_len = 0u32;
            hr_or!(
                self.fStrings.GetLocaleNameLength(self.fIndex, &mut locale_len),
                "Could not get locale length.",
                false
            );
            let mut w_locale = vec![0u16; locale_len as usize + 1];
            hr_or!(
                self.fStrings
                    .GetLocaleName(self.fIndex, w_locale.as_mut_ptr(), locale_len + 1),
                "Could not get locale.",
                false
            );
            sk_wchar_to_skstring(&w_locale[..locale_len as usize], &mut localized_string.fLanguage);

            self.fIndex += 1;
            true
        }
    }
}

// Source: src/ports/SkTypeface_win_dw.cpp:763-789 glyph_to_unicode_map.
unsafe fn glyph_to_unicode_map(
    font_face: &IDWriteFontFace,
    range: DWRITE_UNICODE_RANGE,
    remaining_glyph_count: &mut u32,
    num_glyphs: u32,
    glyph_to_unicode: &mut [i32],
) {
    const batchSize: u32 = 128;
    let mut codepoints = [0u32; batchSize as usize];
    let mut glyphs = [0u16; batchSize as usize];
    let mut c = range.first;
    while c <= range.last && *remaining_glyph_count != 0 {
        let num_batched_code_points = (range.last - c + 1).min(batchSize);
        for i in 0..num_batched_code_points {
            codepoints[i as usize] = c + i;
        }
        let hr = unsafe {
            font_face.GetGlyphIndices(
                codepoints.as_ptr(),
                num_batched_code_points,
                glyphs.as_mut_ptr(),
            )
        };
        if FAILED(hr) {
            SK_TRACEHR(hr, "Failed to get glyph indexes.");
            return;
        }
        for i in 0..num_batched_code_points {
            let glyph = glyphs[i as usize];
            // Intermittent DW bug on Windows 10. See crbug.com/470146.
            if u32::from(glyph) >= num_glyphs {
                return;
            }
            if 0 < glyph && glyph_to_unicode[glyph as usize] == 0 {
                glyph_to_unicode[glyph as usize] = (c + i) as i32; // Always use lowest-index unichar.
                *remaining_glyph_count -= 1;
            }
        }
        match c.checked_add(batchSize) {
            Some(next) => c = next,
            None => break,
        }
    }
}

// Source: src/ports/SkTypeface_win_dw.cpp:1168-1204 apply_fontargument_variation.
unsafe fn apply_fontargument_variation(
    font_face: &mut SkTScopedComPtr<IDWriteFontFace>,
    args: &SkFontArguments,
) -> HRESULT {
    unsafe {
        let mut font_face5 = SkTScopedComPtr::<IDWriteFontFace5>::default();
        if FAILED(font_face.QueryInterface(&mut font_face5))
            || font_face5.is_null()
            || font_face5.HasVariations() == 0
        {
            return S_OK;
        }

        let font_axis_count = font_face5.GetFontAxisValueCount();
        let position = args.getVariationDesignPosition();
        let args_coordinates: &[Coordinate] =
            if position.coordinates.is_null() || position.coordinateCount <= 0 {
                &[]
            } else {
                core::slice::from_raw_parts(position.coordinates, position.coordinateCount as usize)
            };
        let mut variation = vec![DWRITE_FONT_AXIS_VALUE::default(); font_axis_count as usize];
        let mut font_resource = SkTScopedComPtr::<IDWriteFontResource>::default();
        let hr = font_face5.GetFontResource(font_resource.put());
        if FAILED(hr) {
            return hr;
        }
        let hr = font_resource.GetDefaultFontAxisValues(variation.as_mut_ptr(), font_axis_count);
        if FAILED(hr) {
            return hr;
        }

        for font_coordinate in &mut variation {
            for args_coordinate in args_coordinates.iter().rev() {
                if font_coordinate.axisTag.swap_bytes() == args_coordinate.axis {
                    font_coordinate.value = args_coordinate.value;
                    break;
                }
            }
        }

        let mut font_face5_out = SkTScopedComPtr::<IDWriteFontFace5>::default();
        let hr = font_resource.CreateFontFace(
            DWRITE_FONT_SIMULATIONS_NONE,
            variation.as_ptr(),
            font_axis_count,
            font_face5_out.put(),
        );
        if FAILED(hr) {
            return hr;
        }
        font_face.reset();
        font_face5_out.QueryInterface(font_face)
    }
}

impl SkTypefaceVirtuals for DWriteFontTypeface {
    // Source: src/ports/SkTypeface_win_dw.cpp:598-689 onMakeClone.
    unsafe fn onMakeClone(&self, owner: &SkTypefaceRef, args: &SkFontArguments) -> Option<SkTypefaceRef> {
        unsafe {
            // Skip if the current face index does not match the ttcIndex
            if self.face().GetIndex() != args.getCollectionIndex() as u32 {
                return Some(owner.clone());
            }

            // Any "don't care" resolve to existing
            let original_simulations = self.face().GetSimulations();
            let mut requested_simulations = original_simulations;
            if let Some(bold) = args.getSyntheticBold() {
                if bold {
                    requested_simulations |= DWRITE_FONT_SIMULATIONS_BOLD;
                } else {
                    requested_simulations &= !DWRITE_FONT_SIMULATIONS_BOLD;
                }
            }
            if let Some(oblique) = args.getSyntheticOblique() {
                if oblique {
                    requested_simulations |= DWRITE_FONT_SIMULATIONS_OBLIQUE;
                } else {
                    requested_simulations &= !DWRITE_FONT_SIMULATIONS_OBLIQUE;
                }
            }

            if let Some(face5) = self.fDWriteFontFace5.as_ref().filter(|face5| face5.HasVariations() != 0) {
                let font_axis_count = face5.GetFontAxisValueCount();
                let position = args.getVariationDesignPosition();
                let args_coordinates: &[Coordinate] =
                    if position.coordinates.is_null() || position.coordinateCount <= 0 {
                        &[]
                    } else {
                        core::slice::from_raw_parts(position.coordinates, position.coordinateCount as usize)
                    };
                let mut font_axis_value =
                    vec![DWRITE_FONT_AXIS_VALUE::default(); font_axis_count as usize];
                hr_or!(
                    face5.GetFontAxisValues(font_axis_value.as_mut_ptr(), font_axis_count),
                    "GetFontAxisValues",
                    None
                );
                for value in &mut font_axis_value {
                    for args_coordinate in args_coordinates {
                        if value.axisTag.swap_bytes() == args_coordinate.axis {
                            value.value = args_coordinate.value;
                        }
                    }
                }
                let mut font_resource = SkTScopedComPtr::<IDWriteFontResource>::default();
                hr_or!(face5.GetFontResource(font_resource.put()), "GetFontResource", None);
                let mut new_font_face5 = SkTScopedComPtr::<IDWriteFontFace5>::default();
                hr_or!(
                    font_resource.CreateFontFace(
                        requested_simulations,
                        font_axis_value.as_ptr(),
                        font_axis_count,
                        new_font_face5.put(),
                    ),
                    "CreateFontFace",
                    None
                );
                let mut new_font_face = SkTScopedComPtr::<IDWriteFontFace>::default();
                hr_or!(new_font_face5.QueryInterface(&mut new_font_face), "QueryInterface", None);
                return Some(Self::Make(
                    &self.fFactory,
                    &new_font_face,
                    self.fDWriteFont.as_ref(),
                    self.fDWriteFontFamily.as_ref(),
                    self.fLoaders.clone(),
                    &args.getPalette(),
                ));
            }

            // If a simulations have changed, a new DirectWrite font will need to be created.
            if let Some(face3) = self.fDWriteFontFace3.as_ref() {
                if requested_simulations != original_simulations {
                    let mut font_reference = SkTScopedComPtr::<IDWriteFontFaceReference>::default();
                    hr_or!(face3.GetFontFaceReference(font_reference.put()), "GetFontFaceReference", None);
                    let mut new_font_face3 = SkTScopedComPtr::<IDWriteFontFace3>::default();
                    hr_or!(
                        font_reference.CreateFontFaceWithSimulations(
                            requested_simulations,
                            new_font_face3.put(),
                        ),
                        "CreateFontFaceWithSimulations",
                        None
                    );
                    if !new_font_face3.is_null() {
                        let mut new_font_face = SkTScopedComPtr::<IDWriteFontFace>::default();
                        hr_or!(new_font_face3.QueryInterface(&mut new_font_face), "QueryInterface", None);
                        return Some(Self::Make(
                            &self.fFactory,
                            &new_font_face,
                            self.fDWriteFont.as_ref(),
                            self.fDWriteFontFamily.as_ref(),
                            self.fLoaders.clone(),
                            &args.getPalette(),
                        ));
                    }
                }
            }

            // If the palette args have changed, a new font will need to be created.
            let palette = args.getPalette();
            let requested_overrides: &[PaletteOverride] =
                if palette.overrideCount > 0 && !palette.overrides.is_null() {
                    core::slice::from_raw_parts(palette.overrides, palette.overrideCount as usize)
                } else {
                    &[]
                };
            let same_overrides = requested_overrides.len() == self.fRequestedPaletteEntryOverrides.len()
                && requested_overrides
                    .iter()
                    .zip(&self.fRequestedPaletteEntryOverrides)
                    .all(|(a, b)| a.index == b.index && a.color == b.color);
            if palette.index != self.fRequestedPaletteIndex || !same_overrides {
                return Some(Self::Make(
                    &self.fFactory,
                    self.face(),
                    self.fDWriteFont.as_ref(),
                    self.fDWriteFontFamily.as_ref(),
                    self.fLoaders.clone(),
                    &palette,
                ));
            }

            Some(owner.clone())
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:720-725
    unsafe fn onCreateScalerContext(
        &self,
        typeface: NonNull<SkTypeface>,
        effects: &crate::src::core::SkScalerContext::SkScalerContextEffects<'_>,
        desc: &crate::src::core::SkDescriptor::SkDescriptor,
        path_owner: &crate::include::core::SkRefCnt::sk_sp<dyn crate::src::core::SkPathEffect::SkPathEffect>,
        mask_owner: Option<&Arc<dyn crate::src::core::SkMaskFilter::SkMaskFilter>>,
    ) -> Box<dyn crate::src::core::SkScalerContext::SkScalerContextVirtual> {
        Box::new(unsafe { SkScalerContext_DW::new(self, typeface, effects, desc, path_owner, mask_owner) })
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:727-758 onFilterRec. Chromium
    // does not define SK_FONT_HOST_USE_SYSTEM_SETTINGS: gamma and contrast come
    // from the surface props (skia::LegacyDisplayGlobals), not from here.
    fn onFilterRec(&self, rec: &mut SkScalerContextRec) {
        rec.useStrokeForFakeBold();

        if rec.fFlags & flags::LCD_VERTICAL != 0 {
            rec.fMaskFormat = Format::kA8_Format;
            rec.fFlags |= flags::GEN_A8_FROM_LCD;
        }

        let flags_we_dont_support = flags::FORCE_AUTOHINTING | flags::EMBOLDEN | flags::LCD_VERTICAL;
        rec.fFlags &= !flags_we_dont_support;

        let mut h = rec.get_hinting();
        // DirectWrite2 allows for hinting to be turned off. Force everything else to normal.
        if h != SkFontHinting::kNone || self.fFactory2.is_null() || self.fDWriteFontFace2.is_null() {
            h = SkFontHinting::kNormal;
        }
        rec.set_hinting(h);
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:816-904 onGetAdvancedMetrics.
    fn onGetAdvancedMetrics(
        &self,
    ) -> Option<Box<crate::src::core::SkAdvancedTypefaceMetrics::SkAdvancedTypefaceMetrics>> {
        use crate::src::core::SkAdvancedTypefaceMetrics::{FontFlags, FontType, SkAdvancedTypefaceMetrics, StyleFlags};
        let face = self.face();
        let mut dwfm = DWRITE_FONT_METRICS::default();
        unsafe { face.GetMetrics(&mut dwfm) };

        let mut info = Box::new(SkAdvancedTypefaceMetrics::default());
        info.fAscent = dwfm.ascent as i16;
        info.fDescent = dwfm.descent as i16;
        info.fCapHeight = dwfm.capHeight as i16;

        let font_type = unsafe { face.GetType() };
        if font_type == DWRITE_FONT_FACE_TYPE_TRUETYPE || font_type == DWRITE_FONT_FACE_TYPE_TRUETYPE_COLLECTION {
            info.fType = FontType::kTrueType_Font;
        } else if font_type == DWRITE_FONT_FACE_TYPE_CFF || font_type == DWRITE_FONT_FACE_TYPE_OPENTYPE_COLLECTION {
            info.fType = FontType::kCFF_Font;
        } else {
            return Some(info);
        }

        // Simulated fonts aren't really OpenType fonts.
        if unsafe { face.GetSimulations() } != DWRITE_FONT_SIMULATIONS_NONE {
            info.fType = FontType::kOther_Font;
        }

        let head = AutoDWriteTable::new(face, DWRITE_MAKE_OPENTYPE_TAG(b"head"));
        let post = AutoDWriteTable::new(face, DWRITE_MAKE_OPENTYPE_TAG(b"post"));
        let hhea = AutoDWriteTable::new(face, DWRITE_MAKE_OPENTYPE_TAG(b"hhea"));
        let os2 = AutoDWriteTable::new(face, DWRITE_MAKE_OPENTYPE_TAG(b"OS/2"));
        let (Some(head), Some(post), Some(hhea), Some(os2)) = (head.bytes(), post.bytes(), hhea.bytes(), os2.bytes())
        else {
            return Some(info);
        };
        let be16 = |table: &[u8], at: usize| {
            table.get(at..at + 2).map_or(0, |bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
        };
        let be32 = |table: &[u8], at: usize| {
            table
                .get(at..at + 4)
                .map_or(0, |bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };

        // SkOTTableOS2_V4::fsType (offset 8).
        if let Some(fs_type) = os2.get(8..10) {
            let fs_type = unsafe {
                core::ptr::read_unaligned(
                    fs_type.as_ptr().cast::<crate::src::sfnt::SkOTTable_OS_2_V4::SkOTTableOS2_V4_Type>(),
                )
            };
            crate::src::sfnt::SkOTUtils::SetAdvancedTypefaceFlags(fs_type, &mut info);
        }

        // There are versions of DirectWrite which support named instances for system variation fonts,
        // but no means to indicate that such a typeface is a variation.
        if AutoDWriteTable::new(face, DWRITE_MAKE_OPENTYPE_TAG(b"fvar")).fExists != 0 {
            info.fFlags |= FontFlags::kVariable_FontFlag;
        }

        //There exist CJK fonts which set the IsFixedPitch and Monospace bits,
        //but have full width, latin half-width, and half-width kana.
        // post.isFixedPitch (offset 12), hhea.numberOfHMetrics (offset 34).
        let fixed_width = be32(post, 12) != 0 && be16(hhea, 34) == 1;
        //Monospace
        if fixed_width {
            info.fStyle |= StyleFlags::kFixedPitch_Style;
        }
        //Italic: OS/2 fsSelection (offset 62) bit 0.
        if be16(os2, 62) & 1 != 0 {
            info.fStyle |= StyleFlags::kItalic_Style;
        }
        //Serif: panose bFamilyType (offset 32), bSerifStyle (offset 33).
        // SkPanose::FamilyType TextAndDisplay = 2, Script = 3; SerifStyle Cove
        // (2) through Triangle (10) are serifed.
        let family_type = os2.get(32).copied().unwrap_or(0);
        let serif_style = os2.get(33).copied().unwrap_or(0);
        if family_type == 2 {
            if (2..=10).contains(&serif_style) {
                info.fStyle |= StyleFlags::kSerif_Style;
            }
        //Script
        } else if family_type == 3 {
            info.fStyle |= StyleFlags::kScript_Style;
        }

        info.fItalicAngle = ((be32(post, 4) as i32) >> 16) as i16;

        // head xMin/yMin/xMax/yMax at offsets 36/38/40/42.
        info.fBBox = crate::src::core::SkRect::SkIRect::MakeLTRB(
            be16(head, 36) as i16 as i32,
            be16(head, 42) as i16 as i32,
            be16(head, 40) as i16 as i32,
            be16(head, 38) as i16 as i32,
        );
        Some(info)
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:379
    fn getPostScriptGlyphNames(&self, _: &mut [crate::src::core::SkString::SkString]) {}

    // Source: src/ports/SkTypeface_win_dw.cpp:791-814 getGlyphToUnicodeMap.
    fn getGlyphToUnicodeMap(&self, glyph_to_unicode: &mut [i32]) {
        unsafe {
            let face = self.face();
            let num_glyphs = u32::from(face.GetGlyphCount()).min(glyph_to_unicode.len() as u32);
            glyph_to_unicode.fill(0);
            let mut remaining_glyph_count = num_glyphs;

            if let Some(face1) = self.fDWriteFontFace1.as_ref() {
                let mut num_ranges = 0u32;
                let hr = face1.GetUnicodeRanges(0, core::ptr::null_mut(), &mut num_ranges);
                if hr != E_NOT_SUFFICIENT_BUFFER && FAILED(hr) {
                    SK_TRACEHR(hr, "Failed to get number of ranges.");
                    return;
                }
                let mut ranges = vec![DWRITE_UNICODE_RANGE::default(); num_ranges as usize];
                let hr = face1.GetUnicodeRanges(num_ranges, ranges.as_mut_ptr(), &mut num_ranges);
                if FAILED(hr) {
                    SK_TRACEHR(hr, "Failed to get ranges.");
                    return;
                }
                for range in &ranges[..num_ranges as usize] {
                    glyph_to_unicode_map(face, *range, &mut remaining_glyph_count, num_glyphs, glyph_to_unicode);
                }
            } else {
                glyph_to_unicode_map(
                    face,
                    DWRITE_UNICODE_RANGE { first: 0, last: 0x10FFFF },
                    &mut remaining_glyph_count,
                    num_glyphs,
                    glyph_to_unicode,
                );
            }
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:691-718 onOpenStream. The only
    // file loader this embedding registers is the StreamFontFileLoader, whose
    // CreateStreamFromKey stream reads exactly the loader's data; the
    // SkDWriteFontFileStream over it is that data as a memory stream.
    fn onOpenStream(
        &self,
        _owner: &SkTypeface,
        ttc_index: &mut i32,
    ) -> Option<core::pin::Pin<Box<dyn crate::src::core::SkStream::SkStreamAsset>>> {
        *ttc_index = unsafe { self.face().GetIndex() } as i32;
        let data = self.stream_data()?.clone();
        Some(Box::pin(crate::src::core::SkStream::SkMemoryStream::from_data(Some(data))))
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:443-445
    fn onGlyphMaskNeedsCurrentColor(&self) -> bool {
        self.fDWriteFontFace2
            .as_ref()
            .is_some_and(|face2| unsafe { face2.GetColorPaletteCount() } > 0)
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:447-486
    unsafe fn onGetVariationDesignPosition(&self, coordinates: *mut Coordinate, capacity: usize) -> i32 {
        unsafe {
            let Some(face5) = self.fDWriteFontFace5.as_ref() else {
                return -1;
            };
            // Return 0 if the font is not variable font.
            if face5.HasVariations() == 0 {
                return 0;
            }
            let font_axis_count = face5.GetFontAxisValueCount();
            let mut font_resource = SkTScopedComPtr::<IDWriteFontResource>::default();
            hr_or!(face5.GetFontResource(font_resource.put()), "GetFontResource", -1);
            let mut variable_axis_count = 0u32;
            for i in 0..font_axis_count {
                if font_resource.GetFontAxisAttributes(i) & DWRITE_FONT_AXIS_ATTRIBUTES_VARIABLE != 0 {
                    variable_axis_count += 1;
                }
            }
            if coordinates.is_null() || capacity < variable_axis_count as usize {
                return variable_axis_count as i32;
            }
            let mut font_axis_value = vec![DWRITE_FONT_AXIS_VALUE::default(); font_axis_count as usize];
            hr_or!(
                face5.GetFontAxisValues(font_axis_value.as_mut_ptr(), font_axis_count),
                "GetFontAxisValues",
                -1
            );
            let mut coord_index = 0usize;
            for axis_index in 0..font_axis_count {
                if font_resource.GetFontAxisAttributes(axis_index) & DWRITE_FONT_AXIS_ATTRIBUTES_VARIABLE != 0 {
                    let value = font_axis_value[axis_index as usize];
                    coordinates.add(coord_index).write(Coordinate {
                        axis: value.axisTag.swap_bytes(),
                        value: value.value,
                    });
                    coord_index += 1;
                }
            }
            debug_assert_eq!(coord_index, variable_axis_count as usize);
            variable_axis_count as i32
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:488-534
    fn onGetVariationDesignParameters(&self, parameters: &mut [Axis]) -> i32 {
        unsafe {
            let Some(face5) = self.fDWriteFontFace5.as_ref() else {
                return -1;
            };
            // Return 0 if the font is not variable font.
            if face5.HasVariations() == 0 {
                return 0;
            }
            let font_axis_count = face5.GetFontAxisValueCount();
            let mut font_resource = SkTScopedComPtr::<IDWriteFontResource>::default();
            hr_or!(face5.GetFontResource(font_resource.put()), "GetFontResource", -1);
            let mut variable_axis_count = 0i32;
            for i in 0..font_axis_count {
                if font_resource.GetFontAxisAttributes(i) & DWRITE_FONT_AXIS_ATTRIBUTES_VARIABLE != 0 {
                    variable_axis_count += 1;
                }
            }
            if parameters.len() < variable_axis_count as usize {
                return variable_axis_count;
            }
            let mut font_axis_range = vec![DWRITE_FONT_AXIS_RANGE::default(); font_axis_count as usize];
            hr_or!(
                font_resource.GetFontAxisRanges(font_axis_range.as_mut_ptr(), font_axis_count),
                "GetFontAxisRanges",
                -1
            );
            let mut font_axis_default_value = vec![DWRITE_FONT_AXIS_VALUE::default(); font_axis_count as usize];
            hr_or!(
                font_resource.GetDefaultFontAxisValues(font_axis_default_value.as_mut_ptr(), font_axis_count),
                "GetDefaultFontAxisValues",
                -1
            );
            let mut coord_index = 0usize;
            for axis_index in 0..font_axis_count {
                let attributes = font_resource.GetFontAxisAttributes(axis_index);
                if attributes & DWRITE_FONT_AXIS_ATTRIBUTES_VARIABLE != 0 {
                    let parameter = &mut parameters[coord_index];
                    parameter.tag = font_axis_default_value[axis_index as usize].axisTag.swap_bytes();
                    parameter.min = font_axis_range[axis_index as usize].minValue;
                    parameter.def = font_axis_default_value[axis_index as usize].value;
                    parameter.max = font_axis_range[axis_index as usize].maxValue;
                    parameter.setHidden(attributes & DWRITE_FONT_AXIS_ATTRIBUTES_HIDDEN != 0);
                    coord_index += 1;
                }
            }
            variable_axis_count
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:536-542
    fn onIsSyntheticBold(&self) -> bool {
        (unsafe { self.face().GetSimulations() } & DWRITE_FONT_SIMULATIONS_BOLD) != 0
    }
    fn onIsSyntheticOblique(&self) -> bool {
        (unsafe { self.face().GetSimulations() } & DWRITE_FONT_SIMULATIONS_OBLIQUE) != 0
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:341-367 onGetFontDescriptor.
    fn onGetFontDescriptor(
        &self,
        owner: &SkTypeface,
        desc: &mut crate::src::core::SkFontDescriptor::SkFontDescriptor,
        serialize: &mut bool,
    ) {
        // Get the family name.
        let family_names = self.family_names();
        let mut utf8_family_name = String::new();
        if let Some(names) = family_names.as_ref() {
            unsafe { sk_get_locale_string(names, None, &mut utf8_family_name) };
        }
        desc.setFamilyName(utf8_family_name.as_bytes());
        desc.setStyle(owner.fontStyle());

        desc.setPaletteIndex(self.fRequestedPaletteIndex);
        let overrides = desc.setPaletteEntryOverrides(self.fRequestedPaletteEntryOverrides.len() as i32);
        for (i, entry) in self.fRequestedPaletteEntryOverrides.iter().enumerate() {
            unsafe {
                let target = overrides.add(i);
                (*target).index = entry.index;
                (*target).color = entry.color;
            }
        }

        desc.setSyntheticBold(owner.isSyntheticBold());
        desc.setSyntheticOblique(owner.isSyntheticOblique());

        desc.setFactoryId(Self::FactoryId);
        *serialize = self.fLoaders.is_some();
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:369-373
    fn onCharsToGlyphs(&self, uni: &[i32], glyphs: &mut [u16]) {
        debug_assert_eq!(uni.len(), glyphs.len());
        unsafe {
            let _ = self
                .face()
                .GetGlyphIndices(uni.as_ptr().cast(), uni.len() as u32, glyphs.as_mut_ptr());
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:375-377
    fn onCountGlyphs(&self) -> i32 {
        i32::from(unsafe { self.face().GetGlyphCount() })
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:381-385
    fn onGetUPEM(&self) -> i32 {
        let mut metrics = DWRITE_FONT_METRICS::default();
        unsafe { self.face().GetMetrics(&mut metrics) };
        i32::from(metrics.designUnitsPerEm)
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:254-263
    fn onGetFamilyName(&self, family_name: &mut String) {
        let family_names = self.family_names();
        if let Some(names) = family_names.as_ref() {
            unsafe { sk_get_locale_string(names, None, family_name) };
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:265-295
    fn onGetPostScriptName(&self, sk_post_script_name: &mut String) -> bool {
        unsafe {
            let mut post_script_names = SkTScopedComPtr::<IDWriteLocalizedStrings>::default();
            let mut exists: BOOL = 0;
            // Prefer to retrieve information directly from the face when available
            let hr = if let Some(face3) = self.fDWriteFontFace3.as_ref() {
                face3.GetInformationalStrings(
                    DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME,
                    post_script_names.put(),
                    &mut exists,
                )
            } else if let Some(font) = self.fDWriteFont.as_ref() {
                font.GetInformationalStrings(
                    DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME,
                    post_script_names.put(),
                    &mut exists,
                )
            } else {
                E_FAIL
            };
            let mut local = String::new();
            if FAILED(hr)
                || exists == 0
                || post_script_names.is_null()
                || FAILED(sk_get_locale_string(&post_script_names, None, &mut local))
            {
                return false;
            }
            *sk_post_script_name = local;
            true
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:426-441
    fn onCreateFamilyNameIterator(&self, owner: &SkTypeface) -> Option<Box<dyn LocalizedStrings>> {
        if let Some(name_iter) = crate::src::sfnt::SkOTUtils::LocalizedStrings_NameTable::MakeForFamilyNames(owner) {
            return Some(name_iter as Box<dyn LocalizedStrings>);
        }
        let family_names = self.family_names();
        if family_names.is_null() {
            return None;
        }
        Some(Box::new(LocalizedStrings_IDWriteLocalizedStrings {
            fIndex: 0,
            fStrings: family_names,
        }))
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:544-556 onGetTableTags, with
    // SkFontStream::GetTableTags (src/core/SkFontStream.cpp) reading the
    // selected face's table directory from the stream.
    fn onGetTableTags(&self, tags: &mut [u32]) -> i32 {
        let face_type = unsafe { self.face().GetType() };
        if face_type != DWRITE_FONT_FACE_TYPE_CFF
            && face_type != DWRITE_FONT_FACE_TYPE_TRUETYPE
            && face_type != DWRITE_FONT_FACE_TYPE_TRUETYPE_COLLECTION
        {
            return 0;
        }
        let Some(data) = self.stream_data() else {
            return 0;
        };
        let bytes = unsafe { core::slice::from_raw_parts(data.data(), data.size()) };
        let ttc_index = unsafe { self.face().GetIndex() } as usize;
        let be16 = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        let be32 = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        let offset = if bytes.starts_with(b"ttcf") {
            match be32(8) {
                Some(count) if ttc_index < count as usize => match be32(12 + ttc_index * 4) {
                    Some(offset) => offset as usize,
                    None => return 0,
                },
                _ => return 0,
            }
        } else {
            0
        };
        let Some(count) = be16(offset + 4) else {
            return 0;
        };
        let count = count as usize;
        if bytes.len() < offset + 12 + count * 16 {
            return 0;
        }
        for (i, tag) in tags.iter_mut().take(count).enumerate() {
            *tag = be32(offset + 12 + i * 16).unwrap_or(0);
        }
        count as i32
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:558-575
    fn onGetTableData(&self, tag: u32, offset: usize, length: usize, data: Option<&mut [u8]>) -> usize {
        let table = AutoDWriteTable::new(self.face(), tag.swap_bytes());
        let Some(bytes) = table.bytes() else {
            return 0;
        };
        if offset > bytes.len() {
            return 0;
        }
        let size = length.min(bytes.len() - offset);
        match data {
            Some(data) => {
                let size = size.min(data.len());
                data[..size].copy_from_slice(&bytes[offset..offset + size]);
                size
            }
            None => size,
        }
    }

    // Source: src/ports/SkTypeface_win_dw.cpp:577-596 onCopyTableData: the
    // table stays locked by the face until the returned data is released.
    fn onCopyTableData(&self, _typeface: &SkTypeface, tag: u32) -> Option<Arc<SkData>> {
        struct Context {
            fLock: *mut c_void,
            fFontFace: SkTScopedComPtr<IDWriteFontFace>,
        }
        unsafe extern "C" fn release(_: *const u8, ctx: *mut c_void) {
            unsafe {
                let context = Box::from_raw(ctx.cast::<Context>());
                context.fFontFace.ReleaseFontTable(context.fLock);
            }
        }
        unsafe {
            let mut data: *const c_void = core::ptr::null();
            let mut size = 0u32;
            let mut lock: *mut c_void = core::ptr::null_mut();
            let mut exists: BOOL = 0;
            let _ = self
                .face()
                .TryGetFontTable(tag.swap_bytes(), &mut data, &mut size, &mut lock, &mut exists);
            if exists == 0 {
                return None;
            }
            let context = Box::new(Context {
                fLock: lock,
                fFontFace: SkRefComPtr(self.face()),
            });
            Some(SkData::MakeWithProc(
                data.cast(),
                size as usize,
                Some(release),
                Box::into_raw(context).cast(),
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// Source: src/ports/SkTypeface_win_dw.cpp:906-971 StreamFontFileLoader.

#[repr(C)]
struct StreamFontFileLoaderVtbl {
    QueryInterface:
        unsafe extern "system" fn(*mut StreamFontFileLoader, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut StreamFontFileLoader) -> u32,
    Release: unsafe extern "system" fn(*mut StreamFontFileLoader) -> u32,
    CreateStreamFromKey: unsafe extern "system" fn(
        *mut StreamFontFileLoader,
        *const c_void,
        u32,
        *mut *mut IDWriteFontFileStream,
    ) -> HRESULT,
}

static STREAM_FONT_FILE_LOADER_VTBL: StreamFontFileLoaderVtbl = StreamFontFileLoaderVtbl {
    QueryInterface: StreamFontFileLoader::QueryInterface,
    AddRef: StreamFontFileLoader::AddRef,
    Release: StreamFontFileLoader::Release,
    CreateStreamFromKey: StreamFontFileLoader::CreateStreamFromKey,
};

#[repr(C)]
struct StreamFontFileLoader {
    vtbl: *const StreamFontFileLoaderVtbl,
    fRefCount: AtomicU32,
    fStream: Arc<SkData>,
}

impl StreamFontFileLoader {
    // Takes ownership of stream.
    fn Create(stream: Arc<SkData>) -> SkTScopedComPtr<IDWriteFontFileLoader> {
        let loader = Box::new(Self {
            vtbl: &STREAM_FONT_FILE_LOADER_VTBL,
            fRefCount: AtomicU32::new(1),
            fStream: stream,
        });
        unsafe { SkTScopedComPtr::from_raw(Box::into_raw(loader).cast()) }
    }
    unsafe extern "system" fn QueryInterface(this: *mut Self, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
        unsafe {
            if *iid == IID_IUnknown || *iid == IDWriteFontFileLoader::IID {
                *object = this.cast();
                Self::AddRef(this);
                S_OK
            } else {
                *object = core::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    unsafe extern "system" fn AddRef(this: *mut Self) -> u32 {
        unsafe { (*this).fRefCount.fetch_add(1, Ordering::AcqRel) + 1 }
    }
    unsafe extern "system" fn Release(this: *mut Self) -> u32 {
        unsafe {
            let count = (*this).fRefCount.fetch_sub(1, Ordering::AcqRel) - 1;
            if count == 0 {
                drop(Box::from_raw(this));
            }
            count
        }
    }
    unsafe extern "system" fn CreateStreamFromKey(
        this: *mut Self,
        _key: *const c_void,
        _key_size: u32,
        font_file_stream: *mut *mut IDWriteFontFileStream,
    ) -> HRESULT {
        unsafe {
            // fStream->duplicate(): another reader of the same memory.
            let mut stream = SkDWriteFontFileStreamWrapper::Create((*this).fStream.clone());
            *font_file_stream = stream.release();
        }
        S_OK
    }
}

// Source: src/ports/SkTypeface_win_dw.cpp:973-1063 StreamFontFileEnumerator.

#[repr(C)]
struct StreamFontFileEnumeratorVtbl {
    QueryInterface:
        unsafe extern "system" fn(*mut StreamFontFileEnumerator, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut StreamFontFileEnumerator) -> u32,
    Release: unsafe extern "system" fn(*mut StreamFontFileEnumerator) -> u32,
    MoveNext: unsafe extern "system" fn(*mut StreamFontFileEnumerator, *mut BOOL) -> HRESULT,
    GetCurrentFontFile:
        unsafe extern "system" fn(*mut StreamFontFileEnumerator, *mut *mut IDWriteFontFile) -> HRESULT,
}

static STREAM_FONT_FILE_ENUMERATOR_VTBL: StreamFontFileEnumeratorVtbl = StreamFontFileEnumeratorVtbl {
    QueryInterface: StreamFontFileEnumerator::QueryInterface,
    AddRef: StreamFontFileEnumerator::AddRef,
    Release: StreamFontFileEnumerator::Release,
    MoveNext: StreamFontFileEnumerator::MoveNext,
    GetCurrentFontFile: StreamFontFileEnumerator::GetCurrentFontFile,
};

#[repr(C)]
struct StreamFontFileEnumerator {
    vtbl: *const StreamFontFileEnumeratorVtbl,
    fRefCount: AtomicU32,
    fFactory: SkTScopedComPtr<IDWriteFactory>,
    fCurrentFile: SkTScopedComPtr<IDWriteFontFile>,
    fFontFileLoader: SkTScopedComPtr<IDWriteFontFileLoader>,
    fHasNext: bool,
}

impl StreamFontFileEnumerator {
    fn Create(factory: &IDWriteFactory, font_file_loader: &IDWriteFontFileLoader) -> SkTScopedComPtr<IDWriteFontFileEnumerator> {
        let enumerator = Box::new(Self {
            vtbl: &STREAM_FONT_FILE_ENUMERATOR_VTBL,
            fRefCount: AtomicU32::new(1),
            fFactory: SkRefComPtr(factory),
            fCurrentFile: SkTScopedComPtr::default(),
            fFontFileLoader: SkRefComPtr(font_file_loader),
            fHasNext: true,
        });
        unsafe { SkTScopedComPtr::from_raw(Box::into_raw(enumerator).cast()) }
    }
    unsafe extern "system" fn QueryInterface(this: *mut Self, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
        unsafe {
            if *iid == IID_IUnknown || *iid == IDWriteFontFileEnumerator::IID {
                *object = this.cast();
                Self::AddRef(this);
                S_OK
            } else {
                *object = core::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    unsafe extern "system" fn AddRef(this: *mut Self) -> u32 {
        unsafe { (*this).fRefCount.fetch_add(1, Ordering::AcqRel) + 1 }
    }
    unsafe extern "system" fn Release(this: *mut Self) -> u32 {
        unsafe {
            let count = (*this).fRefCount.fetch_sub(1, Ordering::AcqRel) - 1;
            if count == 0 {
                drop(Box::from_raw(this));
            }
            count
        }
    }
    // Source: SkTypeface_win_dw.cpp:1036-1053
    unsafe extern "system" fn MoveNext(this: *mut Self, has_current_file: *mut BOOL) -> HRESULT {
        unsafe {
            let this = &mut *this;
            *has_current_file = 0;
            if !this.fHasNext {
                return S_OK;
            }
            this.fHasNext = false;

            let font_file_reference_key: u32 = 0;
            let hr = this.fFactory.CreateCustomFontFileReference(
                (&font_file_reference_key as *const u32).cast(), //cannot be nullptr
                core::mem::size_of::<u32>() as u32,              //even if this is 0
                this.fFontFileLoader.get(),
                this.fCurrentFile.put(),
            );
            if FAILED(hr) {
                return hr;
            }
            *has_current_file = 1;
            S_OK
        }
    }
    // Source: SkTypeface_win_dw.cpp:1055-1063
    unsafe extern "system" fn GetCurrentFontFile(this: *mut Self, font_file: *mut *mut IDWriteFontFile) -> HRESULT {
        unsafe {
            let this = &*this;
            match this.fCurrentFile.as_ref() {
                None => {
                    *font_file = core::ptr::null_mut();
                    E_FAIL
                }
                Some(file) => {
                    *font_file = SkRefComPtr(file).release();
                    S_OK
                }
            }
        }
    }
}

// Source: src/ports/SkTypeface_win_dw.cpp:1065-1119, 1156-1166
// StreamFontCollectionLoader.

#[repr(C)]
struct StreamFontCollectionLoaderVtbl {
    QueryInterface:
        unsafe extern "system" fn(*mut StreamFontCollectionLoader, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut StreamFontCollectionLoader) -> u32,
    Release: unsafe extern "system" fn(*mut StreamFontCollectionLoader) -> u32,
    CreateEnumeratorFromKey: unsafe extern "system" fn(
        *mut StreamFontCollectionLoader,
        *mut IDWriteFactory,
        *const c_void,
        u32,
        *mut *mut IDWriteFontFileEnumerator,
    ) -> HRESULT,
}

static STREAM_FONT_COLLECTION_LOADER_VTBL: StreamFontCollectionLoaderVtbl = StreamFontCollectionLoaderVtbl {
    QueryInterface: StreamFontCollectionLoader::QueryInterface,
    AddRef: StreamFontCollectionLoader::AddRef,
    Release: StreamFontCollectionLoader::Release,
    CreateEnumeratorFromKey: StreamFontCollectionLoader::CreateEnumeratorFromKey,
};

#[repr(C)]
struct StreamFontCollectionLoader {
    vtbl: *const StreamFontCollectionLoaderVtbl,
    fRefCount: AtomicU32,
    fFontFileLoader: SkTScopedComPtr<IDWriteFontFileLoader>,
}

impl StreamFontCollectionLoader {
    fn Create(font_file_loader: &IDWriteFontFileLoader) -> SkTScopedComPtr<IDWriteFontCollectionLoader> {
        let loader = Box::new(Self {
            vtbl: &STREAM_FONT_COLLECTION_LOADER_VTBL,
            fRefCount: AtomicU32::new(1),
            fFontFileLoader: SkRefComPtr(font_file_loader),
        });
        unsafe { SkTScopedComPtr::from_raw(Box::into_raw(loader).cast()) }
    }
    unsafe extern "system" fn QueryInterface(this: *mut Self, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
        unsafe {
            if *iid == IID_IUnknown || *iid == IDWriteFontCollectionLoader::IID {
                *object = this.cast();
                Self::AddRef(this);
                S_OK
            } else {
                *object = core::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    unsafe extern "system" fn AddRef(this: *mut Self) -> u32 {
        unsafe { (*this).fRefCount.fetch_add(1, Ordering::AcqRel) + 1 }
    }
    unsafe extern "system" fn Release(this: *mut Self) -> u32 {
        unsafe {
            let count = (*this).fRefCount.fetch_sub(1, Ordering::AcqRel) - 1;
            if count == 0 {
                drop(Box::from_raw(this));
            }
            count
        }
    }
    unsafe extern "system" fn CreateEnumeratorFromKey(
        this: *mut Self,
        factory: *mut IDWriteFactory,
        _collection_key: *const c_void,
        _collection_key_size: u32,
        font_file_enumerator: *mut *mut IDWriteFontFileEnumerator,
    ) -> HRESULT {
        unsafe {
            let mut enumerator = StreamFontFileEnumerator::Create(&*factory, &(*this).fFontFileLoader);
            *font_file_enumerator = enumerator.release();
        }
        S_OK
    }
}

// Source: src/ports/SkTypeface_win_dw.cpp:1121-1154 SkAutoIDWriteUnregister.
enum SkAutoIDWriteUnregister<'a> {
    FileLoader(&'a IDWriteFactory, *mut IDWriteFontFileLoader),
    CollectionLoader(&'a IDWriteFactory, *mut IDWriteFontCollectionLoader),
    Released,
}

impl SkAutoIDWriteUnregister<'_> {
    fn release_file(&mut self) -> *mut IDWriteFontFileLoader {
        match core::mem::replace(self, Self::Released) {
            Self::FileLoader(_, loader) => loader,
            _ => unreachable!("released twice"),
        }
    }
    fn release_collection(&mut self) -> *mut IDWriteFontCollectionLoader {
        match core::mem::replace(self, Self::Released) {
            Self::CollectionLoader(_, loader) => loader,
            _ => unreachable!("released twice"),
        }
    }
}

impl Drop for SkAutoIDWriteUnregister<'_> {
    fn drop(&mut self) {
        unsafe {
            match *self {
                Self::FileLoader(factory, loader) => {
                    let _ = factory.UnregisterFontFileLoader(loader);
                }
                Self::CollectionLoader(factory, loader) => {
                    let _ = factory.UnregisterFontCollectionLoader(loader);
                }
                Self::Released => {}
            }
        }
    }
}
