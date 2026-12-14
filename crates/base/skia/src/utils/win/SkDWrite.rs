//! Translation of src/utils/win/SkDWrite.h and SkDWrite.cpp (Skia
//! cacf77bdba7b): the shared DirectWrite factory, string and locale
//! conversion and the AutoDWriteTable table lock, plus the DirectWrite
//! interfaces, structures and enumerations the Windows port calls, declared
//! against the Windows SDK 10.0.22621.0 dwrite.h / dwrite_1.h / dwrite_2.h /
//! dwrite_3.h / d2d1.h ABI (vtable slots in header declaration order).
#![cfg(windows)]

use super::SkTScopedComPtr::{
    com_interface, ComInterface, SkTScopedComPtr, BOOL, E_FAIL, GUID, HRESULT, S_OK,
};
use core::ffi::c_void;

// ---------------------------------------------------------------------------
// dwrite*.h enumerations and structures.

pub type DWRITE_RENDERING_MODE = i32;
pub const DWRITE_RENDERING_MODE_DEFAULT: DWRITE_RENDERING_MODE = 0;
pub const DWRITE_RENDERING_MODE_ALIASED: DWRITE_RENDERING_MODE = 1;
pub const DWRITE_RENDERING_MODE_GDI_CLASSIC: DWRITE_RENDERING_MODE = 2;
pub const DWRITE_RENDERING_MODE_GDI_NATURAL: DWRITE_RENDERING_MODE = 3;
pub const DWRITE_RENDERING_MODE_NATURAL: DWRITE_RENDERING_MODE = 4;
pub const DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC: DWRITE_RENDERING_MODE = 5;
pub const DWRITE_RENDERING_MODE_OUTLINE: DWRITE_RENDERING_MODE = 6;

pub type DWRITE_MEASURING_MODE = i32;
pub const DWRITE_MEASURING_MODE_NATURAL: DWRITE_MEASURING_MODE = 0;
pub const DWRITE_MEASURING_MODE_GDI_CLASSIC: DWRITE_MEASURING_MODE = 1;
pub const DWRITE_MEASURING_MODE_GDI_NATURAL: DWRITE_MEASURING_MODE = 2;

pub type DWRITE_TEXTURE_TYPE = i32;
pub const DWRITE_TEXTURE_ALIASED_1x1: DWRITE_TEXTURE_TYPE = 0;
pub const DWRITE_TEXTURE_CLEARTYPE_3x1: DWRITE_TEXTURE_TYPE = 1;

pub type DWRITE_TEXT_ANTIALIAS_MODE = i32;
pub const DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE: DWRITE_TEXT_ANTIALIAS_MODE = 0;
pub const DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE: DWRITE_TEXT_ANTIALIAS_MODE = 1;

pub type DWRITE_GRID_FIT_MODE = i32;
pub const DWRITE_GRID_FIT_MODE_DEFAULT: DWRITE_GRID_FIT_MODE = 0;
pub const DWRITE_GRID_FIT_MODE_DISABLED: DWRITE_GRID_FIT_MODE = 1;
pub const DWRITE_GRID_FIT_MODE_ENABLED: DWRITE_GRID_FIT_MODE = 2;

pub type DWRITE_FONT_FACE_TYPE = i32;
pub const DWRITE_FONT_FACE_TYPE_CFF: DWRITE_FONT_FACE_TYPE = 0;
pub const DWRITE_FONT_FACE_TYPE_TRUETYPE: DWRITE_FONT_FACE_TYPE = 1;
pub const DWRITE_FONT_FACE_TYPE_OPENTYPE_COLLECTION: DWRITE_FONT_FACE_TYPE = 2;
pub const DWRITE_FONT_FACE_TYPE_TRUETYPE_COLLECTION: DWRITE_FONT_FACE_TYPE = 2;

pub type DWRITE_FONT_SIMULATIONS = i32;
pub const DWRITE_FONT_SIMULATIONS_NONE: DWRITE_FONT_SIMULATIONS = 0;
pub const DWRITE_FONT_SIMULATIONS_BOLD: DWRITE_FONT_SIMULATIONS = 1;
pub const DWRITE_FONT_SIMULATIONS_OBLIQUE: DWRITE_FONT_SIMULATIONS = 2;

pub type DWRITE_FONT_STYLE = i32;
pub const DWRITE_FONT_STYLE_NORMAL: DWRITE_FONT_STYLE = 0;
pub const DWRITE_FONT_STYLE_OBLIQUE: DWRITE_FONT_STYLE = 1;
pub const DWRITE_FONT_STYLE_ITALIC: DWRITE_FONT_STYLE = 2;

pub type DWRITE_INFORMATIONAL_STRING_ID = i32;
pub const DWRITE_INFORMATIONAL_STRING_POSTSCRIPT_NAME: DWRITE_INFORMATIONAL_STRING_ID = 17;

pub type DWRITE_FONT_AXIS_ATTRIBUTES = i32;
pub const DWRITE_FONT_AXIS_ATTRIBUTES_VARIABLE: DWRITE_FONT_AXIS_ATTRIBUTES = 1;
pub const DWRITE_FONT_AXIS_ATTRIBUTES_HIDDEN: DWRITE_FONT_AXIS_ATTRIBUTES = 2;

