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
}

impl VisualViewport {
    pub(super) fn new() -> Self {
        Self {
            zoom: Default::default(),
            identity: foundation::NewUniqueObjectId(),
        }
    }

    /// WebViewImpl::ApplyViewportChanges (web_view_impl.cc): the page scale
    /// delta and the inner viewport scroll of a commit
    /// (VisualViewport::SetScaleAndLocation).
    pub(super) fn ApplyCompositorChanges(&self, page_scale_delta: f32, inner_scroll_delta: gfx::Vector2dF) {
        let mut zoom = self.zoom.borrow_mut();
        zoom.ApplyScaleDelta(page_scale_delta);
        zoom.ApplyVisualOffsetDelta(inner_scroll_delta);
    }

    /// WebViewImpl::DidCompletePageScaleAnimation.
    pub(super) fn DidCompletePageScaleAnimation(&self) {
        self.zoom.borrow_mut().DidCompletePageScaleAnimation();
    }
}

impl PageState {
    /// WebFrameWidgetImpl::ApplyVisualPropertiesSizing (web_frame_widget_impl.cc:
    /// 2105-2162) supplies the widget and visible viewport in Blink coordinates.
    /// The host keeps the main frame's layout size in CSS pixels. Apply layout
    /// zoom once, before rounding, just as for the widget's paint geometry.
    pub(super) fn WidgetViewportSize(&self) -> gfx::Size {
        let size = self.MainFrame().View().layout_size.get();
        let zoom = self.FrameEnvironment().layout_zoom_factor;
        gfx::Size::new(
            (size.width * zoom).round() as i32,
            (size.height * zoom).round() as i32,
        )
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
            size: frame_view_size,
            document_size: native.document_size,
            // Source: VisualViewport::ContentsSize() returns
            // LocalFrameView::Size(), not LayoutViewport's visible content
            // rect.  This Page currently has one host frame viewport, so the
            // same retained constraint supplies both values.  Feeding the
            // root scroll area's geometry here gives the inner viewport the
            // document's scroll range at scale 1 and lets cc move pixels
            // without advancing Window.scrollY.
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
        // visual_viewport.cc:249-252,951-959. Both scroll node rects use
        // the full frame view here. GeometryMapper::VisibilityLimit clips
        // layers in this transform space to the scroll contents.
        let size = page.WidgetViewportSize();
        let zoom = self.zoom.borrow();
        let facts = ViewportFacts {
            size,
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
                scale: zoom.Scale(),
                offset: facts.visual_scroll_offset,
                size: facts.size,
                contents_size: facts.layout_viewport_size,
                maximum_scroll_offset: zoom.MaximumScrollOffset(&facts),
            },
        ));
    }
}
impl Page {
    /// WebViewImpl::AnimateDoubleTapZoom for a double tap at the gesture's
    /// position.
    pub(super) fn HandleDoubleTapZoom(
        &mut self,
        event: &interaction::input_events::WebGestureEvent,
    ) -> io::Result<()> {
        if !self.state.visual_viewport.zoom.borrow().DoubleTapEnabled() {
            return Ok(());
        }
        let point = self
            .state
            .visual_viewport
            .zoom
            .borrow()
            .ViewportToRootFrame(event.PositionInRootFrame());
        let point = gfx::Point::new(point.x().floor() as i32, point.y().floor() as i32);
        let bounds = self.BlockBoundsAt(Offset {
            x: point.x() as f64,
            y: point.y() as f64,
        })?;
        let facts = self
            .state
            .visual_viewport
            .ViewportFacts(self.state.MainFrame())
            .ok_or_else(|| io::Error::other("double tap zoom requires viewport geometry"))?;
        let animation = self
            .state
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
