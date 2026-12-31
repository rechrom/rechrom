#![allow(non_snake_case)]
//! Rasterize cc scrollbar parts into their final UI resource bitmap.
use compositor_values::color4f::Color4f;
pub use layerize_commit::runtime::paint::{IScrollbarCanvas, IScrollbarRasterEngine};
use layerize_commit::{
    cc::input::scrollbar::ScrollbarOrientation,
    geometry::{Rect, Size},
    runtime::paint::ScrollbarButtonRect as ButtonRect,
    ui_resource::UIBitmap,
};
use paint_artifact::ScrollbarArrowButtonPaint;
use skia::{
    include::core::{SkFontTypes::SkTextEncoding, SkPathTypes::SkPathFillType},
    raster_target::{PixelFormat, RasterTarget},
    src::core::{
        SkColor::SkColor4f,
        SkFont::{Edging, SkFont},
        SkPaint::SkPaint,
        SkPathBuilder::SkPathBuilder,
        SkPoint::SkPoint,
        SkRRect::SkRRect,
        SkRect::SkRect,
        SkTextBlob::SkTextBlob,
        SkTypeface::SkTypefaceRef,
    },
};
pub struct ScrollbarRasterEngine;

impl IScrollbarRasterEngine for ScrollbarRasterEngine {
    fn CreateCanvas(&self, logical: Size, pixels: Size) -> Box<dyn IScrollbarCanvas> {
        Box::new(ScrollbarCanvas::new(logical, pixels))
    }
}

/// The button's (background, arrow foreground) colors.
fn ButtonColors(button: &paint_artifact::ScrollbarArrowButtonPaint) -> (Color4f, Color4f) {
    let background = Color4f {
        red: button.background.red,
        green: button.background.green,
        blue: button.background.blue,
        alpha: button.background.alpha,
    };
    let foreground = Color4f {
        red: button.foreground.red,
        green: button.foreground.green,
        blue: button.foreground.blue,
        alpha: button.foreground.alpha,
    };
    (background, foreground)
}

/// The N32 SkBitmap and SkiaPaintCanvas of PaintedScrollbarLayer::
/// RasterizeScrollbarPart (painted_scrollbar_layer.cc:322-361): the part is
/// painted through Skia into a premultiplied bitmap cleared transparent,
/// under a canvas scaled from the part's layer size to its content size. The
/// byte order is Skia's N32 (BGRA on the supported little-endian hosts).
pub struct ScrollbarCanvas {
    logical_size: Size,
    pixel_size: Size,
    pixels: Vec<u8>,
}

