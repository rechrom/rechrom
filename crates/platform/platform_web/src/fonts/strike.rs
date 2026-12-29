//! The bitmap-only port of SkTypeface and SkScalerContext (SkTypeface.h:369-440,
//! SkScalerContext.h:391-455). SkStrike owns the measured bounds and A8 storage.
//! No JS object is shared between the layout and raster workers.
use super::{Face, PlatformFont};
use skia::{
    include::core::{
        SkFontArguments::{Coordinate, SkFontArguments},
        SkFontMetrics::SkFontMetrics,
        SkFontParameters::Axis,
        SkFontStyle::{SkFontStyle, Slant},
        SkRefCnt::sk_sp,
    },
    src::core::{
        SkAdvancedTypefaceMetrics::SkAdvancedTypefaceMetrics,
        SkArenaAlloc::SkArenaAlloc,
        SkDescriptor::SkDescriptor,
        SkFontDescriptor::SkFontDescriptor,
        SkGlyph::SkGlyph,
        SkMask::Format,
        SkMaskFilter::SkMaskFilter,
        SkMatrix::SkMatrix,
        SkPathEffect::SkPathEffect,
        SkPoint::SkPoint,
        SkRect::SkRect,
        SkScalerContext::{
            flags, GeneratedPath, GlyphMetrics, PreMatrixScale, SkScalerContext,
            SkScalerContextEffects, SkScalerContextRec, SkScalerContextVirtual,
        },
        SkStream::SkStreamAsset,
        SkString::SkString,
        SkTypeface::{LocalizedStrings, SkTypeface, SkTypefaceRef, SkTypefaceVirtuals},
    },
};
use std::{ffi::c_void, pin::Pin, ptr::NonNull, sync::Arc};

#[link(wasm_import_module = "fonts")]
extern "C" {
    fn measure(
        css: *const u8,
        len: usize,
        lang: *const u8,
        n: usize,
        size: f32,
        weight: u32,
        italic: bool,
        scalar: u32,
        out: *mut f32,
    );
    fn mask(
        css: *const u8,
        len: usize,
        lang: *const u8,
        n: usize,
        size: f32,
        weight: u32,
        italic: bool,
        scalar: u32,
        a: f32,
        b: f32,
        c: f32,
        d: f32,
        x: f32,
        y: f32,
        width: i32,
        height: i32,
        stride: usize,
        out: *mut c_void,
    );
}

pub(super) fn typeface(face: Arc<Face>) -> SkTypefaceRef {
    let s = &face.selection;
    let slant = if s.italic {
        Slant::kItalic_Slant
    } else {
        Slant::kUpright_Slant
    };
    let style = SkFontStyle::new(s.weight.into(), SkFontStyle::kNormal_Width, slant);
    sk_sp::new(SkTypeface::new(
        style,
        s.family == "monospace",
        Box::new(Typeface(face)),
    ))
}

struct Typeface(Arc<Face>);
impl SkTypefaceVirtuals for Typeface {
    unsafe fn onMakeClone(
        &self,
        owner: &SkTypefaceRef,
        _: &SkFontArguments,
    ) -> Option<SkTypefaceRef> {
        Some(owner.clone())
    }

    unsafe fn onCreateScalerContext(
        &self,
        face: NonNull<SkTypeface>,
        effects: &SkScalerContextEffects<'_>,
        desc: &SkDescriptor,
        path: &sk_sp<dyn SkPathEffect>,
        filter: Option<&Arc<dyn SkMaskFilter>>,
    ) -> Box<dyn SkScalerContextVirtual> {
        let base = unsafe { SkScalerContext::new(face, effects, desc, path, filter) };
        // SkTypeface_fontations.cpp:360-459. Measure at the actual strike
        // scale, then apply the remaining transform about the baseline.
        let mut scale = SkPoint::make(0., 0.);
        let mut matrix = SkMatrix::default();
        let rec = base.getRec();
        rec.compute_matrices(
            PreMatrixScale::Vertical,
            &mut scale,
            &mut matrix,
            None,
            None,
            None,
        );
        let mut weight = u32::from(self.0.selection.weight);
        if rec.fFlags & flags::EMBOLDEN != 0 {
            weight = weight.max(700);
        }
        Box::new(Strike {
            base,
            face: self.0.clone(),
            size: scale.fY,
            weight,
            matrix,
        })
    }

    fn onFilterRec(&self, rec: &mut SkScalerContextRec) {
        rec.fMaskFormat = Format::kA8_Format;
        rec.fFlags &= !flags::GEN_A8_FROM_LCD;
        rec.ignore_pre_blend();
    }

    fn onCharsToGlyphs(&self, chars: &[i32], glyphs: &mut [u16]) {
        for (&c, id) in chars.iter().zip(glyphs) {
            *id = self.0.glyph(c as u32);
        }
    }
    fn getGlyphToUnicodeMap(&self, dst: &mut [i32]) {
        dst.fill(0);
        let map = self.0.map.lock().unwrap();
        for (out, &c) in dst.iter_mut().skip(1).zip(&map.scalars) {
            *out = c as i32;
        }
    }
    fn onCountGlyphs(&self) -> i32 {
        self.0
            .data
            .as_ref()
            .map_or(i32::from(u16::MAX), |data| data.font.GlyphCount() as i32)
    }
    fn onGetUPEM(&self) -> i32 {
        self.0
            .data
            .as_ref()
            .map_or(1000, |data| data.font.UnitsPerEm() as i32)
    }
    fn onGetFamilyName(&self, name: &mut String) {
        name.clone_from(&self.0.selection.family);
    }
    fn onGetFontDescriptor(&self, _: &SkTypeface, desc: &mut SkFontDescriptor, local: &mut bool) {
        desc.setFamilyName(self.0.family());
        *local = false;
    }

