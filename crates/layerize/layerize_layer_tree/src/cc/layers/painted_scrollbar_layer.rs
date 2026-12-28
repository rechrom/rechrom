// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license.
// Source: cc/layers/painted_scrollbar_layer.h:25-119, painted_scrollbar_layer.cc:1-368.
use super::{
    layer::{Layer, LayerBorrow, LayerContext, LayerObject, LayerRef, MainLayerHostId},
    scrollbar_layer_base::{
        ScrollbarLayerBase, ScrollbarLayerImplTarget, ScrollbarLayerObject, ScrollbarLayerType,
    },
};
use crate::{
     {geometry::{Rect, Size}, values::UIResourceId},
    cc::{input::scrollbar::Scrollbar as _, trees::commit_state::CommitState},
     ui_resource::UIBitmap,
    runtime::paint::{Scrollbar, ScrollbarCanvas},
};
use std::sync::{Arc, RwLock};

/// The PaintedScrollbarLayerImpl setters that
/// PaintedScrollbarLayer::PushPropertiesTo calls
/// (cc/layers/painted_scrollbar_layer.cc:62-121 PushDirtyPropertiesTo), on the resident
/// push target. Implementors forward each call to the native setter.
// Kept: push target the compositor's LayerImpl implements.
pub trait PaintedScrollbarLayerImplTarget: ScrollbarLayerImplTarget {
    fn painted_SetInternalContentsScaleAndBounds(&mut self, scale: f32, bounds: Size);
    fn painted_SetThumbUIResourceId(&mut self, id: UIResourceId);
    /// set_track_and_buttons_ui_resource_id (painted_scrollbar_layer.cc:80-85).
    fn painted_SetTrackAndButtonsUIResourceId(&mut self, id: UIResourceId);
    /// SetThumbColor (painted_scrollbar_layer.cc:100-102), pushed only once
    /// the solid-color thumb has a color.
    fn painted_SetThumbColor(&mut self, color: compositor_values::color4f::Color4f);
    fn painted_SetScrollbarPaintedOpacity(&mut self, opacity: f32);
    fn painted_SetTrackRect(&mut self, rect: Rect);
    fn painted_SetMinimumThumbLength(&mut self, length: i32);
    fn painted_SetThumbThickness(&mut self, thickness: i32);
    fn painted_set_is_overlay_scrollbar(&mut self, is_overlay: bool);
}

/// Source: cc/layers/painted_scrollbar_layer.cc:322-361 RasterizeScrollbarPart. The
/// thumb is painted on the main thread through the layer's own scrollbar
/// adapter, which clears its thumb-repaint flag exactly as Blink's
/// ScrollbarLayerDelegate::PaintThumb does (scrollbar_layer_delegate.cc:205-216
/// PaintThumb -> ClearThumbNeedsRepaint); the UIResourceBitmap is allocated
/// from the painted pixels.
fn RasterizeScrollbarThumb(scrollbar: &mut Scrollbar, logical_size: Size, pixel_size: Size) -> UIBitmap {
    let mut canvas = ScrollbarCanvas::new(logical_size, pixel_size);
    scrollbar.PaintThumb(
        &mut canvas,
        &Rect::FromXYWH(0, 0, logical_size.width(), logical_size.height()),
    );
    UIBitmap::FromPixels(
        canvas.pixel_size(),
        canvas.pixels().to_vec(),
        canvas.row_bytes(),
        false,
    )
}

/// Source: cc/layers/painted_scrollbar_layer.cc:247-277
/// UpdateTrackAndButtonsIfNeeded's RasterizeScrollbarPart over the layer's
/// bounds, painted through the layer's scrollbar adapter
/// (Scrollbar::PaintTrackAndButtons).
fn RasterizeScrollbarTrackAndButtons(
    scrollbar: &mut Scrollbar,
    logical_size: Size,
    pixel_size: Size,
) -> UIBitmap {
    let mut canvas = ScrollbarCanvas::new(logical_size, pixel_size);
    scrollbar.PaintTrackAndButtons(
        &mut canvas,
        &Rect::FromXYWH(0, 0, logical_size.width(), logical_size.height()),
    );
    UIBitmap::FromPixels(
        canvas.pixel_size(),
        canvas.pixels().to_vec(),
        canvas.row_bytes(),
        false,
    )
}

#[derive(Clone, Copy)]
struct PaintedState {
    internal_contents_scale: f32,
    internal_content_bounds: Size,
    thumb_resource: UIResourceId,
    /// track_and_buttons_resource_ (painted_scrollbar_layer.h) and the
    /// scaled layer size it was rasterized at.
    track_and_buttons_resource: UIResourceId,
    track_and_buttons_pixel_size: Size,
    /// thumb_color_ (painted_scrollbar_layer.h): set only for a solid-color
    /// thumb (UpdateThumbIfNeeded, painted_scrollbar_layer.cc:279-296).
    thumb_color: Option<compositor_values::color4f::Color4f>,
    painted_opacity: f32,
    minimum_thumb_length: i32,
    thumb_thickness: i32,
    track_rect: crate::geometry::Rect,
    is_overlay: bool,
}

