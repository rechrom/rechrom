//! The Page's VisualViewport (third_party/blink/renderer/core/frame/
//! visual_viewport.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) and
//! WebViewImpl's page zoom state. Geometry and zoom policy stay in Layout
//! and Interaction (`WebViewZoom`); cc keeps the page-scale animation,
//! delta and BeginFrame owners. The compositor's page-scale and inner
//! viewport deltas reach it through the widget
//! (WebViewImpl::ApplyViewportChanges).
use super::*;
use interaction::embedder::timing::{ViewportFacts, WebViewZoom};

/// Blink's VisualViewport with WebViewImpl's zoom (scale, limits, visual
/// offset, double-tap and page-scale animation state).
pub(super) struct VisualViewport {
    pub(super) zoom: RefCell<WebViewZoom>,
    /// The visual viewport's paint-property identity
    /// (VisualViewport::UniqueId).
    pub(super) identity: u64,
    // ScriptedAnimationController coalesces each event type per frame.
    resize_pending: Cell<bool>,
    scroll_pending: Cell<bool>,
}

impl VisualViewport {
    pub(super) fn new() -> Self {
        Self {
            zoom: Default::default(),
            identity: foundation::NewUniqueObjectId(),
            resize_pending: Cell::new(false),
            scroll_pending: Cell::new(false),
        }
    }

    /// WebViewImpl::ApplyViewportChanges (web_view_impl.cc): the page scale
    /// delta and the inner viewport scroll of a commit
    /// (VisualViewport::SetScaleAndLocation).
    pub(super) fn ApplyCompositorChanges(&self, page_scale_delta: f32, inner_scroll_delta: gfx::Vector2dF) {
        let mut zoom = self.zoom.borrow_mut();
        let old_scale = zoom.Scale();
        let old_offset = zoom.VisualOffset();
        zoom.ApplyScaleDelta(page_scale_delta);
        zoom.ApplyVisualOffsetDelta(inner_scroll_delta);
        if zoom.Scale() != old_scale {
            self.resize_pending.set(true);
        }
        if zoom.VisualOffset() != old_offset {
            self.scroll_pending.set(true);
        }
    }

    pub(super) fn DispatchEvents(&self, window: &LocalDOMWindow) {
        let resize = self.resize_pending.take();
        let scroll = self.scroll_pending.take();
        if resize || scroll {
            window.DispatchVisualViewportEvents(resize, scroll);
        }
    }

    /// WebViewImpl::DidCompletePageScaleAnimation.
    pub(super) fn DidCompletePageScaleAnimation(&self) {
        self.zoom.borrow_mut().DidCompletePageScaleAnimation();
    }
}

impl Page {
    // Use the focused box, independently of caret blinking, selection and
    // whether the first paint for this editor has been published.
    fn FocusedEditableBounds(&self) -> Option<gfx::RectF> {
        let node = self.TextInputState()?.node_id;
        let _lease = self.LeaseLayoutDocument();
        let layout = self.GetLayoutEngine();
        let query = layout.Query();
        let bounds = query.Output()?.Node(node)?.HTMLBoundingClientRectNoLifecycleUpdate(1.);
        (!bounds.IsEmpty()).then_some(bounds)
    }

    /// RenderWidgetHostViewAndroid::GetVisibleViewportSizeDevicePx and
    /// WebViewImpl::ResizeVisualViewport. Keep the frame, layout and surface
    /// sizes stable. Only the inner viewport can pan over the obscured area.
    pub(super) fn SetViewportInsets(&self, top: u32, bottom: u32) {
        let page = &self.state;
        let top = top.min(i32::MAX as u32) as i32;
        let bottom = bottom.min(i32::MAX as u32) as i32;
        if page.widget.layer_tree.viewport_insets.replace((top, bottom)) == (top, bottom) {
            return;
        }
        let frame = page.WidgetViewportSize();
        let visible = page.VisibleViewportSize();
        let editor = if bottom > 0 { self.FocusedEditableBounds() } else { None };
        let mut zoom = page.visual_viewport.zoom.borrow_mut();
        let offset = zoom.VisualOffset().y();
        let height = visible.height() as f32 / zoom.Scale();
        let max_y = (frame.height() as f32 - height).max(0.);
        // WebViewImpl::ComputeScaleAndScrollForEditableElementRects:
        // leave a visible field alone, otherwise center it within the range.
        let y = match editor {
            Some(rect) if rect.y() < offset || rect.bottom() > offset + height => {
                rect.y() - (height - rect.height()).max(0.) / 2.
            }
            _ => offset,
        }.clamp(0., max_y);
        page.visual_viewport.resize_pending.set(true);
        if y != offset {
            zoom.ApplyVisualOffsetDelta(gfx::Vector2dF::new(0., y - offset));
            page.visual_viewport.scroll_pending.set(true);
        }
        drop(zoom);
        page.visual_viewport.UpdatePaintPropertyNodesIfNeeded(page.MainFrame());
        page.ScheduleFrame();
    }
}


