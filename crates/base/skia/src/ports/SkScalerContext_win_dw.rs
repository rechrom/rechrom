//! Translation of src/ports/SkScalerContext_win_dw.h and
//! SkScalerContext_win_dw.cpp (Skia cacf77bdba7b): SkScalerContext_DW, the
//! DirectWrite glyph scaler Chromium rasterizes every Windows glyph with.
//!
//! Mapped: the rendering / measuring mode selection of the constructor
//! (ALIASED, GDI_CLASSIC, NATURAL, NATURAL_SYMMETRIC per gasp, embedded bitmap
//! strikes, bytecode hints and size; grayscale vs ClearType antialiasing; grid
//! fitting), advances (setAdvance), DirectWrite glyph run analysis bounds and
//! alpha textures (generateDWMetrics, getDWMaskBits, generateDWImage) with the
//! BW / A8 / LCD16 conversions and the mask-gamma preblend, outlines through
//! IDWriteFontFace::GetGlyphRunOutline (generatePath), the path fallback, and
//! font metrics (generateFontMetrics).
//!
//! Not mapped yet: the color glyph formats (COLRv1 through IDWritePaintReader,
//! COLR through IDWriteFactory2::TranslateColorGlyphRun, SVG and PNG glyph
//! images through IDWriteFontFace4, and their drawables;
//! SkScalerContext_win_dw.cpp:433-1486, 1619-1776, 2196-2398, 2455-2503). A
//! color font's glyphs therefore take the monochrome DirectWrite path below,
//! as Rechrom's Fontations scaler also renders color glyphs by outline today.
#![cfg(windows)]

use crate::include::core::SkFontMetrics::SkFontMetrics;
use crate::include::core::SkFontTypes::SkFontHinting;
use crate::src::core::SkGlyph::SkGlyph;
use crate::src::core::SkMask::Format;
use crate::src::core::SkMatrix::SkMatrix;
use crate::src::core::SkPathBuilder::SkPathBuilder;
use crate::src::core::SkPoint::SkPoint;
use crate::src::core::SkRect::SkRect;
use crate::src::core::SkScalerContext::{
    flags, GeneratedPath, GlyphMetrics, PreMatrixScale, SkScalerContext, SkScalerContextRec,
};
use crate::src::ports::SkTypeface_win_dw::DWriteFontTypeface;
use crate::src::utils::win::SkDWrite::*;
use crate::src::utils::win::SkDWriteGeometrySink::SkDWriteGeometrySink;
use crate::src::utils::win::SkTScopedComPtr::{SkTScopedComPtr, FAILED, SK_TRACEHR};
use core::ffi::c_void;
use core::ptr::NonNull;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

// Source: SkScalerContext_win_dw.cpp:54
const kSkShowTextBlitCoverage: bool = false;

/* Note:
 * In versions 8 and 8.1 of Windows, some calls in DWrite are not thread safe.
 * The mutex returned from maybe_dw_mutex protects the calls that are
 * problematic.
 */
// Source: SkScalerContext_win_dw.cpp:61-103 maybe_dw_mutex, Exclusive, Shared.
static DW_MUTEX: RwLock<()> = RwLock::new(());