pub struct PaintedScrollbarLayer {
    base_: ScrollbarLayerBase,
    scrollbar_: RwLock<Arc<Scrollbar>>,
    state_: RwLock<PaintedState>,
    /// uses_solid_color_thumb_ (painted_scrollbar_layer.cc:56), fixed at
    /// construction from the scrollbar's theme.
    uses_solid_color_thumb_: bool,
}

impl PaintedScrollbarLayer {
    // Source: painted_scrollbar_layer.cc:31-38. Chromium reuses the resident
    // layer when the ScrollbarDisplayItem still names the same WebScrollbar.
    // Rechrom receives a fresh immutable snapshot for that same logical item,
    // so replace the snapshot inside the already selected existing layer while
    // preserving its Layer id and impl-side animation controller.
    pub fn CreateOrReuse(
        scrollbar: Arc<Scrollbar>,
        existing: Option<LayerBorrow>,
        c: &mut LayerContext<'_>,
    ) -> LayerRef {
        if let Some(existing) = existing {
            if existing.WithSourceRef(c, |object, _| {
                object.ReusePaintedScrollbarSnapshot(scrollbar.clone())
            }) {
                return existing.ToSourceRef(c);
            }
        }
        LayerRef::FromObject(Self::new(scrollbar, c))
    }

    fn new(scrollbar: Arc<Scrollbar>, c: &mut LayerContext<'_>) -> Self {
        let thumb = scrollbar.ThumbRect();
        let thumb_thickness = if scrollbar.Orientation()
            == crate::cc::input::scrollbar::ScrollbarOrientation::kHorizontal
        {
            thumb.height()
        } else {
            thumb.width()
        };
        Self {
            base_: ScrollbarLayerBase::new(
                scrollbar.Orientation(),
                scrollbar.IsLeftSideVerticalScrollbar(),
                c.Services(),
            ),
            uses_solid_color_thumb_: scrollbar.UsesSolidColorThumb(),
            state_: RwLock::new(PaintedState {
                internal_contents_scale: 1.0,
                internal_content_bounds: Size::default(),
                thumb_resource: UIResourceId::default(),
                track_and_buttons_resource: UIResourceId::default(),
                track_and_buttons_pixel_size: Size::default(),
                thumb_color: None,
                painted_opacity: scrollbar.Opacity(),
                minimum_thumb_length: scrollbar.MinimumThumbLength(),
                thumb_thickness,
                track_rect: scrollbar.TrackRect(),
                is_overlay: scrollbar.IsOverlay(),
            }),
            scrollbar_: RwLock::new(scrollbar),
        }
    }

    pub fn scrollbar_base(&self) -> &ScrollbarLayerBase {
        &self.base_
    }