// VisualViewport reads its main frame (VisualViewport::MainFrame, the
// Page's main LocalFrame) for the layout viewport and LocalFrameView size.
impl VisualViewport {
    /// The visual viewport's geometry over the main frame's LayoutView and
    /// LocalFrameView size.
    pub(super) fn ViewportFacts(&self, main_frame: &local_frame::LocalFrame) -> Option<ViewportFacts> {
        let page = main_frame.Page()?;
        let main = main_frame.CurrentDocument()?;
        let layout = main.layout.borrow();
        let native = {
            let _document_lease = super::LeaseLayoutDocument(&main.document);
            layout.Query().PageScaleGeometry()?
        };
        // LocalFrameView::Size of the main frame.
        main_frame.View().layout_viewport.get()?;
        let frame_view_size = page.WidgetViewportSize();
        Some(ViewportFacts {
            size: page.VisibleViewportSize(),
            document_size: native.document_size,
            // VisualViewport::ContentsSize is the frame view, not the document.
            layout_viewport_size: frame_view_size,
            layout_scroll_offset: native.layout_scroll_offset,
            visual_scroll_offset: self.zoom.borrow().VisualOffset(),
            minimum_layout_scroll_offset: native.minimum_scroll_offset,
            maximum_layout_scroll_offset: native.maximum_scroll_offset,
        })
    }
    /// Source: core/frame/visual_viewport.cc
    /// VisualViewport::UpdatePaintPropertyNodesIfNeeded. The visual
    /// viewport's paint properties depend only on its own size, scale and
    /// offset and on LocalFrameView::Size() (VisualViewport::ContentsSize);
    /// none of them reads the layout viewport's scroll geometry, so this does
    /// not query the LayoutView's PaintLayerScrollableArea.
    pub(super) fn UpdatePaintPropertyNodesIfNeeded(&self, main_frame: &local_frame::LocalFrame) {
        let Some(page) = main_frame.Page() else {
            return;
        };
        if main_frame.View().layout_viewport.get().is_none() {
            return;
        }
        // The scroll node's container is the visible size and its contents
        // are the entire frame view (visual_viewport.cc:249-252,951-959).
        let size = page.WidgetViewportSize();
        let zoom = self.zoom.borrow();
        let facts = ViewportFacts {
            size: page.VisibleViewportSize(),
            document_size: size,
            layout_scroll_offset: Default::default(),
            visual_scroll_offset: zoom.VisualOffset(),
            layout_viewport_size: size,
            minimum_layout_scroll_offset: Default::default(),
            maximum_layout_scroll_offset: Default::default(),
        };
        // Every caller either runs PrePaint next (the lifecycle and the
        // synchronous pointer-geometry update) or schedules the visual update
        // itself (page scale and compositor scale deltas set Page `dirty`),
        // as VisualViewport::SetScaleAndLocation does through
        // MainFrameScrollOffsetChanged/ScheduleAnimation; the PrePaint
        // consumes the property dirty bits Paint marks here.
        let _consumed_by_pre_paint = page.ApplyPaintMutation(paint::PaintMutation::VisualViewportChanged(
            paint::mutation::PaintVisualViewportState {
                unique_id: self.identity,
                main_frame_clips_content: page.settings.main_frame_clips_content.get(),
                origin_y: page.widget.layer_tree.viewport_insets.get().0,
                scale: zoom.Scale(),
                offset: facts.visual_scroll_offset,
                size: facts.size,
                contents_size: facts.layout_viewport_size,
                maximum_scroll_offset: zoom.MaximumScrollOffset(&facts),
            },
        ));
    }
}
impl super::input::WidgetInputHandler<'_, '_> {
    /// WebViewImpl::AnimateDoubleTapZoom for a double tap at the gesture's
    /// position.
    pub(super) fn HandleDoubleTapZoom(
        &mut self,
        event: &interaction::input_events::WebGestureEvent,
    ) -> io::Result<()> {
        if !self.lifecycle.state.visual_viewport.zoom.borrow().DoubleTapEnabled() {
            return Ok(());
        }
        let position = event.PositionInRootFrame();
        let top = self.lifecycle.state.widget.layer_tree.viewport_insets.get().0;
        let point = self.lifecycle.state
            .visual_viewport
            .zoom
            .borrow()
            .ViewportToRootFrame(gfx::PointF::new(position.x(), position.y() - top as f32));
        let point = gfx::Point::new(point.x().floor() as i32, point.y().floor() as i32);
        let bounds = self.BlockBoundsAt(Offset {
            x: point.x() as f64,
            y: point.y() as f64,
        })?;
        let facts = self.lifecycle.state
            .visual_viewport
            .ViewportFacts(self.lifecycle.state.MainFrame())
            .ok_or_else(|| io::Error::other("double tap zoom requires viewport geometry"))?;
        let animation = self.lifecycle.state
            .visual_viewport
            .zoom
            .borrow_mut()
            .AnimateDoubleTapZoom(point, bounds, facts);
        // WebViewImpl::AnimateDoubleTapZoom -> WebFrameWidgetImpl::
        // StartPageScaleAnimation (web_frame_widget_impl.cc:1738-1744):
        // LayerTreeHost stores it for the next commit
        // (cc/trees/layer_tree_host.cc:1627-1636).
        if let Some(animation) = animation {
            self.RouteMainCompositorMutation(
                layerize::mutation::LayerizeMutation::StartPageScaleAnimation {
                    target_offset: compositor_tree::geometry::Point::new(
                        animation.target_position.x(),
                        animation.target_position.y(),
                    ),
                    use_anchor: animation.use_anchor,
                    scale: animation.scale,
                    duration: CompositorTimeDelta::Milliseconds(animation.duration_milliseconds),
                },
            )?;
        }
        Ok(())
    }
}