fn maybe_dw_mutex(typeface: &DWriteFontTypeface) -> Option<&'static RwLock<()>> {
    typeface.fDWriteFontFace4.is_null().then_some(&DW_MUTEX)
}
fn Exclusive(lock: Option<&'static RwLock<()>>) -> Option<RwLockWriteGuard<'static, ()>> {
    lock.map(|lock| lock.write().unwrap_or_else(|error| error.into_inner()))
}
fn Shared(lock: Option<&'static RwLock<()>>) -> Option<RwLockReadGuard<'static, ()>> {
    lock.map(|lock| lock.read().unwrap_or_else(|error| error.into_inner()))
}

// Source: SkScalerContext_win_dw.cpp:105-107
fn isLCD(rec: &SkScalerContextRec) -> bool {
    Format::kLCD16_Format == rec.fMaskFormat
}

fn be16(table: &[u8], at: usize) -> Option<u16> {
    table.get(at..at + 2).map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
}
fn be32(table: &[u8], at: usize) -> Option<u32> {
    table
        .get(at..at + 4)
        .map(|bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

// Source: SkScalerContext_win_dw.cpp:109-122 is_hinted: a TrueType maxp
// (SkOTTableMaximumProfile::Version::TT, 32 bytes, version 1.0) with a
// nonzero maxSizeOfInstructions (offset 26).
fn is_hinted(typeface: &DWriteFontTypeface) -> bool {
    let _l = Exclusive(maybe_dw_mutex(typeface));
    let maxp = AutoDWriteTable::new(&typeface.fDWriteFontFace, DWRITE_MAKE_OPENTYPE_TAG(b"maxp"));
    let Some(maxp) = maxp.bytes() else {
        return false;
    };
    if maxp.len() < 32 {
        return false;
    }
    if be32(maxp, 0) != Some(0x0001_0000) {
        return false;
    }
    be16(maxp, 26) != Some(0)
}

// Source: SkScalerContext_win_dw.cpp:124-133
/** A GaspRange is inclusive, [min, max]. */
#[derive(Clone, Copy)]
struct GaspRange {
    fMin: i32,
    fMax: i32,
    fVersion: i32,
    /// SkOTTableGridAndScanProcedure::GaspRange::behavior in host order.
    fFlags: u16,
}
// SkOTTable_gasp.h behavior bits.
const GASP_GRIDFIT: u16 = 1 << 0;
const GASP_SYMMETRIC_SMOOTHING: u16 = 1 << 3;

// Source: SkScalerContext_win_dw.cpp:135-172 get_gasp_range.
fn get_gasp_range(typeface: &DWriteFontTypeface, size: i32, range: &mut GaspRange) -> bool {
    let gasp = AutoDWriteTable::new(&typeface.fDWriteFontFace, DWRITE_MAKE_OPENTYPE_TAG(b"gasp"));
    let Some(gasp) = gasp.bytes() else {
        return false;
    };
    if gasp.len() < 4 {
        return false;
    }
    let version = be16(gasp, 0).unwrap_or(u16::MAX);
    if version != 0 && version != 1 {
        return false;
    }
    let num_ranges = be16(gasp, 2).unwrap_or(0) as usize;
    if num_ranges > 1024 || gasp.len() < 4 + 4 * num_ranges {
        return false;
    }
    let mut min_ppem = -1;
    for i in 0..num_ranges {
        let max_ppem = i32::from(be16(gasp, 4 + i * 4).unwrap_or(0));
        if min_ppem < size && size <= max_ppem {
            range.fMin = min_ppem + 1;
            range.fMax = max_ppem;
            range.fVersion = i32::from(version);
            range.fFlags = be16(gasp, 4 + i * 4 + 2).unwrap_or(0);
            return true;
        }
        min_ppem = max_ppem;
    }
    false
}

// Source: SkScalerContext_win_dw.cpp:173-178
/** If the rendering mode for the specified 'size' is gridfit, then place
 *  the gridfit range into 'range'. Otherwise, leave 'range' alone.
 */
fn is_gridfit_only(flags: u16) -> bool {
    flags == GASP_GRIDFIT
}

// Source: SkScalerContext_win_dw.cpp:180-253 has_bitmap_strike. EBLC
// BitmapSizeTable records are 48 bytes (startGlyphIndex 40, endGlyphIndex
// 42, ppemX 44, ppemY 45); EBSC BitmapScaleTable records are 28 bytes (ppemX
// 24, ppemY 25).
fn has_bitmap_strike(typeface: &DWriteFontTypeface, range: GaspRange) -> bool {
    let _l = Exclusive(maybe_dw_mutex(typeface));
    {
        let eblc = AutoDWriteTable::new(&typeface.fDWriteFontFace, DWRITE_MAKE_OPENTYPE_TAG(b"EBLC"));
        let Some(eblc) = eblc.bytes() else {
            return false;
        };
        if eblc.len() < 8 {
            return false;
        }
        if be32(eblc, 0) != Some(0x0002_0000) {
            return false;
        }
        let num_sizes = be32(eblc, 4).unwrap_or(u32::MAX) as usize;
        if num_sizes > 1024 || eblc.len() < 8 + 48 * num_sizes {
            return false;
        }
        for i in 0..num_sizes {
            let size_table = &eblc[8 + i * 48..8 + (i + 1) * 48];
            let (ppem_x, ppem_y) = (i32::from(size_table[44]), i32::from(size_table[45]));
            if ppem_x == ppem_y && range.fMin <= ppem_x && ppem_x <= range.fMax {
                // TODO: determine if we should dig through IndexSubTableArray/IndexSubTable
                // to determine the actual number of glyphs with bitmaps.

                // TODO: Ensure that the bitmaps actually cover a significant portion of the strike.

                // TODO: Ensure that the bitmaps are bi-level?
                // The source compares the SK_OT_USHORT fields as stored
                // (big-endian, unswapped); read them the same way.
                let start = u32::from(u16::from_ne_bytes([size_table[40], size_table[41]]));
                let end = u32::from(u16::from_ne_bytes([size_table[42], size_table[43]]));
                if end >= start + 3 {
                    return true;
                }
            }
        }
    }
    {
        let ebsc = AutoDWriteTable::new(&typeface.fDWriteFontFace, DWRITE_MAKE_OPENTYPE_TAG(b"EBSC"));
        let Some(ebsc) = ebsc.bytes() else {
            return false;
        };
        if ebsc.len() < 8 {
            return false;
        }
        if be32(ebsc, 0) != Some(0x0002_0000) {
            return false;
        }
        let num_sizes = be32(ebsc, 4).unwrap_or(u32::MAX) as usize;
        if num_sizes > 1024 || ebsc.len() < 8 + 28 * num_sizes {
            return false;
        }
        for i in 0..num_sizes {
            let scale_table = &ebsc[8 + i * 28..8 + (i + 1) * 28];
            let (ppem_x, ppem_y) = (i32::from(scale_table[24]), i32::from(scale_table[25]));
            if ppem_x == ppem_y && range.fMin <= ppem_x && ppem_x <= range.fMax {
                // EBSC tables are normally only found in bitmap only fonts.
                return true;
            }
        }
    }
    false
}

// Source: SkScalerContext_win_dw.cpp:255-264
fn both_zero(a: f32, b: f32) -> bool {
    0.0 == a && 0.0 == b
}
// returns false if there is any non-90-rotation or skew
fn is_axis_aligned(rec: &SkScalerContextRec) -> bool {
    0.0 == rec.fPreSkewX
        && (both_zero(rec.fPost2x2[0][1], rec.fPost2x2[1][0])
            || both_zero(rec.fPost2x2[0][0], rec.fPost2x2[1][1]))
}

// SkScalar helpers (include/core/SkScalar.h, SkFixed.h).
fn SkScalarRoundToScalar(x: f32) -> f32 {
    (x + 0.5).floor()
}
fn SkScalarRoundToInt(x: f32) -> i32 {
    (x + 0.5).floor() as i32
}
fn SkFixedToFloat(x: i32) -> f32 {
    x as f32 * 1.525_878_906_25e-5
}

// Source: src/ports/SkScalerContext_win_dw.h:44-54 ScalerContextBits.
mod ScalerContextBits {
    pub const NONE: u16 = 0;
    pub const DW: u16 = 1;
    pub const DW_1: u16 = 2;
    #[allow(dead_code)]
    pub const PNG: u16 = 3;
    #[allow(dead_code)]
    pub const SVG: u16 = 4;
    #[allow(dead_code)]
    pub const COLR: u16 = 5;
    #[allow(dead_code)]
    pub const COLRv1: u16 = 6;
    pub const PATH: u16 = 7;
}

// Source: src/ports/SkScalerContext_win_dw.h:27-114
pub struct SkScalerContext_DW {
    fBase: SkScalerContext,
    // The DirectWrite typeface owned by the proxy SkTypeface the base holds;
    // it outlives every scaler it creates (getDWriteTypeface()).
    fTypeface: NonNull<DWriteFontTypeface>,
    fBits: Vec<u8>,
    /** The total matrix without the text height scale. */
    fSkXform: SkMatrix,
    /** The total matrix without the text height scale. */
    fXform: DWRITE_MATRIX,
    /** The text size to render with. */
    fTextSizeRender: f32,
    /** The text size to measure with. */
    fTextSizeMeasure: f32,
    fGlyphCount: i32,
    fRenderingMode: DWRITE_RENDERING_MODE,
    fTextureType: DWRITE_TEXTURE_TYPE,
    fMeasuringMode: DWRITE_MEASURING_MODE,
    fAntiAliasMode: DWRITE_TEXT_ANTIALIAS_MODE,
    fGridFitMode: DWRITE_GRID_FIT_MODE,
}

impl SkScalerContext_DW {
    /// The typeface with a lifetime independent of `self`'s borrows.
    fn getDWriteTypeface<'a>(&self) -> &'a DWriteFontTypeface {
        unsafe { &*self.fTypeface.as_ptr() }
    }

    // Source: SkScalerContext_win_dw.cpp:268-428
    /// Safety: `typeface` is the live SkTypeface whose virtuals are
    /// `dw_typeface`; both outlive the scaler.
    pub unsafe fn new(
        dw_typeface: &DWriteFontTypeface,
        typeface: NonNull<crate::src::core::SkTypeface::SkTypeface>,
        effects: &crate::src::core::SkScalerContext::SkScalerContextEffects<'_>,
        desc: &crate::src::core::SkDescriptor::SkDescriptor,
        path_owner: &crate::include::core::SkRefCnt::sk_sp<dyn crate::src::core::SkPathEffect::SkPathEffect>,
        mask_owner: Option<&std::sync::Arc<dyn crate::src::core::SkMaskFilter::SkMaskFilter>>,
    ) -> Self {
        let base = unsafe { SkScalerContext::new(typeface, effects, desc, path_owner, mask_owner) };
        let fRec = *base.getRec();
        let fGlyphCount = i32::from(unsafe { dw_typeface.fDWriteFontFace.GetGlyphCount() });

        // In general, all glyphs should use NATURAL_SYMMETRIC
        // except when bi-level rendering is requested or there are embedded
        // bi-level bitmaps (and the embedded bitmap flag is set and no rotation).
        //
        // DirectWrite's IDWriteFontFace::GetRecommendedRenderingMode does not do
        // this. As a result, determine the actual size of the text and then see if
        // there are any embedded bi-level bitmaps of that size. If there are, then
        // force bitmaps by requesting bi-level rendering.
        //
        // FreeType allows for separate ppemX and ppemY, but DirectWrite assumes
        // square pixels and only uses ppemY. Therefore the transform must track any
        // non-uniform x-scale.
        //
        // Also, rotated glyphs should have the same absolute advance widths as
        // horizontal glyphs and the subpixel flag should not affect glyph shapes.

        let mut scale = SkPoint::make(0.0, 0.0);
        let mut fSkXform = SkMatrix::default();
        fRec.compute_matrices(PreMatrixScale::Vertical, &mut scale, &mut fSkXform, None, None, None);

        let fXform = DWRITE_MATRIX {
            m11: fSkXform.getScaleX(),
            m12: fSkXform.getSkewY(),
            m21: fSkXform.getSkewX(),
            m22: fSkXform.getScaleY(),
            dx: 0.0,
            dy: 0.0,
        };

        // realTextSize is the actual device size we want (as opposed to the size the user requested).
        // gdiTextSize is the size we request when GDI compatible.
        // If the scale is negative, this means the matrix will do the flip anyway.
        let real_text_size = scale.fY;
        // Due to floating point math, the lower bits are suspect. Round carefully.
        let mut gdi_text_size = SkScalarRoundToScalar(real_text_size * 64.0) / 64.0;
        if gdi_text_size == 0.0 {
            gdi_text_size = 1.0;
        }

        let bitmap_requested = fRec.fFlags & flags::EMBEDDED_BITMAP_TEXT != 0;
        let mut treat_like_bitmap = false;
        let mut axis_aligned_bitmap = false;
        if bitmap_requested {
            // When embedded bitmaps are requested, treat the entire range like
            // a bitmap strike if the range is gridfit only and contains a bitmap.
            let bitmap_ppem = gdi_text_size as i32;
            let mut range = GaspRange {
                fMin: bitmap_ppem,
                fMax: bitmap_ppem,
                fVersion: 0,
                fFlags: 0,
            };
            if get_gasp_range(dw_typeface, bitmap_ppem, &mut range) {
                if !is_gridfit_only(range.fFlags) {
                    range = GaspRange {
                        fMin: bitmap_ppem,
                        fMax: bitmap_ppem,
                        fVersion: 0,
                        fFlags: 0,
                    };
                }
            }
            treat_like_bitmap = has_bitmap_strike(dw_typeface, range);

            axis_aligned_bitmap = is_axis_aligned(&fRec);
        }

        let mut range = GaspRange {
            fMin: 0,
            fMax: 0xFFFF,
            fVersion: 0,
            fFlags: 0,
        };

        let fTextSizeRender;
        let mut fRenderingMode;
        let mut fTextureType;
        let mut fTextSizeMeasure;
        let mut fMeasuringMode;
        // If the user requested aliased, do so with aliased compatible metrics.
        if Format::kBW_Format == fRec.fMaskFormat {
            fTextSizeRender = gdi_text_size;
            fRenderingMode = DWRITE_RENDERING_MODE_ALIASED;
            fTextureType = DWRITE_TEXTURE_ALIASED_1x1;
            fTextSizeMeasure = gdi_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_GDI_CLASSIC;

        // If we can use a bitmap, use gdi classic rendering and measurement.
        // This will not always provide a bitmap, but matches expected behavior.
        } else if treat_like_bitmap && axis_aligned_bitmap {
            fTextSizeRender = gdi_text_size;
            fRenderingMode = DWRITE_RENDERING_MODE_GDI_CLASSIC;
            fTextureType = DWRITE_TEXTURE_CLEARTYPE_3x1;
            fTextSizeMeasure = gdi_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_GDI_CLASSIC;

        // If rotated but the horizontal text could have used a bitmap,
        // render high quality rotated glyphs but measure using bitmap metrics.
        } else if treat_like_bitmap {
            fTextSizeRender = gdi_text_size;
            fRenderingMode = DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC;
            fTextureType = DWRITE_TEXTURE_CLEARTYPE_3x1;
            fTextSizeMeasure = gdi_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_GDI_CLASSIC;

        // If the font has a gasp table version 1, use it to determine symmetric rendering.
        } else if get_gasp_range(dw_typeface, SkScalarRoundToInt(gdi_text_size), &mut range)
            && range.fVersion >= 1
        {
            fTextSizeRender = real_text_size;
            fRenderingMode = if range.fFlags & GASP_SYMMETRIC_SMOOTHING != 0 {
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC
            } else {
                DWRITE_RENDERING_MODE_NATURAL
            };
            fTextureType = DWRITE_TEXTURE_CLEARTYPE_3x1;
            fTextSizeMeasure = real_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_NATURAL;

        // If the requested size is above 20px or there are no bytecode hints, use symmetric rendering.
        } else if real_text_size > 20.0 || !is_hinted(dw_typeface) {
            fTextSizeRender = real_text_size;
            fRenderingMode = DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC;
            fTextureType = DWRITE_TEXTURE_CLEARTYPE_3x1;
            fTextSizeMeasure = real_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_NATURAL;

        // Fonts with hints, no gasp or gasp version 0, and below 20px get non-symmetric rendering.
        // Often such fonts have hints which were only tested with GDI ClearType classic.
        // Some of these fonts rely on drop out control in the y direction in order to be legible.
        // Tenor Sans
        //    https://fonts.google.com/specimen/Tenor+Sans
        // Gill Sans W04
        //    https://cdn.leagueoflegends.com/lolkit/1.1.9/resources/fonts/gill-sans-w04-book.woff
        //    https://na.leagueoflegends.com/en/news/game-updates/patch/patch-410-notes
        // See https://crbug.com/385897
        } else {
            fTextSizeRender = gdi_text_size;
            fRenderingMode = DWRITE_RENDERING_MODE_NATURAL;
            fTextureType = DWRITE_TEXTURE_CLEARTYPE_3x1;
            fTextSizeMeasure = real_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_NATURAL;
        }

        // DirectWrite2 allows for grayscale hinting.
        let mut fAntiAliasMode = DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE;
        if !dw_typeface.fFactory2.is_null()
            && !dw_typeface.fDWriteFontFace2.is_null()
            && Format::kA8_Format == fRec.fMaskFormat
            && fRec.fFlags & flags::GEN_A8_FROM_LCD == 0
        {
            // DWRITE_TEXTURE_ALIASED_1x1 is now misnamed, it must also be used with grayscale.
            fTextureType = DWRITE_TEXTURE_ALIASED_1x1;
            fAntiAliasMode = DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE;
        }

        // DirectWrite2 allows hinting to be disabled.
        let mut fGridFitMode = DWRITE_GRID_FIT_MODE_ENABLED;
        if fRec.get_hinting() == SkFontHinting::kNone {
            fGridFitMode = DWRITE_GRID_FIT_MODE_DISABLED;
            if fRenderingMode != DWRITE_RENDERING_MODE_ALIASED {
                fRenderingMode = DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC;
            }
        }

        if base.isLinearMetrics() {
            fTextSizeMeasure = real_text_size;
            fMeasuringMode = DWRITE_MEASURING_MODE_NATURAL;
        }

        // The GDI measuring modes don't seem to work well with CBDT fonts (DWrite.dll 10.0.18362.836).
        if fMeasuringMode != DWRITE_MEASURING_MODE_NATURAL {
            let cbdt = AutoDWriteTable::new(&dw_typeface.fDWriteFontFace, DWRITE_MAKE_OPENTYPE_TAG(b"CBDT"));
            if cbdt.fExists != 0 {
                fMeasuringMode = DWRITE_MEASURING_MODE_NATURAL;
            }
        }
        Self {
            fBase: base,
            fTypeface: NonNull::from(dw_typeface),
            fBits: Vec::new(),
            fSkXform,
            fXform,
            fTextSizeRender,
            fTextSizeMeasure,
            fGlyphCount,
            fRenderingMode,
            fTextureType,
            fMeasuringMode,
            fAntiAliasMode,
            fGridFitMode,
        }
    }

    // Source: SkScalerContext_win_dw.cpp:1488-1538 setAdvance.
    fn setAdvance(&self, glyph: &SkGlyph, advance: &mut SkPoint) -> bool {
        *advance = SkPoint::make(0.0, 0.0);
        let glyph_id = glyph.getGlyphID();
        let typeface = self.getDWriteTypeface();

        // DirectWrite treats all out of bounds glyph ids as having the same data as glyph 0.
        // For consistency with all other backends, treat out of range glyph ids as an error.
        if self.fGlyphCount <= i32::from(glyph_id) {
            return false;
        }

        let mut gm = DWRITE_GLYPH_METRICS::default();
        if DWRITE_MEASURING_MODE_GDI_CLASSIC == self.fMeasuringMode
            || DWRITE_MEASURING_MODE_GDI_NATURAL == self.fMeasuringMode
        {
            let _l = Exclusive(maybe_dw_mutex(typeface));
            let hr = unsafe {
                typeface.fDWriteFontFace.GetGdiCompatibleGlyphMetrics(
                    self.fTextSizeMeasure,
                    1.0, // pixelsPerDip
                    // This parameter does not act like the lpmat2 parameter to GetGlyphOutlineW.
                    // If it did then GsA here and G_inv below to mapVectors.
                    core::ptr::null(),
                    (DWRITE_MEASURING_MODE_GDI_NATURAL == self.fMeasuringMode) as i32,
                    &glyph_id,
                    1,
                    &mut gm,
                    0,
                )
            };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not get gdi compatible glyph metrics.");
                return false;
            }
        } else {
            let _l = Exclusive(maybe_dw_mutex(typeface));
            let hr = unsafe { typeface.fDWriteFontFace.GetDesignGlyphMetrics(&glyph_id, 1, &mut gm, 0) };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not get design metrics.");
                return false;
            }
        }

        let mut dwfm = DWRITE_FONT_METRICS::default();
        {
            let _l = Shared(maybe_dw_mutex(typeface));
            unsafe { typeface.fDWriteFontFace.GetMetrics(&mut dwfm) };
        }
        let advance_x = self.fTextSizeMeasure * gm.advanceWidth as f32 / f32::from(dwfm.designUnitsPerEm);

        *advance = SkPoint::make(advance_x, 0.0);
        if DWRITE_MEASURING_MODE_GDI_CLASSIC == self.fMeasuringMode
            || DWRITE_MEASURING_MODE_GDI_NATURAL == self.fMeasuringMode
        {
            // DirectWrite produced 'compatible' metrics, but while close,
            // the end result is not always an integer as it would be with GDI.
            advance.fX = SkScalarRoundToScalar(advance.fX);
        }
        *advance = self.fSkXform.mapVector(*advance);
        true
    }

    /// The glyph run analysis both generateDWMetrics and getDWMaskBits create.
    fn createGlyphRunAnalysis(
        &mut self,
        glyph: &SkGlyph,
        rendering_mode: DWRITE_RENDERING_MODE,
    ) -> Option<SkTScopedComPtr<IDWriteGlyphRunAnalysis>> {
        let typeface = self.getDWriteTypeface();

        self.fXform.dx = SkFixedToFloat(glyph.getSubXFixed());
        self.fXform.dy = SkFixedToFloat(glyph.getSubYFixed());

        let advance = 0.0f32;
        let glyph_id = glyph.getGlyphID();
        let offset = DWRITE_GLYPH_OFFSET {
            advanceOffset: 0.0,
            ascenderOffset: 0.0,
        };
        let run = DWRITE_GLYPH_RUN {
            fontFace: typeface.fDWriteFontFace.get(),
            fontEmSize: self.fTextSizeRender,
            glyphCount: 1,
            glyphIndices: &glyph_id,
            glyphAdvances: &advance,
            glyphOffsets: &offset,
            isSideways: 0,
            bidiLevel: 0,
        };

        let mut glyph_run_analysis = SkTScopedComPtr::<IDWriteGlyphRunAnalysis>::default();
        let _l = Exclusive(maybe_dw_mutex(typeface));
        // IDWriteFactory2::CreateGlyphRunAnalysis is very bad at aliased glyphs.
        let hr = if let Some(factory2) = typeface.fFactory2.as_ref().filter(|_| {
            self.fGridFitMode == DWRITE_GRID_FIT_MODE_DISABLED
                || self.fAntiAliasMode == DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE
        }) {
            unsafe {
                factory2.CreateGlyphRunAnalysis(
                    &run,
                    &self.fXform,
                    rendering_mode,
                    self.fMeasuringMode,
                    self.fGridFitMode,
                    self.fAntiAliasMode,
                    0.0, // baselineOriginX,
                    0.0, // baselineOriginY,
                    glyph_run_analysis.put(),
                )
            }
        } else {
            unsafe {
                typeface.fFactory.CreateGlyphRunAnalysis(
                    &run,
                    1.0, // pixelsPerDip,
                    &self.fXform,
                    rendering_mode,
                    self.fMeasuringMode,
                    0.0, // baselineOriginX,
                    0.0, // baselineOriginY,
                    glyph_run_analysis.put(),
                )
            }
        };
        if FAILED(hr) || glyph_run_analysis.is_null() {
            SK_TRACEHR(hr, "Could not create glyph run analysis.");
            return None;
        }
        Some(glyph_run_analysis)
    }

    // Source: SkScalerContext_win_dw.cpp:1540-1617 generateDWMetrics.
    fn generateDWMetrics(
        &mut self,
        glyph: &SkGlyph,
        rendering_mode: DWRITE_RENDERING_MODE,
        texture_type: DWRITE_TEXTURE_TYPE,
        bounds: &mut SkRect,
    ) -> bool {
        //Measure raster size.
        let Some(glyph_run_analysis) = self.createGlyphRunAnalysis(glyph, rendering_mode) else {
            return false;
        };
        let typeface = self.getDWriteTypeface();
        let mut bbox = RECT::default();
        {
            let _l = Shared(maybe_dw_mutex(typeface));
            let hr = unsafe { glyph_run_analysis.GetAlphaTextureBounds(texture_type, &mut bbox) };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not get texture bounds.");
                return false;
            }
        }

        // GetAlphaTextureBounds succeeds but sometimes returns empty bounds like
        // { 0x80000000, 0x80000000, 0x80000000, 0x80000000 }
        // for small but not quite zero and large (but not really large) glyphs,
        // Only set as non-empty if the returned bounds are non-empty.
        if bbox.left >= bbox.right || bbox.top >= bbox.bottom {
            return false;
        }

        *bounds = SkRect::MakeLTRB(bbox.left as f32, bbox.top as f32, bbox.right as f32, bbox.bottom as f32);
        true
    }

    // Source: SkScalerContext_win_dw.cpp:1928-1975 BilevelToBW.
    unsafe fn BilevelToBW(mut src: *const u8, glyph: &SkGlyph, image_buffer: *mut c_void) {
        let width = glyph.width();
        let dst_rb = ((width + 7) >> 3) as usize;
        let mut dst = image_buffer.cast::<u8>();

        let byte_count = width >> 3;
        let bit_count = width & 7;

        unsafe {
            for _y in 0..glyph.height() {
                if byte_count > 0 {
                    for i in 0..byte_count as usize {
                        let mut byte = 0u8;
                        byte |= src.add(0).read() & (1 << 7);
                        byte |= src.add(1).read() & (1 << 6);
                        byte |= src.add(2).read() & (1 << 5);
                        byte |= src.add(3).read() & (1 << 4);
                        byte |= src.add(4).read() & (1 << 3);
                        byte |= src.add(5).read() & (1 << 2);
                        byte |= src.add(6).read() & (1 << 1);
                        byte |= src.add(7).read() & (1 << 0);
                        dst.add(i).write(byte);
                        src = src.add(8);
                    }
                }
                if bit_count > 0 {
                    let mut byte = 0u8;
                    let mut mask = 0x80u8;
                    for i in 0..bit_count as usize {
                        byte |= src.add(i).read() & mask;
                        mask >>= 1;
                    }
                    dst.add(byte_count as usize).write(byte);
                }
                src = src.add(bit_count as usize);
                dst = dst.add(dst_rb);
            }
        }
        let _ = kSkShowTextBlitCoverage;
    }

    // Source: SkScalerContext_win_dw.cpp:1977-1995 GrayscaleToA8.
    unsafe fn GrayscaleToA8<const APPLY_PREBLEND: bool>(
        mut src: *const u8,
        glyph: &SkGlyph,
        image_buffer: *mut c_void,
        table8: Option<&[u8; 256]>,
    ) {
        use crate::src::core::SkMaskGamma::sk_apply_lut_if;
        let dst_rb = glyph.rowBytes();
        let width = glyph.width() as usize;
        let mut dst = image_buffer.cast::<u8>();
        unsafe {
            for _y in 0..glyph.height() {
                for i in 0..width {
                    let a = u32::from(src.read());
                    src = src.add(1);
                    dst.add(i).write(sk_apply_lut_if::<APPLY_PREBLEND>(a, table8) as u8);
                }
                dst = dst.add(dst_rb);
            }
        }
    }

    // Source: SkScalerContext_win_dw.cpp:1997-2017 RGBToA8.
    unsafe fn RGBToA8<const APPLY_PREBLEND: bool>(
        mut src: *const u8,
        glyph: &SkGlyph,
        image_buffer: *mut c_void,
        table8: Option<&[u8; 256]>,
    ) {
        use crate::src::core::SkMaskGamma::sk_apply_lut_if;
        let dst_rb = glyph.rowBytes();
        let width = glyph.width() as usize;
        let mut dst = image_buffer.cast::<u8>();
        unsafe {
            for _y in 0..glyph.height() {
                for i in 0..width {
                    let r = u32::from(src.read());
                    let g = u32::from(src.add(1).read());
                    let b = u32::from(src.add(2).read());
                    src = src.add(3);
                    dst.add(i)
                        .write(sk_apply_lut_if::<APPLY_PREBLEND>((r + g + b) / 3, table8) as u8);
                }
                dst = dst.add(dst_rb);
            }
        }
    }

    // Source: SkScalerContext_win_dw.cpp:2019-2049 RGBToLcd16.
    unsafe fn RGBToLcd16<const APPLY_PREBLEND: bool, const RGB: bool>(
        mut src: *const u8,
        glyph: &SkGlyph,
        image_buffer: *mut c_void,
        table_r: Option<&[u8; 256]>,
        table_g: Option<&[u8; 256]>,
        table_b: Option<&[u8; 256]>,
    ) {
        use crate::src::core::SkMaskGamma::sk_apply_lut_if;
        let dst_rb = glyph.rowBytes();
        let width = glyph.width() as usize;
        let mut dst = image_buffer.cast::<u16>();
        unsafe {
            for _y in 0..glyph.height() {
                for i in 0..width {
                    let (r, g, b);
                    if RGB {
                        r = sk_apply_lut_if::<APPLY_PREBLEND>(u32::from(src.read()), table_r);
                        g = sk_apply_lut_if::<APPLY_PREBLEND>(u32::from(src.add(1).read()), table_g);
                        b = sk_apply_lut_if::<APPLY_PREBLEND>(u32::from(src.add(2).read()), table_b);
                    } else {
                        b = sk_apply_lut_if::<APPLY_PREBLEND>(u32::from(src.read()), table_b);
                        g = sk_apply_lut_if::<APPLY_PREBLEND>(u32::from(src.add(1).read()), table_g);
                        r = sk_apply_lut_if::<APPLY_PREBLEND>(u32::from(src.add(2).read()), table_r);
                    }
                    src = src.add(3);
                    dst.add(i)
                        .write(crate::src::core::SkColorData::SkPack888ToRGB16(r, g, b) as u16);
                }
                dst = dst.cast::<u8>().add(dst_rb).cast();
            }
        }
    }

    // Source: SkScalerContext_win_dw.cpp:2051-2136 getDWMaskBits.
    fn getDWMaskBits(
        &mut self,
        glyph: &SkGlyph,
        rendering_mode: DWRITE_RENDERING_MODE,
        texture_type: DWRITE_TEXTURE_TYPE,
    ) -> Option<*const u8> {
        let mut size_needed = (glyph.width() * glyph.height()) as usize;
        if DWRITE_TEXTURE_CLEARTYPE_3x1 == texture_type {
            size_needed *= 3;
        }
        if size_needed > self.fBits.len() {
            self.fBits.resize(size_needed, 0);
        }

        // erase
        self.fBits[..size_needed].fill(0);

        let glyph_run_analysis = self.createGlyphRunAnalysis(glyph, rendering_mode)?;
        let typeface = self.getDWriteTypeface();
        //NOTE: this assumes that the glyph has already been measured
        //with an exact same glyph run analysis.
        let bbox = RECT {
            left: glyph.left(),
            top: glyph.top(),
            right: glyph.left() + glyph.width(),
            bottom: glyph.top() + glyph.height(),
        };
        {
            let _l = Shared(maybe_dw_mutex(typeface));
            let hr = unsafe {
                glyph_run_analysis.CreateAlphaTexture(
                    texture_type,
                    &bbox,
                    self.fBits.as_mut_ptr(),
                    size_needed as u32,
                )
            };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not draw mask.");
                return None;
            }
        }
        Some(self.fBits.as_ptr())
    }

    // Source: SkScalerContext_win_dw.cpp:2138-2194 generateDWImage.
    fn generateDWImage(&mut self, glyph: &SkGlyph, image_buffer: *mut c_void) -> bool {
        //Create the mask.
        let format = glyph.extraBits();
        let mut rendering_mode = self.fRenderingMode;
        let mut texture_type = self.fTextureType;
        if format == ScalerContextBits::DW_1 {
            rendering_mode = DWRITE_RENDERING_MODE_ALIASED;
            texture_type = DWRITE_TEXTURE_ALIASED_1x1;
        }
        let Some(bits) = self.getDWMaskBits(glyph, rendering_mode, texture_type) else {
            unsafe { core::ptr::write_bytes(image_buffer.cast::<u8>(), 0, glyph.imageSize()) };
            return false;
        };

        //Copy the mask into the glyph.
        let src = bits;
        let pre_blend = &self.fBase.fPreBlend;
        let applicable = pre_blend.is_applicable();
        let (table_r, table_g, table_b) = (pre_blend.channel(0), pre_blend.channel(1), pre_blend.channel(2));
        unsafe {
            if DWRITE_RENDERING_MODE_ALIASED == rendering_mode {
                debug_assert!(Format::kBW_Format == glyph.maskFormat());
                debug_assert!(DWRITE_TEXTURE_ALIASED_1x1 == texture_type);
                Self::BilevelToBW(src, glyph, image_buffer);
            } else if !isLCD(self.fBase.getRec()) {
                if texture_type == DWRITE_TEXTURE_ALIASED_1x1 {
                    if applicable {
                        Self::GrayscaleToA8::<true>(src, glyph, image_buffer, table_g);
                    } else {
                        Self::GrayscaleToA8::<false>(src, glyph, image_buffer, table_g);
                    }
                } else if applicable {
                    Self::RGBToA8::<true>(src, glyph, image_buffer, table_g);
                } else {
                    Self::RGBToA8::<false>(src, glyph, image_buffer, table_g);
                }
            } else {
                debug_assert!(Format::kLCD16_Format == glyph.maskFormat());
                let bgr = self.fBase.getRec().fFlags & flags::LCD_BGR_ORDER != 0;
                match (applicable, bgr) {
                    (true, true) => Self::RGBToLcd16::<true, false>(src, glyph, image_buffer, table_r, table_g, table_b),
                    (true, false) => Self::RGBToLcd16::<true, true>(src, glyph, image_buffer, table_r, table_g, table_b),
                    (false, true) => Self::RGBToLcd16::<false, false>(src, glyph, image_buffer, table_r, table_g, table_b),
                    (false, false) => Self::RGBToLcd16::<false, true>(src, glyph, image_buffer, table_r, table_g, table_b),
                }
            }
        }
        true
    }
}