    fn UpdatePainted(&self, c: &mut LayerContext<'_>) -> bool {
        let mut updated = self.base_.base().Update(c);
        let Some(host_id) = self.base_.base().host_id() else {
            return updated;
        };
        let scrollbar = self
            .scrollbar_
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let scale = c.Host(host_id).device_scale_factor().max(1.0);
        let thumb = scrollbar.ThumbRect();
        let logical = Size::new(thumb.width().max(0), thumb.height().max(0));
        let pixel = Size::new(
            (logical.width() as f32 * scale).ceil() as i32,
            (logical.height() as f32 * scale).ceil() as i32,
        );
        let mut state = self.state_.write().unwrap_or_else(|e| e.into_inner());
        // UpdateInternalContentScale (painted_scrollbar_layer.cc:190-206).
        if state.internal_contents_scale != scale {
            state.internal_contents_scale = scale;
            updated = true;
        }
        let repaint = state.thumb_resource == UIResourceId::default()
            || state.internal_content_bounds != pixel
            || scrollbar.ThumbNeedsRepaint();
        if self.uses_solid_color_thumb_ {
            // Source: painted_scrollbar_layer.cc:279-296 UpdateThumbIfNeeded:
            // a solid-color thumb sends the thumb color to the impl layer
            // instead of rasterizing a thumb bitmap, and clears
            // ThumbNeedsRepaint whether or not the color changed.
            if scrollbar.ThumbNeedsRepaint() || state.thumb_color.is_none() {
                let color = scrollbar.ThumbColor();
                if state.thumb_color != Some(color) {
                    state.thumb_color = Some(color);
                    updated = true;
                }
                let mut painted: Scrollbar = (*scrollbar).clone();
                painted.ClearThumbNeedsRepaint();
                *self
                    .scrollbar_
                    .write()
                    .unwrap_or_else(|e| e.into_inner()) = Arc::new(painted);
            }
        } else if repaint && !pixel.IsEmpty() {
            // Source: painted_scrollbar_layer.cc:278-320 UpdateThumbIfNeeded/RasterizeScrollbarPart
            // paint the thumb through the layer's live cc::Scrollbar, whose
            // PaintThumb clears ThumbNeedsRepaint (Blink
            // scrollbar_layer_delegate.cc:205-216 PaintThumb). The resident snapshot
            // is that adapter here: keep the painted (cleared) value, so an
            // unchanged scrollbar does not re-raster its thumb and replace
            // its UI resource on every later main frame. A new snapshot from
            // a full update (ReusePaintedScrollbarSnapshot) or an animation
            // (UpdatePaintedScrollbarAnimation) carries its own flag again.
            let mut painted: Scrollbar = (*scrollbar).clone();
            let bitmap = RasterizeScrollbarThumb(&mut painted, logical, pixel);
            *self
                .scrollbar_
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Arc::new(painted);
            if state.thumb_resource != UIResourceId::default() {
                c.HostMut(host_id).DeleteUIResource(state.thumb_resource);
            }
            state.thumb_resource = c.HostMut(host_id).CreateUIResource(bitmap);
            state.internal_content_bounds = pixel;
            updated = true;
        }
        // Source: painted_scrollbar_layer.cc:221-277: the track-and-buttons
        // part covers the layer's bounds scaled by the internal contents
        // scale; it is rasterized when missing, resized or invalidated
        // (Scrollbar::TrackAndButtonsNeedRepaint), and dropped with empty
        // bounds.
        let layer_size: Size = *self.base_.base().bounds(c);
        let track_pixel = Size::new(
            (layer_size.width().max(0) as f32 * scale).ceil() as i32,
            (layer_size.height().max(0) as f32 * scale).ceil() as i32,
        );
        if track_pixel.IsEmpty() {
            if state.track_and_buttons_resource != UIResourceId::default() {
                c.HostMut(host_id).DeleteUIResource(state.track_and_buttons_resource);
                state.track_and_buttons_resource = UIResourceId::default();
                state.track_and_buttons_pixel_size = Size::default();
                updated = true;
            }
        } else {
            let current = self
                .scrollbar_
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if state.track_and_buttons_resource == UIResourceId::default()
                || state.track_and_buttons_pixel_size != track_pixel
                || current.TrackAndButtonsNeedRepaint()
            {
                let mut painted: Scrollbar = (*current).clone();
                let bitmap =
                    RasterizeScrollbarTrackAndButtons(&mut painted, layer_size, track_pixel);
                *self
                    .scrollbar_
                    .write()
                    .unwrap_or_else(|e| e.into_inner()) = Arc::new(painted);
                if state.track_and_buttons_resource != UIResourceId::default() {
                    c.HostMut(host_id).DeleteUIResource(state.track_and_buttons_resource);
                }
                state.track_and_buttons_resource = c.HostMut(host_id).CreateUIResource(bitmap);
                state.track_and_buttons_pixel_size = track_pixel;
                updated = true;
            }
        }
        let thumb_thickness = if scrollbar.Orientation()
            == crate::cc::input::scrollbar::ScrollbarOrientation::kHorizontal
        {
            thumb.height()
        } else {
            thumb.width()
        };
        let track_rect = scrollbar.TrackRect();
        let minimum_thumb_length = scrollbar.MinimumThumbLength();
        if state.thumb_thickness != thumb_thickness {
            state.thumb_thickness = thumb_thickness;
            updated = true;
        }
        if state.track_rect != track_rect {
            state.track_rect = track_rect;
            updated = true;
        }
        if state.minimum_thumb_length != minimum_thumb_length {
            state.minimum_thumb_length = minimum_thumb_length;
            updated = true;
        }
        let opacity = scrollbar.Opacity();
        if state.painted_opacity != opacity {
            state.painted_opacity = opacity;
            updated = true;
        }
        if updated {
            self.base_
                .base()
                .SetNeedsPushProperties(Layer::kChangedGeneralProperty, c);
        }
        updated
    }
}

