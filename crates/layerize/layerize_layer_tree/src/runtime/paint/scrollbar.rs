use crate::{
     geometry::{Rect, Size},
    cc::input::scrollbar::{Insets, Scrollbar as ScrollbarContract, ScrollbarOrientation},
};
use compositor_values::color4f::Color4f;
use std::sync::Arc;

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
    painted_opacity: f32,
    painted_thumb_width: i32,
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
            painted_opacity: value.painted_opacity,
            painted_thumb_width: value.painted_thumb_width,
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

/// Transparent N32-premultiplied bitmap used by PaintedScrollbarLayer's
/// source-shaped RasterizeScrollbarPart operation. The byte order is native
/// little-endian BGRA, matching Skia's N32 upload on the supported mac host.
pub struct ScrollbarCanvas {
    logical_size: Size,
    pixel_size: Size,
    pixels: Vec<u8>,
}

impl ScrollbarCanvas {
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

    /// Fills the whole part bitmap with `color`, premultiplied into the
    /// canvas' native BGRA order.
    fn FillSolid(&mut self, color: Color4f) {
        let alpha = color.alpha.clamp(0.0, 1.0);
        let channel = |value: f32| (value.clamp(0.0, 1.0) * alpha * 255.0).round() as u8;
        let pixel = [
            channel(color.blue),
            channel(color.green),
            channel(color.red),
            (alpha * 255.0).round() as u8,
        ];
        for target in self.pixels.chunks_exact_mut(4) {
            target.copy_from_slice(&pixel);
        }
    }

    /// Writes one premultiplied pixel of `color` (source-over is a plain
    /// store for the opaque theme colors; translucent ones blend).
    fn BlendPixel(&mut self, px: i32, py: i32, color: Color4f) {
        let alpha = color.alpha.clamp(0.0, 1.0);
        let offset = (py as usize * self.pixel_size.width() as usize + px as usize) * 4;
        let source = [color.blue, color.green, color.red];
        for (index, value) in source.into_iter().enumerate() {
            let dst = self.pixels[offset + index] as f32 / 255.0;
            let out = value.clamp(0.0, 1.0) * alpha + dst * (1.0 - alpha);
            self.pixels[offset + index] = (out * 255.0).round() as u8;
        }
        let dst_alpha = self.pixels[offset + 3] as f32 / 255.0;
        self.pixels[offset + 3] = ((alpha + dst_alpha * (1.0 - alpha)) * 255.0).round() as u8;
    }

    /// A non-anti-aliased SkCanvas fill of a logical-space polygon under the
    /// raster scale (RasterizeScrollbarPart scales the canvas by the
    /// internal contents scale, painted_scrollbar_layer.cc:322-361): a
    /// device pixel is covered when its center lies inside.
    fn FillPolygon(&mut self, points: &[(f32, f32)], color: Color4f) {
        let logical_w = self.logical_size.width().max(0) as f32;
        let logical_h = self.logical_size.height().max(0) as f32;
        if logical_w == 0.0 || logical_h == 0.0 || points.len() < 3 {
            return;
        }
        let sx = self.pixel_size.width() as f32 / logical_w;
        let sy = self.pixel_size.height() as f32 / logical_h;
        let device: Vec<(f32, f32)> = points.iter().map(|(x, y)| (x * sx, y * sy)).collect();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in &device {
            min_x = min_x.min(*x);
            min_y = min_y.min(*y);
            max_x = max_x.max(*x);
            max_y = max_y.max(*y);
        }
        let x0 = (min_x.floor() as i32).max(0);
        let y0 = (min_y.floor() as i32).max(0);
        let x1 = (max_x.ceil() as i32).min(self.pixel_size.width());
        let y1 = (max_y.ceil() as i32).min(self.pixel_size.height());
        for py in y0..y1 {
            let cy = py as f32 + 0.5;
            for px in x0..x1 {
                let cx = px as f32 + 0.5;
                // Non-zero winding of the closed polygon at the center.
                let mut winding = 0;
                for index in 0..device.len() {
                    let (ax, ay) = device[index];
                    let (bx, by) = device[(index + 1) % device.len()];
                    let cross = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay);
                    if ay <= cy {
                        if by > cy && cross > 0.0 {
                            winding += 1;
                        }
                    } else if by <= cy && cross < 0.0 {
                        winding -= 1;
                    }
                }
                if winding != 0 {
                    self.BlendPixel(px, py, color);
                }
            }
        }
    }

    fn FillRect(&mut self, rect: Rect, color: Color4f) {
        let (x, y) = (rect.x() as f32, rect.y() as f32);
        let (r, b) = (
            (rect.x() + rect.width()) as f32,
            (rect.y() + rect.height()) as f32,
        );
        self.FillPolygon(&[(x, y), (r, y), (r, b), (x, b)], color);
    }

    // Source: ui/native_theme/native_theme_mac.mm:142-181. Coverage sampling
    // stands in for Skia's antialiasing while retaining the same rounded bounds.
    fn DrawMacScrollbarThumb(
        &mut self,
        orientation: ScrollbarOrientation,
        left_side_vertical: bool,
        track_box_width: i32,
    ) {
        let logical_w = self.logical_size.width().max(0) as f32;
        let logical_h = self.logical_size.height().max(0) as f32;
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
        let sx = self.pixel_size.width() as f32 / logical_w;
        let sy = self.pixel_size.height() as f32 / logical_h;
        let samples = [
            (0.125f32, 0.125f32),
            (0.375, 0.125),
            (0.625, 0.125),
            (0.875, 0.125),
            (0.125, 0.375),
            (0.375, 0.375),
            (0.625, 0.375),
            (0.875, 0.375),
            (0.125, 0.625),
            (0.375, 0.625),
            (0.625, 0.625),
            (0.875, 0.625),
            (0.125, 0.875),
            (0.375, 0.875),
            (0.625, 0.875),
            (0.875, 0.875),
        ];
        let cx0 = x + radius;
        let cx1 = x + w - radius;
        let cy0 = y + radius;
        let cy1 = y + h - radius;
        for py in 0..self.pixel_size.height().max(0) {
            for px in 0..self.pixel_size.width().max(0) {
                let mut covered = 0u8;
                for (ox, oy) in samples {
                    let lx = (px as f32 + ox) / sx;
                    let ly = (py as f32 + oy) / sy;
                    let qx = lx.clamp(cx0, cx1);
                    let qy = ly.clamp(cy0, cy1);
                    if (lx - qx) * (lx - qx) + (ly - qy) * (ly - qy) <= radius * radius {
                        covered += 1;
                    }
                }
                if covered != 0 {
                    let alpha = ((128u16 * covered as u16 + 8) / 16) as u8;
                    let offset = (py as usize * self.pixel_size.width() as usize + px as usize) * 4;
                    self.pixels[offset + 3] = alpha;
                }
            }
        }
    }
}

