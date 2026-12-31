use crate::{
     geometry::{Rect, Size},
    cc::input::scrollbar::{Insets, Scrollbar as ScrollbarContract, ScrollbarOrientation},
};
use compositor_values::color4f::Color4f;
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

pub fn ButtonRect(button: &paint_artifact::ScrollbarArrowButtonPaint) -> Rect {
    Rect::FromXYWH(
        button.offset.x.round() as i32,
        button.offset.y.round() as i32,
        button.size.width.round() as i32,
        button.size.height.round() as i32,
    )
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