impl LayerObject for PaintedScrollbarLayer {
    fn base(&self) -> &Layer {
        self.base_.base()
    }
    fn ReusePaintedScrollbarSnapshot(&self, scrollbar: Arc<Scrollbar>) -> bool {
        let current = self
            .scrollbar_
            .read()
            .unwrap_or_else(|e| e.into_inner());
        // These are constructor-time invariants in Chromium's
        // PaintedScrollbarLayer::UpdateGeometry. A changed invariant requires
        // a new most-derived layer; ordinary geometry/paint changes reuse it.
        if current.Orientation() != scrollbar.Orientation()
            || current.IsLeftSideVerticalScrollbar()
                != scrollbar.IsLeftSideVerticalScrollbar()
            || current.IsOverlay() != scrollbar.IsOverlay()
            || current.SupportsDragSnapBack() != scrollbar.SupportsDragSnapBack()
            || current.UsesSolidColorThumb() != scrollbar.UsesSolidColorThumb()
        {
            return false;
        }
        let scrollbar = current.ReplacingSnapshot(scrollbar);
        drop(current);
        *self
            .scrollbar_
            .write()
            .unwrap_or_else(|e| e.into_inner()) = scrollbar;
        true
    }
    fn UpdatePaintedScrollbarAnimation(
        &self,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    ) -> bool {
        let current = self
            .scrollbar_
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // Rechrom crosses Paint's package boundary with an immutable
        // scrollbar snapshot instead of Blink's live WebScrollbar adapter; a
        // platform scrollbar animation replaces only the animated fields.
        let updated =
            Arc::new(current.WithPaintedAnimation(opacity, thumb_width, needs_repaint));
        *self
            .scrollbar_
            .write()
            .unwrap_or_else(|e| e.into_inner()) = updated;
        true
    }
    fn AsScrollbarLayer(&self) -> Option<&dyn ScrollbarLayerObject> {
        Some(self)
    }
    fn IsScrollbarLayerForTesting(&self) -> bool {
        true
    }
    fn Update(&self, c: &mut LayerContext<'_>) -> bool {
        self.UpdatePainted(c)
    }
    fn DerivedLayer(&self) -> super::layer::DerivedLayerRef<'_> {
        super::layer::DerivedLayerRef::PaintedScrollbar(self)
    }
    fn SetLayerTreeHost(
        &self,
        allocation: &LayerBorrow,
        host: Option<MainLayerHostId>,
        c: &mut LayerContext<'_>,
    ) {
        // cc/layers/painted_scrollbar_layer.cc:123-132. Detaching drops
        // both ScopedUIResources. Neither bitmap may be recreated by the
        // previous host after this scrollbar has gone away.
        if let Some(old) = self.base().host_id().filter(|id| Some(*id) != host) {
            c.Host(old).WaitForProtectedSequenceCompletion();
            let mut state = self.state_.write().unwrap_or_else(|e| e.into_inner());
            for id in [
                std::mem::take(&mut state.thumb_resource),
                std::mem::take(&mut state.track_and_buttons_resource),
            ] {
                if id != UIResourceId::default() {
                    c.HostMut(old).DeleteUIResource(id);
                }
            }
        }
        LayerObject::SetLayerTreeHost(self.base(), allocation, host, c);
    }
}
impl PaintedScrollbarLayer {
    // Source: cc/layers/painted_scrollbar_layer.cc:20-25 CreateLayerImpl.
    pub fn CreateLayerImpl<L>(
        &self,
        tree: &mut dyn crate::layer_impl_factory::LayerImplFactory<L>,
    ) -> Box<L> {
        tree.CreatePaintedScrollbarLayer(
            self.base().id(),
            self.base_.orientation(),
            self.base_.is_left_side_vertical_scrollbar(),
        )
    }
    // Source: cc/layers/painted_scrollbar_layer.cc:62-121 PushDirtyPropertiesTo.
    pub fn PushDirtyPropertiesTo<T: PaintedScrollbarLayerImplTarget>(
        &self,
        target: &mut T,
        dirty: u8,
        commit: &mut CommitState,
        c: &mut LayerContext<'_>,
        tree: &mut T::ImplContext<'_>,
    ) {
        self.base_
            .PushDirtyPropertiesTo(target, dirty, commit, c, tree);
        if dirty & Layer::kChangedGeneralProperty == 0 {
            return;
        }
        let state = *self.state_.read().unwrap_or_else(|e| e.into_inner());
        target.painted_SetInternalContentsScaleAndBounds(
            state.internal_contents_scale,
            state.internal_content_bounds,
        );
        target.painted_SetTrackAndButtonsUIResourceId(state.track_and_buttons_resource);
        target.painted_SetThumbUIResourceId(state.thumb_resource);
        target.painted_SetScrollbarPaintedOpacity(state.painted_opacity);
        if let Some(color) = state.thumb_color {
            target.painted_SetThumbColor(color);
        }
        target.painted_SetTrackRect(state.track_rect);
        target.painted_SetMinimumThumbLength(state.minimum_thumb_length);
        target.painted_SetThumbThickness(state.thumb_thickness);
        target.painted_set_is_overlay_scrollbar(state.is_overlay);
    }
}

impl ScrollbarLayerObject for PaintedScrollbarLayer {
    fn scrollbar_base(&self) -> &ScrollbarLayerBase {
        &self.base_
    }
    fn GetScrollbarLayerType(&self) -> ScrollbarLayerType {
        ScrollbarLayerType::kPainted
    }
}