pub type DWRITE_FACTORY_TYPE = i32;
pub const DWRITE_FACTORY_TYPE_SHARED: DWRITE_FACTORY_TYPE = 0;

/// DWRITE_MAKE_OPENTYPE_TAG / DWRITE_MAKE_FONT_AXIS_TAG: the four bytes
/// packed little-endian (the first character in the low byte).
pub const fn DWRITE_MAKE_OPENTYPE_TAG(tag: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*tag)
}
pub const DWRITE_FONT_AXIS_TAG_WEIGHT: u32 = DWRITE_MAKE_OPENTYPE_TAG(b"wght");
pub const DWRITE_FONT_AXIS_TAG_WIDTH: u32 = DWRITE_MAKE_OPENTYPE_TAG(b"wdth");
pub const DWRITE_FONT_AXIS_TAG_SLANT: u32 = DWRITE_MAKE_OPENTYPE_TAG(b"slnt");

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_FONT_METRICS {
    pub designUnitsPerEm: u16,
    pub ascent: u16,
    pub descent: u16,
    pub lineGap: i16,
    pub capHeight: u16,
    pub xHeight: u16,
    pub underlinePosition: i16,
    pub underlineThickness: u16,
    pub strikethroughPosition: i16,
    pub strikethroughThickness: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_FONT_METRICS1 {
    pub base: DWRITE_FONT_METRICS,
    pub glyphBoxLeft: i16,
    pub glyphBoxTop: i16,
    pub glyphBoxRight: i16,
    pub glyphBoxBottom: i16,
    pub subscriptPositionX: i16,
    pub subscriptPositionY: i16,
    pub subscriptSizeX: i16,
    pub subscriptSizeY: i16,
    pub superscriptPositionX: i16,
    pub superscriptPositionY: i16,
    pub superscriptSizeX: i16,
    pub superscriptSizeY: i16,
    pub hasTypographicMetrics: BOOL,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_GLYPH_METRICS {
    pub leftSideBearing: i32,
    pub advanceWidth: u32,
    pub rightSideBearing: i32,
    pub topSideBearing: i32,
    pub advanceHeight: u32,
    pub bottomSideBearing: i32,
    pub verticalOriginY: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_GLYPH_OFFSET {
    pub advanceOffset: f32,
    pub ascenderOffset: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct DWRITE_MATRIX {
    pub m11: f32,
    pub m12: f32,
    pub m21: f32,
    pub m22: f32,
    pub dx: f32,
    pub dy: f32,
}

#[repr(C)]
pub struct DWRITE_GLYPH_RUN {
    pub fontFace: *mut IDWriteFontFace,
    pub fontEmSize: f32,
    pub glyphCount: u32,
    pub glyphIndices: *const u16,
    pub glyphAdvances: *const f32,
    pub glyphOffsets: *const DWRITE_GLYPH_OFFSET,
    pub isSideways: BOOL,
    pub bidiLevel: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_FONT_AXIS_VALUE {
    pub axisTag: u32,
    pub value: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_FONT_AXIS_RANGE {
    pub axisTag: u32,
    pub minValue: f32,
    pub maxValue: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DWRITE_UNICODE_RANGE {
    pub first: u32,
    pub last: u32,
}

/// windef.h RECT.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

// d2d1.h geometry sink values (IDWriteGeometrySink is
// ID2D1SimplifiedGeometrySink).
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct D2D1_POINT_2F {
    pub x: f32,
    pub y: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct D2D1_BEZIER_SEGMENT {
    pub point1: D2D1_POINT_2F,
    pub point2: D2D1_POINT_2F,
    pub point3: D2D1_POINT_2F,
}
pub type D2D1_FILL_MODE = i32;
pub const D2D1_FILL_MODE_ALTERNATE: D2D1_FILL_MODE = 0;
pub const D2D1_FILL_MODE_WINDING: D2D1_FILL_MODE = 1;
pub type D2D1_PATH_SEGMENT = i32;
pub const D2D1_PATH_SEGMENT_NONE: D2D1_PATH_SEGMENT = 0;
pub const D2D1_PATH_SEGMENT_FORCE_ROUND_LINE_JOIN: D2D1_PATH_SEGMENT = 2;
pub type D2D1_FIGURE_BEGIN = i32;
pub const D2D1_FIGURE_BEGIN_HOLLOW: D2D1_FIGURE_BEGIN = 1;
pub type D2D1_FIGURE_END = i32;

// ---------------------------------------------------------------------------
// Interfaces (IIDs from the SDK headers).

com_interface!(
    IDWriteFactory,
    GUID::new(0xb859ee5a, 0xd838, 0x4b5b, [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48])
);
com_interface!(
    IDWriteFactory2,
    GUID::new(0x0439fc60, 0xca44, 0x4994, [0x8d, 0xee, 0x3a, 0x9a, 0xf7, 0xb7, 0x32, 0xec])
);
com_interface!(
    IDWriteFontFace,
    GUID::new(0x5f49804d, 0x7024, 0x4d43, [0xbf, 0xa9, 0xd2, 0x59, 0x84, 0xf5, 0x38, 0x49])
);
com_interface!(
    IDWriteFontFace1,
    GUID::new(0xa71efdb4, 0x9fdb, 0x4838, [0xad, 0x90, 0xcf, 0xc3, 0xbe, 0x8c, 0x3d, 0xaf])
);
com_interface!(
    IDWriteFontFace2,
    GUID::new(0xd8b768ff, 0x64bc, 0x4e66, [0x98, 0x2b, 0xec, 0x8e, 0x87, 0xf6, 0x93, 0xf7])
);
com_interface!(
    IDWriteFontFace3,
    GUID::new(0xd37d7598, 0x09be, 0x4222, [0xa2, 0x36, 0x20, 0x81, 0x34, 0x1c, 0xc1, 0xf2])
);
com_interface!(
    IDWriteFontFace4,
    GUID::new(0x27f2a904, 0x4eb8, 0x441d, [0x96, 0x78, 0x05, 0x63, 0xf5, 0x3e, 0x3e, 0x2f])
);
com_interface!(
    IDWriteFontFace5,
    GUID::new(0x98eff3a5, 0xb667, 0x479a, [0xb1, 0x45, 0xe2, 0xfa, 0x5b, 0x9f, 0xdc, 0x29])
);
com_interface!(
    IDWriteFontResource,
    GUID::new(0x1f803a76, 0x6871, 0x48e8, [0x98, 0x7f, 0xb9, 0x75, 0x55, 0x1c, 0x50, 0xf2])
);
com_interface!(
    IDWriteFontFaceReference,
    GUID::new(0x5e7fa7ca, 0xdde3, 0x424c, [0x89, 0xf0, 0x9f, 0xcd, 0x6f, 0xed, 0x58, 0xcd])
);
com_interface!(
    IDWriteFontCollection,
    GUID::new(0xa84cee02, 0x3eea, 0x4eee, [0xa8, 0x27, 0x87, 0xc1, 0xa0, 0x2a, 0x0f, 0xcc])
);
com_interface!(
    IDWriteFontFamily,
    GUID::new(0xda20d8ef, 0x812a, 0x4c43, [0x98, 0x02, 0x62, 0xec, 0x4a, 0xbd, 0x7a, 0xdd])
);
com_interface!(
    IDWriteFont,
    GUID::new(0xacd16696, 0x8c14, 0x4f5d, [0x87, 0x7e, 0xfe, 0x3f, 0xc1, 0xd3, 0x27, 0x37])
);
com_interface!(
    IDWriteFontFile,
    GUID::new(0x739d886a, 0xcef5, 0x47dc, [0x87, 0x69, 0x1a, 0x8b, 0x41, 0xbe, 0xbb, 0xb0])
);
com_interface!(
    IDWriteFontFileLoader,
    GUID::new(0x727cad4e, 0xd6af, 0x4c9e, [0x8a, 0x08, 0xd6, 0x95, 0xb1, 0x1c, 0xaa, 0x49])
);
com_interface!(
    IDWriteFontFileStream,
    GUID::new(0x6d4865fe, 0x0ab8, 0x4d91, [0x8f, 0x62, 0x5d, 0xd6, 0xbe, 0x34, 0xa3, 0xe0])
);
com_interface!(
    IDWriteFontFileEnumerator,
    GUID::new(0x72755049, 0x5ff7, 0x435d, [0x83, 0x48, 0x4b, 0xe9, 0x7c, 0xfa, 0x6c, 0x7c])
);
com_interface!(
    IDWriteFontCollectionLoader,
    GUID::new(0xcca920e4, 0x52f0, 0x492b, [0xbf, 0xa8, 0x29, 0xc7, 0x2e, 0xe0, 0xa4, 0x68])
);
com_interface!(
    IDWriteLocalizedStrings,
    GUID::new(0x08256209, 0x099a, 0x4b34, [0xb8, 0x6d, 0xc2, 0x2b, 0x11, 0x0e, 0x77, 0x71])
);
com_interface!(
    IDWriteGlyphRunAnalysis,
    GUID::new(0x7d97dbf7, 0xe085, 0x42d4, [0x81, 0xe3, 0x6a, 0x88, 0x3b, 0xde, 0xd1, 0x18])
);
com_interface!(
    IDWriteRenderingParams,
    GUID::new(0x2f0da53a, 0x2add, 0x47cd, [0x82, 0xee, 0xd9, 0xec, 0x34, 0x68, 0x8e, 0x75])
);
com_interface!(
    /// ID2D1SimplifiedGeometrySink (d2d1.h), typedef'd IDWriteGeometrySink.
    IDWriteGeometrySink,
    GUID::new(0x2cd9069e, 0x12e2, 0x11dc, [0x9f, 0xed, 0x00, 0x11, 0x43, 0xa0, 0x55, 0xf9])
);

type Out = *mut *mut c_void;

/// Calls the method in `slot` of `$obj` with the given argument types.
macro_rules! call {
    ($obj:expr, $slot:expr, fn($($ty:ty),*) -> $ret:ty, $($arg:expr),*) => {{
        let f: unsafe extern "system" fn(*mut c_void $(, $ty)*) -> $ret = $obj.slot($slot);
        f($obj.this() $(, $arg)*)
    }};
}

// IDWriteFactory (dwrite.h): 3 GetSystemFontCollection ... 23 CreateGlyphRunAnalysis.
impl IDWriteFactory {
    pub unsafe fn CreateCustomFontCollection(
        &self,
        loader: *mut IDWriteFontCollectionLoader,
        key: *const c_void,
        key_size: u32,
        out: *mut *mut IDWriteFontCollection,
    ) -> HRESULT {
        unsafe {
            call!(self, 4, fn(*mut IDWriteFontCollectionLoader, *const c_void, u32, Out) -> HRESULT,
                loader, key, key_size, out.cast())
        }
    }
    pub unsafe fn RegisterFontCollectionLoader(
        &self,
        loader: *mut IDWriteFontCollectionLoader,
    ) -> HRESULT {
        unsafe { call!(self, 5, fn(*mut IDWriteFontCollectionLoader) -> HRESULT, loader) }
    }
    pub unsafe fn UnregisterFontCollectionLoader(
        &self,
        loader: *mut IDWriteFontCollectionLoader,
    ) -> HRESULT {
        unsafe { call!(self, 6, fn(*mut IDWriteFontCollectionLoader) -> HRESULT, loader) }
    }
    pub unsafe fn CreateCustomFontFileReference(
        &self,
        key: *const c_void,
        key_size: u32,
        loader: *mut IDWriteFontFileLoader,
        out: *mut *mut IDWriteFontFile,
    ) -> HRESULT {
        unsafe {
            call!(self, 8, fn(*const c_void, u32, *mut IDWriteFontFileLoader, Out) -> HRESULT,
                key, key_size, loader, out.cast())
        }
    }
    pub unsafe fn CreateRenderingParams(&self, out: *mut *mut IDWriteRenderingParams) -> HRESULT {
        unsafe { call!(self, 10, fn(Out) -> HRESULT, out.cast()) }
    }
    pub unsafe fn RegisterFontFileLoader(&self, loader: *mut IDWriteFontFileLoader) -> HRESULT {
        unsafe { call!(self, 13, fn(*mut IDWriteFontFileLoader) -> HRESULT, loader) }
    }
    pub unsafe fn UnregisterFontFileLoader(&self, loader: *mut IDWriteFontFileLoader) -> HRESULT {
        unsafe { call!(self, 14, fn(*mut IDWriteFontFileLoader) -> HRESULT, loader) }
    }
    pub unsafe fn CreateGlyphRunAnalysis(
        &self,
        run: *const DWRITE_GLYPH_RUN,
        pixels_per_dip: f32,
        transform: *const DWRITE_MATRIX,
        rendering_mode: DWRITE_RENDERING_MODE,
        measuring_mode: DWRITE_MEASURING_MODE,
        baseline_x: f32,
        baseline_y: f32,
        out: *mut *mut IDWriteGlyphRunAnalysis,
    ) -> HRESULT {
        unsafe {
            call!(self, 23,
                fn(*const DWRITE_GLYPH_RUN, f32, *const DWRITE_MATRIX, i32, i32, f32, f32, Out) -> HRESULT,
                run, pixels_per_dip, transform, rendering_mode, measuring_mode, baseline_x,
                baseline_y, out.cast())
        }
    }
}

// IDWriteFactory2 (dwrite_2.h): IDWriteFactory1 adds 24-25; 26
// GetSystemFontFallback ... 30 CreateGlyphRunAnalysis.
impl IDWriteFactory2 {
    pub unsafe fn CreateGlyphRunAnalysis(
        &self,
        run: *const DWRITE_GLYPH_RUN,
        transform: *const DWRITE_MATRIX,
        rendering_mode: DWRITE_RENDERING_MODE,
        measuring_mode: DWRITE_MEASURING_MODE,
        grid_fit_mode: DWRITE_GRID_FIT_MODE,
        antialias_mode: DWRITE_TEXT_ANTIALIAS_MODE,
        baseline_x: f32,
        baseline_y: f32,
        out: *mut *mut IDWriteGlyphRunAnalysis,
    ) -> HRESULT {
        unsafe {
            call!(self, 30,
                fn(*const DWRITE_GLYPH_RUN, *const DWRITE_MATRIX, i32, i32, i32, i32, f32, f32, Out) -> HRESULT,
                run, transform, rendering_mode, measuring_mode, grid_fit_mode, antialias_mode,
                baseline_x, baseline_y, out.cast())
        }
    }
}

// IDWriteFontFace (dwrite.h): 3 GetType ... 17 GetGdiCompatibleGlyphMetrics.
impl IDWriteFontFace {
    pub unsafe fn GetType(&self) -> DWRITE_FONT_FACE_TYPE {
        unsafe { call!(self, 3, fn() -> i32,) }
    }
    pub unsafe fn GetFiles(&self, count: *mut u32, files: *mut *mut IDWriteFontFile) -> HRESULT {
        unsafe { call!(self, 4, fn(*mut u32, Out) -> HRESULT, count, files.cast()) }
    }
    pub unsafe fn GetIndex(&self) -> u32 {
        unsafe { call!(self, 5, fn() -> u32,) }
    }
    pub unsafe fn GetSimulations(&self) -> DWRITE_FONT_SIMULATIONS {
        unsafe { call!(self, 6, fn() -> i32,) }
    }
    pub unsafe fn GetMetrics(&self, metrics: *mut DWRITE_FONT_METRICS) {
        unsafe { call!(self, 8, fn(*mut DWRITE_FONT_METRICS) -> (), metrics) }
    }
    pub unsafe fn GetGlyphCount(&self) -> u16 {
        unsafe { call!(self, 9, fn() -> u16,) }
    }
    pub unsafe fn GetDesignGlyphMetrics(
        &self,
        glyphs: *const u16,
        count: u32,
        metrics: *mut DWRITE_GLYPH_METRICS,
        is_sideways: BOOL,
    ) -> HRESULT {
        unsafe {
            call!(self, 10, fn(*const u16, u32, *mut DWRITE_GLYPH_METRICS, BOOL) -> HRESULT,
                glyphs, count, metrics, is_sideways)
        }
    }
    pub unsafe fn GetGlyphIndices(&self, code_points: *const u32, count: u32, glyphs: *mut u16) -> HRESULT {
        unsafe {
            call!(self, 11, fn(*const u32, u32, *mut u16) -> HRESULT, code_points, count, glyphs)
        }
    }
    pub unsafe fn TryGetFontTable(
        &self,
        tag: u32,
        data: *mut *const c_void,
        size: *mut u32,
        context: *mut *mut c_void,
        exists: *mut BOOL,
    ) -> HRESULT {
        unsafe {
            call!(self, 12, fn(u32, *mut *const c_void, *mut u32, *mut *mut c_void, *mut BOOL) -> HRESULT,
                tag, data, size, context, exists)
        }
    }
    pub unsafe fn ReleaseFontTable(&self, context: *mut c_void) {
        unsafe { call!(self, 13, fn(*mut c_void) -> (), context) }
    }
    pub unsafe fn GetGlyphRunOutline(
        &self,
        em_size: f32,
        glyphs: *const u16,
        advances: *const f32,
        offsets: *const DWRITE_GLYPH_OFFSET,
        count: u32,
        is_sideways: BOOL,
        is_right_to_left: BOOL,
        sink: *mut IDWriteGeometrySink,
    ) -> HRESULT {
        unsafe {
            call!(self, 14,
                fn(f32, *const u16, *const f32, *const DWRITE_GLYPH_OFFSET, u32, BOOL, BOOL, *mut IDWriteGeometrySink) -> HRESULT,
                em_size, glyphs, advances, offsets, count, is_sideways, is_right_to_left, sink)
        }
    }
    pub unsafe fn GetGdiCompatibleMetrics(
        &self,
        em_size: f32,
        pixels_per_dip: f32,
        transform: *const DWRITE_MATRIX,
        metrics: *mut DWRITE_FONT_METRICS,
    ) -> HRESULT {
        unsafe {
            call!(self, 16, fn(f32, f32, *const DWRITE_MATRIX, *mut DWRITE_FONT_METRICS) -> HRESULT,
                em_size, pixels_per_dip, transform, metrics)
        }
    }
    pub unsafe fn GetGdiCompatibleGlyphMetrics(
        &self,
        em_size: f32,
        pixels_per_dip: f32,
        transform: *const DWRITE_MATRIX,
        use_gdi_natural: BOOL,
        glyphs: *const u16,
        count: u32,
        metrics: *mut DWRITE_GLYPH_METRICS,
        is_sideways: BOOL,
    ) -> HRESULT {
        unsafe {
            call!(self, 17,
                fn(f32, f32, *const DWRITE_MATRIX, BOOL, *const u16, u32, *mut DWRITE_GLYPH_METRICS, BOOL) -> HRESULT,
                em_size, pixels_per_dip, transform, use_gdi_natural, glyphs, count, metrics,
                is_sideways)
        }
    }
}

// IDWriteFontFace1 (dwrite_1.h): 18 GetMetrics ... 29.
impl IDWriteFontFace1 {
    pub unsafe fn GetMetrics1(&self, metrics: *mut DWRITE_FONT_METRICS1) {
        unsafe { call!(self, 18, fn(*mut DWRITE_FONT_METRICS1) -> (), metrics) }
    }
    pub unsafe fn GetUnicodeRanges(
        &self,
        max_count: u32,
        ranges: *mut DWRITE_UNICODE_RANGE,
        actual: *mut u32,
    ) -> HRESULT {
        unsafe {
            call!(self, 21, fn(u32, *mut DWRITE_UNICODE_RANGE, *mut u32) -> HRESULT,
                max_count, ranges, actual)
        }
    }
    pub unsafe fn IsMonospacedFont(&self) -> BOOL {
        unsafe { call!(self, 22, fn() -> BOOL,) }
    }
    pub unsafe fn GetGlyphIndices(&self, code_points: *const u32, count: u32, glyphs: *mut u16) -> HRESULT {
        unsafe {
            call!(self, 11, fn(*const u32, u32, *mut u16) -> HRESULT, code_points, count, glyphs)
        }
    }
}

// IDWriteFontFace2 (dwrite_2.h): 30 IsColorFont ... 34.
impl IDWriteFontFace2 {
    pub unsafe fn IsColorFont(&self) -> BOOL {
        unsafe { call!(self, 30, fn() -> BOOL,) }
    }
    pub unsafe fn GetColorPaletteCount(&self) -> u32 {
        unsafe { call!(self, 31, fn() -> u32,) }
    }
}

// IDWriteFontFace3 (dwrite_3.h): 35 GetFontFaceReference ... 48.
impl IDWriteFontFace3 {
    pub unsafe fn GetFontFaceReference(&self, out: *mut *mut IDWriteFontFaceReference) -> HRESULT {
        unsafe { call!(self, 35, fn(Out) -> HRESULT, out.cast()) }
    }
    pub unsafe fn GetWeight(&self) -> i32 {
        unsafe { call!(self, 37, fn() -> i32,) }
    }
    pub unsafe fn GetStretch(&self) -> i32 {
        unsafe { call!(self, 38, fn() -> i32,) }
    }
    pub unsafe fn GetStyle(&self) -> DWRITE_FONT_STYLE {
        unsafe { call!(self, 39, fn() -> i32,) }
    }
    pub unsafe fn GetFamilyNames(&self, out: *mut *mut IDWriteLocalizedStrings) -> HRESULT {
        unsafe { call!(self, 40, fn(Out) -> HRESULT, out.cast()) }
    }
    pub unsafe fn GetInformationalStrings(
        &self,
        id: DWRITE_INFORMATIONAL_STRING_ID,
        out: *mut *mut IDWriteLocalizedStrings,
        exists: *mut BOOL,
    ) -> HRESULT {
        unsafe { call!(self, 42, fn(i32, Out, *mut BOOL) -> HRESULT, id, out.cast(), exists) }
    }
}

// IDWriteFontFaceReference (dwrite_3.h): 3 CreateFontFace, 4
// CreateFontFaceWithSimulations.
impl IDWriteFontFaceReference {
    pub unsafe fn CreateFontFaceWithSimulations(
        &self,
        simulations: DWRITE_FONT_SIMULATIONS,
        out: *mut *mut IDWriteFontFace3,
    ) -> HRESULT {
        unsafe { call!(self, 4, fn(i32, Out) -> HRESULT, simulations, out.cast()) }
    }
}

// IDWriteFontFace5 (dwrite_3.h): 53 GetFontAxisValueCount ... 57 Equals.
impl IDWriteFontFace5 {
    pub unsafe fn GetFontAxisValueCount(&self) -> u32 {
        unsafe { call!(self, 53, fn() -> u32,) }
    }
    pub unsafe fn GetFontAxisValues(&self, values: *mut DWRITE_FONT_AXIS_VALUE, count: u32) -> HRESULT {
        unsafe { call!(self, 54, fn(*mut DWRITE_FONT_AXIS_VALUE, u32) -> HRESULT, values, count) }
    }
    pub unsafe fn HasVariations(&self) -> BOOL {
        unsafe { call!(self, 55, fn() -> BOOL,) }
    }
    pub unsafe fn GetFontResource(&self, out: *mut *mut IDWriteFontResource) -> HRESULT {
        unsafe { call!(self, 56, fn(Out) -> HRESULT, out.cast()) }
    }
}

// IDWriteFontResource (dwrite_3.h): 3 GetFontFile ... 14.
impl IDWriteFontResource {
    pub unsafe fn GetDefaultFontAxisValues(&self, values: *mut DWRITE_FONT_AXIS_VALUE, count: u32) -> HRESULT {
        unsafe { call!(self, 6, fn(*mut DWRITE_FONT_AXIS_VALUE, u32) -> HRESULT, values, count) }
    }
    pub unsafe fn GetFontAxisRanges(&self, ranges: *mut DWRITE_FONT_AXIS_RANGE, count: u32) -> HRESULT {
        unsafe { call!(self, 7, fn(*mut DWRITE_FONT_AXIS_RANGE, u32) -> HRESULT, ranges, count) }
    }
    pub unsafe fn GetFontAxisAttributes(&self, index: u32) -> DWRITE_FONT_AXIS_ATTRIBUTES {
        unsafe { call!(self, 8, fn(u32) -> i32, index) }
    }
    pub unsafe fn CreateFontFace(
        &self,
        simulations: DWRITE_FONT_SIMULATIONS,
        values: *const DWRITE_FONT_AXIS_VALUE,
        count: u32,
        out: *mut *mut IDWriteFontFace5,
    ) -> HRESULT {
        unsafe {
            call!(self, 13, fn(i32, *const DWRITE_FONT_AXIS_VALUE, u32, Out) -> HRESULT,
                simulations, values, count, out.cast())
        }
    }
}

// IDWriteFontCollection (dwrite.h): 3 GetFontFamilyCount, 4 GetFontFamily.
impl IDWriteFontCollection {
    pub unsafe fn GetFontFamilyCount(&self) -> u32 {
        unsafe { call!(self, 3, fn() -> u32,) }
    }
    pub unsafe fn GetFontFamily(&self, index: u32, out: *mut *mut IDWriteFontFamily) -> HRESULT {
        unsafe { call!(self, 4, fn(u32, Out) -> HRESULT, index, out.cast()) }
    }
}

// IDWriteFontFamily : IDWriteFontList (dwrite.h): 4 GetFontCount, 5 GetFont,
// 6 GetFamilyNames.
impl IDWriteFontFamily {
    pub unsafe fn GetFontCount(&self) -> u32 {
        unsafe { call!(self, 4, fn() -> u32,) }
    }
    pub unsafe fn GetFont(&self, index: u32, out: *mut *mut IDWriteFont) -> HRESULT {
        unsafe { call!(self, 5, fn(u32, Out) -> HRESULT, index, out.cast()) }
    }
    pub unsafe fn GetFamilyNames(&self, out: *mut *mut IDWriteLocalizedStrings) -> HRESULT {
        unsafe { call!(self, 6, fn(Out) -> HRESULT, out.cast()) }
    }
}

// IDWriteFont (dwrite.h): 3 GetFontFamily ... 13 CreateFontFace.
impl IDWriteFont {
    pub unsafe fn GetWeight(&self) -> i32 {
        unsafe { call!(self, 4, fn() -> i32,) }
    }
    pub unsafe fn GetStretch(&self) -> i32 {
        unsafe { call!(self, 5, fn() -> i32,) }
    }
    pub unsafe fn GetStyle(&self) -> DWRITE_FONT_STYLE {
        unsafe { call!(self, 6, fn() -> i32,) }
    }
    pub unsafe fn GetInformationalStrings(
        &self,
        id: DWRITE_INFORMATIONAL_STRING_ID,
        out: *mut *mut IDWriteLocalizedStrings,
        exists: *mut BOOL,
    ) -> HRESULT {
        unsafe { call!(self, 9, fn(i32, Out, *mut BOOL) -> HRESULT, id, out.cast(), exists) }
    }
    pub unsafe fn GetSimulations(&self) -> DWRITE_FONT_SIMULATIONS {
        unsafe { call!(self, 10, fn() -> i32,) }
    }
    pub unsafe fn CreateFontFace(&self, out: *mut *mut IDWriteFontFace) -> HRESULT {
        unsafe { call!(self, 13, fn(Out) -> HRESULT, out.cast()) }
    }
}

// IDWriteLocalizedStrings (dwrite.h): 3 GetCount ... 8 GetString.
impl IDWriteLocalizedStrings {
    pub unsafe fn GetCount(&self) -> u32 {
        unsafe { call!(self, 3, fn() -> u32,) }
    }
    pub unsafe fn FindLocaleName(&self, locale: *const u16, index: *mut u32, exists: *mut BOOL) -> HRESULT {
        unsafe { call!(self, 4, fn(*const u16, *mut u32, *mut BOOL) -> HRESULT, locale, index, exists) }
    }
    pub unsafe fn GetLocaleNameLength(&self, index: u32, length: *mut u32) -> HRESULT {
        unsafe { call!(self, 5, fn(u32, *mut u32) -> HRESULT, index, length) }
    }
    pub unsafe fn GetLocaleName(&self, index: u32, name: *mut u16, size: u32) -> HRESULT {
        unsafe { call!(self, 6, fn(u32, *mut u16, u32) -> HRESULT, index, name, size) }
    }
    pub unsafe fn GetStringLength(&self, index: u32, length: *mut u32) -> HRESULT {
        unsafe { call!(self, 7, fn(u32, *mut u32) -> HRESULT, index, length) }
    }
    pub unsafe fn GetString(&self, index: u32, buffer: *mut u16, size: u32) -> HRESULT {
        unsafe { call!(self, 8, fn(u32, *mut u16, u32) -> HRESULT, index, buffer, size) }
    }
}

// IDWriteGlyphRunAnalysis (dwrite.h): 3 GetAlphaTextureBounds, 4
// CreateAlphaTexture.
impl IDWriteGlyphRunAnalysis {
    pub unsafe fn GetAlphaTextureBounds(&self, texture_type: DWRITE_TEXTURE_TYPE, bounds: *mut RECT) -> HRESULT {
        unsafe { call!(self, 3, fn(i32, *mut RECT) -> HRESULT, texture_type, bounds) }
    }
    pub unsafe fn CreateAlphaTexture(
        &self,
        texture_type: DWRITE_TEXTURE_TYPE,
        bounds: *const RECT,
        alpha_values: *mut u8,
        buffer_size: u32,
    ) -> HRESULT {
        unsafe {
            call!(self, 4, fn(i32, *const RECT, *mut u8, u32) -> HRESULT,
                texture_type, bounds, alpha_values, buffer_size)
        }
    }
}

// IDWriteRenderingParams (dwrite.h): 3 GetGamma, 4 GetEnhancedContrast.
impl IDWriteRenderingParams {
    pub unsafe fn GetGamma(&self) -> f32 {
        unsafe { call!(self, 3, fn() -> f32,) }
    }
    pub unsafe fn GetEnhancedContrast(&self) -> f32 {
        unsafe { call!(self, 4, fn() -> f32,) }
    }
}

// IDWriteFontFile (dwrite.h): 3 GetReferenceKey, 4 GetLoader.
impl IDWriteFontFile {
    pub unsafe fn GetReferenceKey(&self, key: *mut *const c_void, key_size: *mut u32) -> HRESULT {
        unsafe { call!(self, 3, fn(*mut *const c_void, *mut u32) -> HRESULT, key, key_size) }
    }
    pub unsafe fn GetLoader(&self, out: *mut *mut IDWriteFontFileLoader) -> HRESULT {
        unsafe { call!(self, 4, fn(Out) -> HRESULT, out.cast()) }
    }
}

// ---------------------------------------------------------------------------
// Source: src/utils/win/SkDWrite.cpp:22-64 sk_get_dwrite_factory.

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}
const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;

type DWriteCreateFactoryProc =
    unsafe extern "system" fn(DWRITE_FACTORY_TYPE, *const GUID, *mut *mut c_void) -> HRESULT;

struct DWriteFactory(SkTScopedComPtr<IDWriteFactory>);

// Source: SkDWrite.cpp:30-57 create_dwrite_factory. The factory is never
// released, as the process-lifetime static it is (the source releases it at
// exit only).
fn create_dwrite_factory() -> DWriteFactory {
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    unsafe {
        let mut proc = {
            let module = LoadLibraryExW(
                wide("DWriteCore.dll").as_ptr(),
                core::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            );
            if module.is_null() {
                core::ptr::null_mut()
            } else {
                GetProcAddress(module, b"DWriteCoreCreateFactory\0".as_ptr())
            }
        };
        if proc.is_null() {
            let module = LoadLibraryExW(
                wide("dwrite.dll").as_ptr(),
                core::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            );
            if !module.is_null() {
                proc = GetProcAddress(module, b"DWriteCreateFactory\0".as_ptr());
            }
        }
        if proc.is_null() {
            super::SkTScopedComPtr::SK_TRACEHR(E_FAIL, "Could not get DWriteCreateFactory proc.");
            return DWriteFactory(SkTScopedComPtr::default());
        }
        let create: DWriteCreateFactoryProc = core::mem::transmute(proc);
        let mut factory = SkTScopedComPtr::<IDWriteFactory>::default();
        let hr = create(DWRITE_FACTORY_TYPE_SHARED, &IDWriteFactory::IID, factory.put_void());
        if hr < 0 {
            super::SkTScopedComPtr::SK_TRACEHR(hr, "Could not create DirectWrite factory.");
            return DWriteFactory(SkTScopedComPtr::default());
        }
        DWriteFactory(factory)
    }
}

pub fn sk_get_dwrite_factory() -> Option<&'static IDWriteFactory> {
    static FACTORY: std::sync::OnceLock<DWriteFactory> = std::sync::OnceLock::new();
    FACTORY.get_or_init(create_dwrite_factory).0.as_ref()
}

// ---------------------------------------------------------------------------
// Source: src/utils/win/SkDWrite.cpp:84-102 sk_wchar_to_skstring: UTF-16 to
// UTF-8 (WideCharToMultiByte(CP_UTF8) replaces unpaired surrogates with
// U+FFFD as from_utf16_lossy does).
pub fn sk_wchar_to_skstring(name: &[u16], skname: &mut String) -> HRESULT {
    *skname = String::from_utf16_lossy(name);
    S_OK
}

// Source: src/utils/win/SkDWrite.cpp:107-127 sk_get_locale_string.
pub unsafe fn sk_get_locale_string(
    names: &IDWriteLocalizedStrings,
    prefered_locale: Option<&[u16]>,
    skname: &mut String,
) -> HRESULT {
    unsafe {
        let mut name_index = 0u32;
        if let Some(locale) = prefered_locale {
            // Ignore any errors and continue with index 0 if there is a problem.
            let mut name_exists: BOOL = 0;
            let _ = names.FindLocaleName(locale.as_ptr(), &mut name_index, &mut name_exists);
            if name_exists == 0 {
                name_index = 0;
            }
        }
        let mut name_len = 0u32;
        let hr = names.GetStringLength(name_index, &mut name_len);
        if hr < 0 {
            return hr;
        }
        let mut name = vec![0u16; name_len as usize + 1];
        let hr = names.GetString(name_index, name.as_mut_ptr(), name_len + 1);
        if hr < 0 {
            return hr;
        }
        sk_wchar_to_skstring(&name[..name_len as usize], skname)
    }
}

// Source: src/utils/win/SkDWrite.h:50-70 AutoDWriteTable.
pub struct AutoDWriteTable<'a> {
    pub fData: *const u8,
    pub fSize: u32,
    pub fExists: BOOL,
    // Borrowed reference, the user must ensure the fontFace stays alive.
    fFontFace: &'a IDWriteFontFace,
    fLock: *mut c_void,
}

impl<'a> AutoDWriteTable<'a> {
    /// `dw_tag` is the DirectWrite (little-endian packed) table tag.
    pub fn new(font_face: &'a IDWriteFontFace, dw_tag: u32) -> Self {
        let mut table = Self {
            fData: core::ptr::null(),
            fSize: 0,
            fExists: 0,
            fFontFace: font_face,
            fLock: core::ptr::null_mut(),
        };
        // Any errors are ignored, user must check fExists anyway.
        unsafe {
            let mut data: *const c_void = core::ptr::null();
            let _ = font_face.TryGetFontTable(
                dw_tag,
                &mut data,
                &mut table.fSize,
                &mut table.fLock,
                &mut table.fExists,
            );
            table.fData = data.cast();
        }
        table
    }
    /// The table bytes, or None when it does not exist.
    pub fn bytes(&self) -> Option<&[u8]> {
        (self.fExists != 0 && !self.fData.is_null())
            .then(|| unsafe { core::slice::from_raw_parts(self.fData, self.fSize as usize) })
    }
}

impl Drop for AutoDWriteTable<'_> {
    fn drop(&mut self) {
        if self.fExists != 0 {
            unsafe { self.fFontFace.ReleaseFontTable(self.fLock) };
        }
    }
}