impl crate::src::core::SkScalerContext::SkScalerContextVirtual for SkScalerContext_DW {
    fn base(&self) -> &SkScalerContext {
        &self.fBase
    }
    fn base_mut(&mut self) -> &mut SkScalerContext {
        &mut self.fBase
    }

    // Source: SkScalerContext_win_dw.cpp:1777-1846 generateMetrics. The color
    // branches (cpp:1788-1816) are not mapped; see the file comment.
    unsafe fn generateMetrics(
        &mut self,
        glyph: &SkGlyph,
        _alloc: &mut crate::src::core::SkArenaAlloc::SkArenaAlloc,
    ) -> GlyphMetrics {
        let mut mx = GlyphMetrics::new(glyph.maskFormat());

        mx.extraBits = ScalerContextBits::NONE;

        if !self.setAdvance(glyph, &mut mx.advance) {
            return mx;
        }

        let (rendering_mode, texture_type) = (self.fRenderingMode, self.fTextureType);
        if self.generateDWMetrics(glyph, rendering_mode, texture_type, &mut mx.bounds) {
            mx.extraBits = ScalerContextBits::DW;
            return mx;
        }

        // GetAlphaTextureBounds succeeds but returns an empty RECT if there are no
        // glyphs of the specified texture type or it is too big for smoothing.
        // When this happens, try with the alternate texture type.
        if DWRITE_TEXTURE_ALIASED_1x1 != self.fTextureType
            || DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE == self.fAntiAliasMode
        {
            if self.generateDWMetrics(
                glyph,
                DWRITE_RENDERING_MODE_ALIASED,
                DWRITE_TEXTURE_ALIASED_1x1,
                &mut mx.bounds,
            ) {
                mx.maskFormat = Format::kBW_Format;
                mx.extraBits = ScalerContextBits::DW_1;
                return mx;
            }
        }
        // TODO: Try DWRITE_TEXTURE_CLEARTYPE_3x1 if DWRITE_TEXTURE_ALIASED_1x1 fails

        // GetAlphaTextureBounds can fail for various reasons.
        // As a fallback, attempt to generate the metrics and image from the path.
        mx.computeFromPath = true;
        mx.extraBits = ScalerContextBits::PATH;
        mx
    }