impl ScrollbarCanvas {
    /// SkBitmap::tryAllocN32Pixels then canvas.clear(SkColors::kTransparent)
    /// (painted_scrollbar_layer.cc:333-350): the zeroed allocation is the
    /// cleared bitmap.
    pub fn new(logical_size: Size, pixel_size: Size) -> Self {
        let len = pixel_size.width().max(0) as usize * pixel_size.height().max(0) as usize * 4;
        Self {
            logical_size,
            pixel_size,
            pixels: vec![0; len],
        }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixel_size(&self) -> Size {
        self.pixel_size
    }

    pub fn row_bytes(&self) -> usize {
        self.pixel_size.width().max(0) as usize * 4
    }

    /// Runs `paint` on the SkCanvas over the bitmap, scaled by
    /// content size / layer size (painted_scrollbar_layer.cc:352-355), as
    /// RasterizeScrollbarPart runs the part's paint function.
    fn Paint(&mut self, paint: impl FnOnce(&mut RasterTarget<'_>)) {
        let logical_w = self.logical_size.width();
        let logical_h = self.logical_size.height();
        let (width, height) = (self.pixel_size.width(), self.pixel_size.height());
        if logical_w <= 0 || logical_h <= 0 || width <= 0 || height <= 0 {
            return;
        }
        let row_bytes = self.row_bytes();
        let Ok(mut canvas) = RasterTarget::new(
            &mut self.pixels,
            width,
            height,
            row_bytes,
            PixelFormat::Bgra8888,
            None,
        ) else {
            return;
        };
        canvas.scale(
            width as f32 / logical_w as f32,
            height as f32 / logical_h as f32,
        );
        paint(&mut canvas);
        let _ = canvas.finish();
    }
}

fn Flags(color: Color4f, antialias: bool) -> SkPaint {
    let mut flags = SkPaint::default();
    flags.setColor4f(
        &SkColor4f {
            fR: color.red,
            fG: color.green,
            fB: color.blue,
            fA: color.alpha,
        },
        None,
    );
    flags.setAntiAlias(antialias);
    flags
}

fn SkRectFromRect(rect: Rect) -> SkRect {
    SkRect::MakeXYWH(
        rect.x() as f32,
        rect.y() as f32,
        rect.width() as f32,
        rect.height() as f32,
    )
}

/// canvas->drawRect / drawIRect with default (non-anti-aliased) PaintFlags.
fn DrawRect(canvas: &mut RasterTarget<'_>, rect: Rect, color: Color4f) {
    let _ = unsafe { canvas.draw_rect(&SkRectFromRect(rect), &Flags(color, false)) };
}

/// NativeThemeBase::PaintArrow (native_theme_base.cc:500-508): drawPath of
/// the PathForArrow triangle with default (non-anti-aliased) PaintFlags.
fn DrawArrowTriangle(canvas: &mut RasterTarget<'_>, points: [(f32, f32); 3], color: Color4f) {
    let mut builder = SkPathBuilder::with_fill_type(SkPathFillType::kWinding);
    builder.moveToXY(points[0].0, points[0].1);
    builder.lineToXY(points[1].0, points[1].1);
    builder.lineToXY(points[2].0, points[2].1);
    builder.close();
    let path = builder.detach(None);
    let _ = unsafe { canvas.draw_path(&path, &Flags(color, false)) };
}

/// The SkTypeface NativeThemeFluent::GetArrowIconTypeface matched
/// (native_theme_fluent.cc:339-345), made from the face the embedding's
/// platform font manager matched as SkFontMgr::makeFromData makes one: the
/// DirectWrite typeface on Windows (SkFontMgr_DirectWrite ->
/// DWriteFontTypeface::MakeFromStream), Fontations elsewhere. Kept per
/// thread for the process-lifetime face, as NativeThemeFluent caches
/// typeface_; `key` is the face's identity.
fn ArrowIconTypeface(key: usize, bytes: &[u8], face_index: u32) -> Option<SkTypefaceRef> {
    use skia::{include::core::SkFontArguments::SkFontArguments, src::core::SkData::SkData};
    thread_local! {
        static TYPEFACE: std::cell::RefCell<Option<(usize, Option<SkTypefaceRef>)>> =
            const { std::cell::RefCell::new(None) };
    }
    TYPEFACE.with(|cached| {
        if let Some((cached_key, typeface)) = cached.borrow().as_ref() {
            if *cached_key == key {
                return typeface.clone();
            }
        }
        if bytes.is_empty() {
            return None;
        }
        let data = unsafe { SkData::MakeWithCopy(bytes.as_ptr(), bytes.len()) };
        let typeface = skia::src::ports::typeface_from_data::make(
            data,
            SkFontArguments::new(),
            face_index,
            false,
        );
        *cached.borrow_mut() = Some((key, typeface.clone()));
        typeface
    })
}

/// NativeThemeFluent::PaintArrowButton's icon branch (native_theme_fluent.cc:
/// 243-255): `SkFont font(typeface, bounding_rect.width())` with kAntiAlias
/// edging and subpixel positioning, then `canvas->drawTextBlob(
/// SkTextBlob::MakeFromString(code point, font), bounding_rect.x(),
/// bounding_rect.bottom(), fg_flags)` with anti-aliased fg_flags.
fn DrawArrowGlyph(
    canvas: &mut RasterTarget<'_>,
    glyph: &paint_artifact::ScrollbarArrowGlyphPaint,
    color: Color4f,
) {
    let face = &glyph.typeface.face;
    // A host that supplies its own typeface for the face (the Canvas
    // embedder's platform font, SharedFontBytes::with_platform_typeface)
    // wins; otherwise the typeface is made from the face bytes as
    // SkFontMgr::makeFromData makes one. Native embedders attach no
    // SkTypefaceRef, so they always take the second path; the WASI build's
    // makeFromData has no backend. The layer tree selects no platform.
    let typeface = face
        .bytes
        .platform_typeface::<SkTypefaceRef>(face.face_index)
        .cloned()
        .or_else(|| {
            ArrowIconTypeface(
                glyph.typeface as *const _ as usize,
                &face.bytes,
                face.face_index,
            )
        });
    let Some(typeface) = typeface else {
        return;
    };
    let mut font = SkFont::with_size(Some(typeface), glyph.size as f32);
    font.setEdging(Edging::kAntiAlias);
    font.setSubpixel(true);
    let mut text = [0u8; 4];
    let text = glyph.CodePoint().encode_utf8(&mut text);
    let Ok(blob) = (unsafe {
        SkTextBlob::MakeFromText(
            text.as_ptr().cast(),
            text.len(),
            &font,
            SkTextEncoding::kUTF8,
        )
    }) else {
        return;
    };
    let origin = SkPoint {
        fX: glyph.origin.x as f32,
        fY: glyph.origin.y as f32,
    };
    let _ = unsafe { canvas.draw_text_blob(&blob, origin, &Flags(color, true)) };
}

// Source: ui/native_theme/native_theme_mac.mm:142-181: the thumb is an
// anti-aliased rounded rect inset from the track box.
fn DrawMacScrollbarThumb(
    canvas: &mut RasterTarget<'_>,
    logical_size: Size,
    orientation: ScrollbarOrientation,
    left_side_vertical: bool,
    track_box_width: i32,
) {
    let logical_w = logical_size.width().max(0) as f32;
    let logical_h = logical_size.height().max(0) as f32;
    if logical_w == 0.0 || logical_h == 0.0 || track_box_width <= 0 {
        return;
    }
    let track = track_box_width as f32;
    let (mut x, mut y, mut w, mut h) = match orientation {
        ScrollbarOrientation::kHorizontal => (0.0, logical_h - track, logical_w, track),
        ScrollbarOrientation::kVertical if left_side_vertical => (0.0, 0.0, track, logical_h),
        ScrollbarOrientation::kVertical => (logical_w - track, 0.0, track, logical_h),
    };
    let base = 2.0;
    let (top, left, bottom, right) = match orientation {
        ScrollbarOrientation::kHorizontal => (base + 1.0, base, base, base),
        ScrollbarOrientation::kVertical => (base, base + 1.0, base, base),
    };
    x += left;
    y += top;
    w = (w - left - right).max(0.0);
    h = (h - top - bottom).max(0.0);
    if w == 0.0 || h == 0.0 {
        return;
    }
    let radius = w.min(h) * 0.5;
    let rrect = SkRRect::MakeRectXY(&SkRect::MakeXYWH(x, y, w, h), radius, radius);
    // Black at alpha 0x80.
    let color = Color4f {
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        alpha: 128.0 / 255.0,
    };
    let _ = unsafe { canvas.draw_rrect(&rrect, &Flags(color, true)) };
}

impl IScrollbarCanvas for ScrollbarCanvas {
    fn MacThumb(&mut self, orientation: ScrollbarOrientation, left: bool, width: i32) {
        let logical_size = self.logical_size;
        self.Paint(|canvas| DrawMacScrollbarThumb(canvas, logical_size, orientation, left, width));
    }

    fn Thumb(&mut self, rect: Rect, color: Color4f, rounded: bool) {
        if rounded {
            let radius = rect.width().min(rect.height()) as f32 * 0.5;
            let thumb = SkRRect::MakeRectXY(&SkRectFromRect(rect), radius, radius);
            self.Paint(|canvas| {
                let _ = unsafe { canvas.draw_rrect(&thumb, &Flags(color, true)) };
            });
        } else {
            self.Paint(|canvas| DrawRect(canvas, rect, color));
        }
    }

    fn TrackAndButtons(
        &mut self,
        track_rect: Rect,
        track_color: Color4f,
        buttons: [&ScrollbarArrowButtonPaint; 2],
    ) {
        self.Paint(|canvas| {
            // NativeThemeFluent::PaintScrollbarTrack
            // (native_theme_fluent.cc:327-337): drawIRect of the track.
            DrawRect(canvas, track_rect, track_color);
            // ScrollbarTheme::PaintTrackBackgroundAndButtons then paints
            // each button through ScrollbarThemeAura::PaintButton ->
            // NativeThemeFluent::PaintArrowButton (native_theme_fluent.cc:
            // 154-260): a plain non-overlay background rect, then the
            // Segoe Fluent Icons glyph when the typeface was matched
            // (lines 235-255), else the NativeThemeBase::PaintArrow
            // triangle (lines 256-259).
            for button in buttons {
                let rect = ButtonRect(button);
                if rect.IsEmpty() {
                    continue;
                }
                let (background, foreground) = ButtonColors(button);
                DrawRect(canvas, rect, background);
                if let Some(glyph) = button.arrow_glyph.as_ref() {
                    DrawArrowGlyph(canvas, glyph, foreground);
                } else if let Some(arrow) = button.arrow {
                    DrawArrowTriangle(canvas, arrow.map(|p| (p.x as f32, p.y as f32)), foreground);
                }
            }
        });
    }

    fn Finish(self: Box<Self>) -> UIBitmap {
        let row_bytes = self.row_bytes();
        UIBitmap::FromPixels(self.pixel_size, self.pixels, row_bytes, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_vertical_thumb_matches_native_theme_insets_at_two_x() {
        let mut canvas = ScrollbarRasterEngine.CreateCanvas(Size::new(16, 40), Size::new(32, 80));
        canvas.MacThumb(ScrollbarOrientation::kVertical, false, 12);
        let bitmap = canvas.Finish();
        let pixels = bitmap.GetPixels();

        let row = 40usize;
        let visible_columns = (0..32usize)
            .filter(|&x| pixels[(row * 32 + x) * 4 + 3] != 0)
            .collect::<Vec<_>>();
        assert_eq!(visible_columns, (14..28).collect::<Vec<_>>());
        assert_eq!(pixels[(row * 32 + 21) * 4 + 3], 128);
        assert_eq!(pixels[3], 0);
    }
}
