//! The Web port of SkTypeface and SkScalerContext (SkTypeface.h:369-440,
//! SkScalerContext.h:391-455). SkStrike owns the measured bounds and A8 or color storage.
//! No JS object is shared between the layout and raster workers.
use super::{DataFace, Face, PlatformFont};
use font_engine::embedder::{FontMetric, OpenTypeVariation, OutlineVerb};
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
        SkPathBuilder::SkPathBuilder,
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
    pub(super) fn measure(
        css: *const u8,
        len: usize,
        lang: *const u8,
        n: usize,
        size: f32,
        weight: u32,
        italic: bool,
        scalar: u32,
        out: *mut f32,
        text: *const u16,
        count: usize,
    ) -> f32;
    pub(super) fn mask(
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
        color: bool,
        text: *const u16,
        count: usize,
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
        args: &SkFontArguments,
    ) -> Option<SkTypefaceRef> {
        let position = args.getVariationDesignPosition();
        let Some(data) = &self.0.data else {
            return Some(owner.clone());
        };
        if position.coordinateCount <= 0 || (data.uses_canvas() && !data.variable()) {
            return Some(owner.clone());
        }
        // SkTypeface::makeClone lends the coordinates for this call only.
        let axes = unsafe {
            std::slice::from_raw_parts(position.coordinates, position.coordinateCount as usize)
        };
        let variations: Vec<_> = axes
            .iter()
            .map(|axis| OpenTypeVariation {
                tag: axis.axis,
                value: axis.value,
            })
            .collect();
        // FontCustomPlatformData::GetFontPlatformData
        // (font_custom_platform_data.cc:231-236). The selected typeface
        // owns its coordinates across worker registration and eviction.
        let selected = DataFace::new(
            data.font.WithSizeAndVariations(1., &variations),
            axes,
            data.tables.clone(),
        );
        let mut selection = self.0.selection.clone();
        selection.family = selected.family();
        Some(typeface(Arc::new(Face {
            css: selection.family.clone(),
            selection,
            data: Some(selected),
            map: Default::default(),
        })))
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
        if self
            .0
            .data
            .as_ref()
            .is_some_and(|data| !data.uses_canvas())
        {
            rec.useStrokeForFakeBold();
        }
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
    fn metrics(&self, scalar: u32, text: &[u16]) -> ([f32; 5], f32) {
        let css = &self.face.css;
        let s = &self.face.selection;
        let mut out = [0.; 5];
        if !self.face.ensure_registered() {
            return (out, 0.);
        }
        let leading = unsafe {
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
                text.as_ptr(),
                text.len(),
            )
        };
        (out, leading)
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
        let mut result = GlyphMetrics::new(Format::kA8_Format);
        if let Some(data) = &self.face.data {
            if !data.uses_canvas() {
                // SkCustomTypeface.cpp:274-296. The strike derives both ink
                // bounds and its cached A8 mask from the same outline.
                let advance = data.font.HorizontalAdvance(u32::from(g.getGlyphID()));
                result.advance = self
                    .matrix
                    .mapPoint(SkPoint::make(advance as f32 * self.size, 0.));
                result.computeFromPath = true;
                return result;
            }
            if data.color() && data.font.HasColorGlyph(g.getGlyphID()) {
                result.maskFormat = Format::kARGB32_Format;
            }
        }
        let (scalar, text, emoji) = self.face.glyph_text(g.getGlyphID());
        if emoji {
            result.maskFormat = Format::kARGB32_Format;
        }
        let ([advance, l, t, r, b], _) = self.metrics(scalar, text.as_deref().unwrap_or_default());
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
        if self
            .face
            .data
            .as_ref()
            .is_some_and(|data| !data.uses_canvas())
        {
            unsafe { self.generateImageFromPath(g, out) }
                .expect("Web outline rasterization failed");
            return;
        }
        let css = &self.face.css;
        let s = &self.face.selection;
        let m = &self.matrix;
        let (x, y) = subpixel(g);
        // SkScalerContext.cpp: the caller owns the unfiltered mask buffer
        // for this synchronous call, including color glyphs.
        unsafe {
            std::ptr::write_bytes(out.cast::<u8>(), 0, g.imageSize());
            if matches!(g.maskFormat(), Format::kA8_Format | Format::kARGB32_Format)
                && g.imageSize() != 0
                && self.face.ensure_registered()
            {
                let (scalar, text, _) = self.face.glyph_text(g.getGlyphID());
                let text = text.as_deref().unwrap_or_default();
                mask(
                    css.as_ptr(),
                    css.len(),
                    s.locale.as_ptr(),
                    s.locale.len(),
                    self.size,
                    self.weight,
                    s.italic,
                    scalar,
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
                    g.maskFormat() == Format::kARGB32_Format,
                    text.as_ptr(),
                    text.len(),
                );
            }
        }
    }

    unsafe fn generatePath(&mut self, glyph: &SkGlyph) -> Option<GeneratedPath> {
        let data = self.face.data.as_ref()?;
        let mut path = SkPathBuilder::new();
        for command in data.font.GlyphOutline(glyph.getGlyphID(), self.size)? {
            let [x, y, a, b, c, d] = command.values.map(|v| v as f32);
            match command.verb {
                OutlineVerb::MoveTo => path.moveToXY(x, y),
                OutlineVerb::LineTo => path.lineToXY(x, y),
                OutlineVerb::QuadraticTo => path.quadToXY(x, y, a, b),
                OutlineVerb::CubicTo => path.cubicToXY(x, y, a, b, c, d),
                OutlineVerb::Close => path.close(),
            };
        }
        Some(GeneratedPath {
            path: path.detach(None).makeTransform(&self.matrix),
            modified: false,
        })
    }

    unsafe fn generateFontMetrics(&mut self, out: &mut SkFontMetrics) {
        // Blink SimpleFontData::PlatformInit (platform/fonts/simple_font_data.cc:
        // 168-176 at 6c1d401f) rounds ascent, descent and leading independently.
        // Keep the line gap out of glyph bounds and the alphabetic baseline.
        let ([ascent, descent, x, cap, avg], leading) = if let Some(data) = &self.face.data {
            let metric = |key| data.font.Metric(key).unwrap_or(0.) as f32 * self.size;
            (
                [
                    metric(FontMetric::kHorizontalAscender),
                    -metric(FontMetric::kHorizontalDescender),
                    metric(FontMetric::kXHeight),
                    metric(FontMetric::kCapHeight),
                    0.,
                ],
                metric(FontMetric::kHorizontalLineGap),
            )
        } else {
            self.metrics(0, &[])
        };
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
            fLeading: leading,
            fUnderlineThickness: 0.,
            fUnderlinePosition: 0.,
            fStrikeoutThickness: 0.,
            fStrikeoutPosition: 0.,
        };
    }
}