    // Source: SkScalerContext_win_dw.cpp:2399-2418 generateImage.
    unsafe fn generateImage(&mut self, glyph: &SkGlyph, image_buffer: *mut c_void) {
        let format = glyph.extraBits();
        if format == ScalerContextBits::DW || format == ScalerContextBits::DW_1 {
            self.generateDWImage(glyph, image_buffer);
        } else if format == ScalerContextBits::PATH {
            let _ = unsafe { self.fBase.generateImageFromPath(glyph, image_buffer) };
        } else {
            // COLRv1 / COLR / SVG / PNG are never assigned until mapped.
            panic!("Bad format");
        }
    }

    // Source: SkScalerContext_win_dw.cpp:2420-2453 generatePath.
    unsafe fn generatePath(&mut self, glyph: &SkGlyph) -> Option<GeneratedPath> {
        let glyph_id = glyph.getGlyphID();

        // DirectWrite treats all out of bounds glyph ids as having the same data as glyph 0.
        // For consistency with all other backends, treat out of range glyph ids as an error.
        if self.fGlyphCount <= i32::from(glyph_id) {
            return None;
        }

        let mut builder = SkPathBuilder::new();
        let geometry_to_path = SkDWriteGeometrySink::Create(&mut builder);
        let typeface = self.getDWriteTypeface();
        {
            let _l = Exclusive(maybe_dw_mutex(typeface));
            //TODO: convert to<->from DIUs? This would make a difference if hinting.
            //It may not be needed, it appears that DirectWrite only hints at em size.
            let hr = unsafe {
                typeface.fDWriteFontFace.GetGlyphRunOutline(
                    self.fTextSizeRender,
                    &glyph_id,
                    core::ptr::null(), //advances
                    core::ptr::null(), //offsets
                    1,                 //num glyphs
                    0,                 //sideways
                    0,                 //rtl
                    geometry_to_path.get(),
                )
            };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not create glyph outline.");
                return None;
            }
        }
        // The sink borrows the builder; release it before using the builder.
        drop(geometry_to_path);