    // A browser canvas exposes neither a stream nor an enumerable font.
    fn onGetAdvancedMetrics(&self) -> Option<Box<SkAdvancedTypefaceMetrics>> {
        None
    }
    fn getPostScriptGlyphNames(&self, _: &mut [SkString]) {}
    fn onGetPostScriptName(&self, _: &mut String) -> bool {
        false
    }
    fn onOpenStream(&self, _: &SkTypeface, _: &mut i32) -> Option<Pin<Box<dyn SkStreamAsset>>> {
        None
    }
    fn onCreateFamilyNameIterator(&self, _: &SkTypeface) -> Option<Box<dyn LocalizedStrings>> {
        None
    }
    fn onGlyphMaskNeedsCurrentColor(&self) -> bool {
        false
    }
    unsafe fn onGetVariationDesignPosition(&self, _: *mut Coordinate, _: usize) -> i32 {
        0
    }
    fn onGetVariationDesignParameters(&self, _: &mut [Axis]) -> i32 {
        0
    }
    fn onGetTableTags(&self, _: &mut [u32]) -> i32 {
        0
    }
    fn onGetTableData(&self, _: u32, _: usize, _: usize, _: Option<&mut [u8]>) -> usize {
        0
    }
}

struct Strike {
    base: SkScalerContext,
    face: Arc<Face>,
    size: f32,
    weight: u32,
    matrix: SkMatrix,
}

impl Strike {
    fn metrics(&self, scalar: u32) -> [f32; 5] {
        let css = &self.face.css;
        let s = &self.face.selection;
        let mut out = [0.; 5];
        if !self.face.ensure_registered() {
            return out;
        }
        unsafe {
            measure(
                css.as_ptr(),
                css.len(),
                s.locale.as_ptr(),
                s.locale.len(),
                self.size,
                self.weight,
                s.italic,
                scalar,
                out.as_mut_ptr(),
            );
        }
        out
    }
}

fn subpixel(g: &SkGlyph) -> (f32, f32) {
    (
        g.getSubXFixed() as f32 / 65536.,
        g.getSubYFixed() as f32 / 65536.,
    )
}

impl SkScalerContextVirtual for Strike {
    fn base(&self) -> &SkScalerContext {
        &self.base
    }
    fn base_mut(&mut self) -> &mut SkScalerContext {
        &mut self.base
    }

    unsafe fn generateMetrics(&mut self, g: &SkGlyph, _: &mut SkArenaAlloc) -> GlyphMetrics {
        let [advance, l, t, r, b] = self.metrics(self.face.scalar(g.getGlyphID()));
        let mut result = GlyphMetrics::new(Format::kA8_Format);
        result.neverRequestPath = true;
        result.advance = self.matrix.mapPoint(SkPoint::make(advance, 0.));
        if r > l && b > t {
            let (x, y) = subpixel(g);
            let mut bounds = self.matrix.mapRect_value(&SkRect::MakeLTRB(l, t, r, b));
            bounds.offset(x, y);
            if bounds.width() <= 4096. && bounds.height() <= 4096. {
                result.bounds = bounds;
            }
        }
        result
    }

    unsafe fn generateImage(&mut self, g: &SkGlyph, out: *mut c_void) {
        let css = &self.face.css;
        let s = &self.face.selection;
        let m = &self.matrix;
        let (x, y) = subpixel(g);
        // SkScalerContext.cpp: the caller owns the unfiltered mask buffer
        // for this synchronous call. The worker writes only A8 rows.
        unsafe {
            std::ptr::write_bytes(out.cast::<u8>(), 0, g.imageSize());
            if g.maskFormat() == Format::kA8_Format
                && g.imageSize() != 0
                && self.face.ensure_registered()
            {
                mask(
                    css.as_ptr(),
                    css.len(),
                    s.locale.as_ptr(),
                    s.locale.len(),
                    self.size,
                    self.weight,
                    s.italic,
                    self.face.scalar(g.getGlyphID()),
                    m.getScaleX(),
                    m.getSkewY(),
                    m.getSkewX(),
                    m.getScaleY(),
                    x - g.left() as f32,
                    y - g.top() as f32,
                    g.width(),
                    g.height(),
                    g.rowBytes(),
                    out,
                );
            }
        }
    }

    unsafe fn generatePath(&mut self, _: &SkGlyph) -> Option<GeneratedPath> {
        None
    }

    unsafe fn generateFontMetrics(&mut self, out: &mut SkFontMetrics) {
        let [ascent, descent, x, cap, avg] = self.metrics(0);
        // No OS/2 or post table is accessible. Leave optional metrics invalid.
        *out = SkFontMetrics {
            fFlags: SkFontMetrics::kBoundsInvalid_Flag,
            fAscent: -ascent,
            fTop: -ascent,
            fDescent: descent,
            fBottom: descent,
            fXHeight: x,
            fCapHeight: cap,
            fAvgCharWidth: avg,
            fMaxCharWidth: 0.,
            fXMin: 0.,
            fXMax: 0.,
            fLeading: 0.,
            fUnderlineThickness: 0.,
            fUnderlinePosition: 0.,
            fStrikeoutThickness: 0.,
            fStrikeoutPosition: 0.,
        };
    }
}
