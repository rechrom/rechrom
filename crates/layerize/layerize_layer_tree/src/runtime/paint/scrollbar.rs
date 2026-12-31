use crate::{
     geometry::{Rect, Size},
    cc::input::scrollbar::{Insets, Scrollbar as ScrollbarContract, ScrollbarOrientation},
};
use compositor_values::color4f::Color4f;
use skia::{
    include::core::{
        SkFontTypes::SkTextEncoding,
        SkPathTypes::SkPathFillType,
    },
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
use std::sync::Arc;
use crate::ui_resource::UIBitmap;
use paint_artifact::ScrollbarArrowButtonPaint;

// Kept: cc/layers/painted_scrollbar_layer.cc:322-361, RasterizeScrollbarPart.
pub trait IScrollbarRasterEngine: Send + Sync {
    fn CreateCanvas(&self, logical: Size, pixels: Size) -> Box<dyn IScrollbarCanvas>;
}

/// A single transparent N32 target. The delegate selects the theme parts
/// and owns the repaint flags. Only rasterization depends on the backend.
// Kept: cc/input/scrollbar.h:81-85 and scrollbar_layer_delegate.cc:205-216.
pub trait IScrollbarCanvas {
    fn MacThumb(&mut self, orientation: ScrollbarOrientation, left: bool, width: i32);
    fn Thumb(&mut self, rect: Rect, color: Color4f, rounded: bool);
    fn TrackAndButtons(
        &mut self,
        rect: Rect,
        color: Color4f,
        buttons: [&ScrollbarArrowButtonPaint; 2],
    );
    fn Finish(self: Box<Self>) -> UIBitmap;
}

pub struct ScrollbarRasterEngine;

impl IScrollbarRasterEngine for ScrollbarRasterEngine {
    fn CreateCanvas(&self, logical: Size, pixels: Size) -> Box<dyn IScrollbarCanvas> {
        Box::new(ScrollbarCanvas::new(logical, pixels))
    }
}

/// The retained Blink ScrollbarDisplayItem inputs consumed by cc's native
/// solid-color scrollbar layer. Geometry remains relative to the layer, as in
/// Chromium's WebScrollbar adapter.
#[derive(Clone)]
pub struct Scrollbar {
    pub element_id: crate::input_types::ElementId,
    orientation: ScrollbarOrientation,
    left_side_vertical: bool,
    overlay: bool,
    track: Rect,
    thumb: Rect,
    /// ScrollbarTheme::BackButtonRect / ForwardButtonRect with the arrow
    /// NativeThemeFluent::PaintArrowButton paints in each, relative to the
    /// scrollbar (scrollbar_layer_delegate.cc:117-131).
    back_button: paint_artifact::ScrollbarArrowButtonPaint,
    forward_button: paint_artifact::ScrollbarArrowButtonPaint,
    uses_fluent_scrollbars: bool,
    thumb_color: Color4f,
    track_color: Color4f,
    /// ScrollbarLayerDelegate::IsOpaque -> Scrollbar::IsOpaque.
    is_opaque: bool,
    painted_opacity: f32,
    painted_thumb_width: i32,
    rounded_thumb: bool,
    is_solid_color: bool,
    uses_solid_color_thumb: bool,
    uses_macos_painted_scrollbars: bool,
    minimum_thumb_length: i32,
    needs_update_display: bool,
    thumb_needs_repaint: bool,
    track_and_buttons_need_repaint: bool,
}

impl Scrollbar {
    pub fn from_paint(value: &paint_artifact::ScrollbarDisplayItemData) -> Self {
        let rect = |r: paint_artifact::PaintRect| {
            Rect::FromXYWH(
                r.x.round() as i32,
                r.y.round() as i32,
                r.width.round() as i32,
                r.height.round() as i32,
            )
        };
        Self {
            element_id: crate::input_types::ElementId::new(
                value.element_id.GetInternalValue(),
            ),
            orientation: if value.horizontal {
                ScrollbarOrientation::kHorizontal
            } else {
                ScrollbarOrientation::kVertical
            },
            left_side_vertical: value.left_side_vertical,
            overlay: value.overlay,
            track: rect(value.track_rect),
            thumb: rect(value.thumb_rect),
            back_button: value.back_button,
            forward_button: value.forward_button,
            uses_fluent_scrollbars: value.uses_fluent_scrollbars,
            thumb_color: Color4f {
                red: value.thumb_color.red,
                green: value.thumb_color.green,
                blue: value.thumb_color.blue,
                alpha: value.thumb_color.alpha,
            },
            track_color: Color4f {
                red: value.track_color.red,
                green: value.track_color.green,
                blue: value.track_color.blue,
                alpha: value.track_color.alpha,
            },
            is_opaque: value.is_opaque,
            painted_opacity: value.painted_opacity,
            painted_thumb_width: value.painted_thumb_width,
            rounded_thumb: value.rounded_thumb,
            is_solid_color: value.is_solid_color,
            uses_solid_color_thumb: value.uses_solid_color_thumb,
            uses_macos_painted_scrollbars: value.uses_macos_painted_scrollbars,
            minimum_thumb_length: value.minimum_thumb_length,
            needs_update_display: value.needs_update_display,
            thumb_needs_repaint: value.thumb_needs_repaint,
            track_and_buttons_need_repaint: value.track_and_buttons_need_repaint,
        }
    }

    /// The snapshot a full update hands a reused PaintedScrollbarLayer. The
    /// live Blink adapter would keep a thumb repaint the layer has not yet
    /// painted, and a changed painted thumb width or color reaches it as a
    /// thumb invalidation (MacScrollbarAnimatorImpl / theme); carry both
    /// into the replacement snapshot.
    pub fn ReplacingSnapshot(&self, next: Arc<Self>) -> Arc<Self> {
        let repaint = self.thumb_needs_repaint
            || self.rounded_thumb != next.rounded_thumb
            || self.painted_thumb_width != next.painted_thumb_width
            || self.thumb_color != next.thumb_color;
        // A changed button part (its painting state or geometry) is a
        // track-and-buttons invalidation of the live adapter
        // (ScrollbarThemeAura::PartsToInvalidateOnThumbPositionChange,
        // scrollbar_theme_aura.cc:388-401).
        let repaint_track = self.track_and_buttons_need_repaint
            || self.back_button != next.back_button
            || self.forward_button != next.forward_button
            || self.track != next.track;
        if (!repaint || next.thumb_needs_repaint)
            && (!repaint_track || next.track_and_buttons_need_repaint)
        {
            return next;
        }
        let mut updated = (*next).clone();
        updated.thumb_needs_repaint |= repaint;
        updated.track_and_buttons_need_repaint |= repaint_track;
        Arc::new(updated)
    }

    /// Blink's cc::Scrollbar retains a live WebScrollbar adapter, so
    /// ScrollableArea animation values are observed by the resident layer
    /// without rebuilding the PaintArtifact.  Rechrom's package boundary is
    /// immutable; replace precisely those live-adapter values instead.
    pub fn WithPaintedAnimation(
        &self,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    ) -> Self {
        let mut updated = self.clone();
        updated.painted_opacity = opacity;
        updated.painted_thumb_width = thumb_width;
        // MacScrollbarAnimatorImpl invalidates the thumb part
        // (SetNeedsPaintInvalidation(kThumbPart)) when the animation changes
        // its painted width or requests a repaint.
        let repaint = needs_repaint || self.painted_thumb_width != thumb_width;
        updated.needs_update_display |= repaint;
        updated.thumb_needs_repaint |= repaint;
        updated
    }
}

fn ButtonRect(button: &paint_artifact::ScrollbarArrowButtonPaint) -> Rect {
    Rect::FromXYWH(
        button.offset.x.round() as i32,
        button.offset.y.round() as i32,
        button.size.width.round() as i32,
        button.size.height.round() as i32,
    )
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
            data, SkFontArguments::new(), face_index, false,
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
        .or_else(|| ArrowIconTypeface(glyph.typeface as *const _ as usize, &face.bytes, face.face_index));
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
                    DrawArrowTriangle(
                        canvas,
                        arrow.map(|p| (p.x as f32, p.y as f32)),
                        foreground,
                    );
                }
            }
        });
    }

    fn Finish(self: Box<Self>) -> UIBitmap {
        let row_bytes = self.row_bytes();
        UIBitmap::FromPixels(self.pixel_size, self.pixels, row_bytes, false)
    }
}