        builder.transform(&self.fSkXform);
        Some(GeneratedPath {
            path: builder.detach(None),
            modified: false,
        })
    }

    // Source: SkScalerContext_win_dw.cpp:1848-1922 generateFontMetrics.
    unsafe fn generateFontMetrics(&mut self, metrics: &mut SkFontMetrics) {
        *metrics = unsafe { core::mem::zeroed() };

        let typeface = self.getDWriteTypeface();
        let font_face = &typeface.fDWriteFontFace;
        let mut dwfm = DWRITE_FONT_METRICS::default();
        if DWRITE_MEASURING_MODE_GDI_CLASSIC == self.fMeasuringMode
            || DWRITE_MEASURING_MODE_GDI_NATURAL == self.fMeasuringMode
        {
            let hr = unsafe {
                font_face.GetGdiCompatibleMetrics(
                    self.fTextSizeRender,
                    1.0, // pixelsPerDip
                    &self.fXform,
                    &mut dwfm,
                )
            };
            if FAILED(hr) {
                SK_TRACEHR(hr, "Could not initialize DWFM with GDI Compatible Metrics.");
                return;
            }
        } else {
            unsafe { font_face.GetMetrics(&mut dwfm) };
        }

        let upem = f32::from(dwfm.designUnitsPerEm);
        let size = self.fTextSizeRender;

        metrics.fAscent = -size * f32::from(dwfm.ascent) / upem;
        metrics.fDescent = size * f32::from(dwfm.descent) / upem;
        metrics.fLeading = size * f32::from(dwfm.lineGap) / upem;
        metrics.fXHeight = size * f32::from(dwfm.xHeight) / upem;
        metrics.fCapHeight = size * f32::from(dwfm.capHeight) / upem;
        metrics.fUnderlineThickness = size * f32::from(dwfm.underlineThickness) / upem;
        metrics.fUnderlinePosition = -(size * f32::from(dwfm.underlinePosition) / upem);
        metrics.fStrikeoutThickness = size * f32::from(dwfm.strikethroughThickness) / upem;
        metrics.fStrikeoutPosition = -(size * f32::from(dwfm.strikethroughPosition) / upem);

        metrics.fFlags |= SkFontMetrics::kUnderlineThicknessIsValid_Flag;
        metrics.fFlags |= SkFontMetrics::kUnderlinePositionIsValid_Flag;
        metrics.fFlags |= SkFontMetrics::kStrikeoutThicknessIsValid_Flag;
        metrics.fFlags |= SkFontMetrics::kStrikeoutPositionIsValid_Flag;

        if let Some(font_face5) = typeface.fDWriteFontFace5.as_ref() {
            if unsafe { font_face5.HasVariations() } != 0 {
                // The bounds are only valid for the default variation.
                metrics.fFlags |= SkFontMetrics::kBoundsInvalid_Flag;
            }
        }

        if let Some(font_face1) = typeface.fDWriteFontFace1.as_ref() {
            let mut dwfm1 = DWRITE_FONT_METRICS1::default();
            unsafe { font_face1.GetMetrics1(&mut dwfm1) };
            metrics.fTop = -size * f32::from(dwfm1.glyphBoxTop) / upem;
            metrics.fBottom = -size * f32::from(dwfm1.glyphBoxBottom) / upem;
            metrics.fXMin = size * f32::from(dwfm1.glyphBoxLeft) / upem;
            metrics.fXMax = size * f32::from(dwfm1.glyphBoxRight) / upem;

            metrics.fMaxCharWidth = metrics.fXMax - metrics.fXMin;
            return;
        }

        // head: version 1.0, xMin 36, yMin 38, xMax 40, yMax 42.
        let head = AutoDWriteTable::new(font_face, DWRITE_MAKE_OPENTYPE_TAG(b"head"));
        if let Some(head) = head.bytes().filter(|head| head.len() >= 54 && be32(head, 0) == Some(0x0001_0000)) {
            let at = |offset| f32::from(be16(head, offset).unwrap_or(0) as i16);
            metrics.fTop = -size * at(42) / upem;
            metrics.fBottom = -size * at(38) / upem;
            metrics.fXMin = size * at(36) / upem;
            metrics.fXMax = size * at(40) / upem;

            metrics.fMaxCharWidth = metrics.fXMax - metrics.fXMin;
            return;
        }

        // The real bounds weren't actually available.
        metrics.fFlags |= SkFontMetrics::kBoundsInvalid_Flag;
        metrics.fTop = metrics.fAscent;
        metrics.fBottom = metrics.fDescent;
    }
}