impl ScrollbarContract<ScrollbarCanvas> for Scrollbar {
    fn IsSame(&self, other: &dyn ScrollbarContract<ScrollbarCanvas>) -> bool {
        std::ptr::eq(self as &dyn ScrollbarContract<ScrollbarCanvas>, other)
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
    fn IsOpaque(&self) -> bool {
        !self.overlay && self.thumb_color.alpha >= 1.0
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
    fn PaintThumb(&mut self, canvas: &mut ScrollbarCanvas, _rect: &Rect) {
        if self.uses_macos_painted_scrollbars {
            canvas.DrawMacScrollbarThumb(
                self.orientation,
                self.left_side_vertical,
                self.painted_thumb_width,
            );
        } else if !self.is_solid_color {
            // ScrollbarThemeAura::PaintThumb (scrollbar_theme_aura.cc, also
            // ScrollbarThemeFluent's): the WebThemeEngine thumb part over the
            // thumb rect. Rechrom's non-mac web theme carries that part as
            // the theme's thumb color, as the non-composited
            // ScrollableAreaPainter records it.
            canvas.FillSolid(self.thumb_color);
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
    fn PaintTrackAndButtons(&mut self, canvas: &mut ScrollbarCanvas, _rect: &Rect) {
        if !self.uses_macos_painted_scrollbars && !self.overlay {
            canvas.FillSolid(self.track_color);
            // ScrollbarTheme::PaintTrackBackgroundAndButtons then paints each
            // button through ScrollbarThemeAura::PaintButton ->
            // NativeThemeFluent::PaintArrowButton (native_theme_fluent.cc:
            // 154-260): a plain non-overlay background rect, then the
            // NativeThemeBase::PaintArrow triangle (native_theme_base.cc:
            // 500-508) without anti-aliasing.
            for button in [self.back_button, self.forward_button] {
                let rect = ButtonRect(&button);
                if rect.IsEmpty() {
                    continue;
                }
                let (background, foreground) = ButtonColors(&button);
                canvas.FillRect(rect, background);
                if let Some(arrow) = button.arrow {
                    let points = arrow.map(|p| (p.x as f32, p.y as f32));
                    canvas.FillPolygon(&points, foreground);
                }
            }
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
        let mut canvas = ScrollbarCanvas::new(Size::new(16, 40), Size::new(32, 80));
        canvas.DrawMacScrollbarThumb(ScrollbarOrientation::kVertical, false, 12);

        let row = 40usize;
        let visible_columns = (0..32usize)
            .filter(|&x| canvas.pixels[(row * 32 + x) * 4 + 3] != 0)
            .collect::<Vec<_>>();
        assert_eq!(visible_columns, (14..28).collect::<Vec<_>>());
        assert_eq!(canvas.pixels[(row * 32 + 21) * 4 + 3], 128);
        assert_eq!(canvas.pixels[3], 0);
    }
}