impl ScrollbarContract<dyn IScrollbarCanvas> for Scrollbar {
    fn IsSame(&self, other: &dyn ScrollbarContract<dyn IScrollbarCanvas>) -> bool {
        std::ptr::eq(self as &dyn ScrollbarContract<dyn IScrollbarCanvas>, other)
    }
    fn Orientation(&self) -> ScrollbarOrientation {
        self.orientation
    }
    fn IsLeftSideVerticalScrollbar(&self) -> bool {
        self.left_side_vertical
    }
    fn IsSolidColor(&self) -> bool {
        self.is_solid_color
    }
    fn IsOverlay(&self) -> bool {
        self.overlay
    }
    fn IsRunningWebTest(&self) -> bool {
        false
    }
    fn IsFluentOverlayScrollbarMinimalMode(&self) -> bool {
        false
    }
    fn HasThumb(&self) -> bool {
        self.thumb.width() > 0 && self.thumb.height() > 0
    }
    fn SupportsDragSnapBack(&self) -> bool {
        true
    }
    fn JumpOnTrackClick(&self) -> bool {
        false
    }
    // scrollbar_layer_delegate.cc IsOpaque: Scrollbar::IsOpaque.
    fn IsOpaque(&self) -> bool {
        self.is_opaque
    }
    fn MinimumThumbLength(&self) -> i32 {
        self.minimum_thumb_length
    }
    fn ThumbRect(&self) -> Rect {
        self.thumb
    }
    fn TrackRect(&self) -> Rect {
        self.track
    }
    // ScrollbarLayerDelegate::BackButtonRect / ForwardButtonRect
    // (scrollbar_layer_delegate.cc:117-131).
    fn BackButtonRect(&self) -> Rect {
        ButtonRect(&self.back_button)
    }
    fn ForwardButtonRect(&self) -> Rect {
        ButtonRect(&self.forward_button)
    }
    fn Opacity(&self) -> f32 {
        self.painted_opacity
    }
    fn HasTickmarks(&self) -> bool {
        false
    }
    // ScrollbarLayerDelegate::ThumbNeedsRepaint / ClearThumbNeedsRepaint /
    // TrackAndButtonsNeedRepaint (scrollbar_layer_delegate.cc:132-146) read
    // Blink Scrollbar's per-part flags, not NeedsUpdateDisplay: a thumb move
    // marks the display update without asking for a thumb re-raster.
    fn ThumbNeedsRepaint(&self) -> bool {
        self.thumb_needs_repaint
    }
    fn ClearThumbNeedsRepaint(&mut self) {
        self.thumb_needs_repaint = false;
    }
    fn TrackAndButtonsNeedRepaint(&self) -> bool {
        self.track_and_buttons_need_repaint
    }
    fn PaintThumb(&mut self, canvas: &mut (dyn IScrollbarCanvas + 'static), rect: &Rect) {
        if self.uses_macos_painted_scrollbars {
            canvas.MacThumb(self.orientation, self.left_side_vertical, self.painted_thumb_width);
        } else if !self.is_solid_color {
            canvas.Thumb(*rect, self.thumb_color, self.rounded_thumb);
        }
        // scrollbar_layer_delegate.cc:205-216.
        self.thumb_needs_repaint = false;
    }
    // ScrollbarLayerDelegate::PaintTrackAndButtons (scrollbar_layer_delegate.cc)
    // -> ScrollbarTheme::PaintTrackAndButtons: the track background part over
    // the whole layer (ScrollbarThemeFluent::PaintTrackBackground, classic
    // scrollbars uninset). Rechrom's non-mac web theme carries the track part
    // as the theme's track color, as the non-composited ScrollableAreaPainter
    // records it; the macOS theme paints no track here.
    fn PaintTrackAndButtons(&mut self, canvas: &mut (dyn IScrollbarCanvas + 'static), rect: &Rect) {
        if !self.uses_macos_painted_scrollbars && !self.overlay {
            canvas.TrackAndButtons(
                *rect, self.track_color, [&self.back_button, &self.forward_button],
            );
        }
        self.track_and_buttons_need_repaint = false;
    }
    fn ThumbColor(&self) -> Color4f {
        self.thumb_color
    }
    fn NeedsUpdateDisplay(&self) -> bool {
        self.needs_update_display
    }
    fn ClearNeedsUpdateDisplay(&mut self) {
        self.needs_update_display = false;
    }
    fn UsesNinePatchThumbResource(&self) -> bool {
        false
    }
    fn NinePatchThumbCanvasSize(&self) -> Size {
        Size::default()
    }
    fn NinePatchThumbAperture(&self) -> Rect {
        Rect::default()
    }
    // ScrollbarLayerDelegate::UsesSolidColorThumb: the theme's
    // UsesSolidColorThumb (ScrollbarThemeFluent: true), not IsSolidColor.
    fn UsesSolidColorThumb(&self) -> bool {
        self.uses_solid_color_thumb
    }
    fn SolidColorThumbInsets(&self) -> Insets {
        Insets::default()
    }
    fn UsesNinePatchTrackAndButtonsResource(&self) -> bool {
        false
    }
    fn NinePatchTrackAndButtonsCanvasSize(&self, _scale: f32) -> Size {
        Size::default()
    }
    fn NinePatchTrackAndButtonsAperture(&self, _scale: f32) -> Rect {
        Rect::default()
    }
    fn ShrinkMainThreadedMinimalModeThumbRect(&self, rect: &mut Rect) -> Rect {
        *rect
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
