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
    pub(super) constraints: RefCell<super::page_scale_constraints::PageScaleConstraintsSet>,
    /// The visual viewport's paint-property identity
    /// (VisualViewport::UniqueId).
    pub(super) identity: u64,
    // ScriptedAnimationController coalesces each event type per frame.
    pub(super) resize_pending: Cell<bool>,
    pub(super) scroll_pending: Cell<bool>,
    top_fixed_color: Cell<Option<foundation::Color>>,
}

impl VisualViewport {
    pub(super) fn new() -> Self {
        Self {
            zoom: Default::default(),
            constraints: Default::default(),
            identity: foundation::NewUniqueObjectId(),
            resize_pending: Cell::new(false),
            scroll_pending: Cell::new(false),
            top_fixed_color: Cell::new(None),
        }
    }

    pub(super) fn Resize(&self, size: layout::values::Size) {
        self.constraints.borrow_mut().Resize(size);
    }

    pub(super) fn WidgetSize(&self) -> Option<layout::values::Size> {
        self.constraints.borrow().WidgetSize()
    }

    // WebViewImpl::ResetScrollAndScaleState (web_view_impl.cc:3438-3444)
    // and VisualViewport::Reset (visual_viewport.cc:422-424). A new main
    // document must not inherit the previous document's pan or pinch.
    pub(super) fn Reset(&self) {
        let mut zoom = self.zoom.borrow_mut();
        let settings = zoom.Settings();
        *zoom = WebViewZoom::default();
        let scale = 1.0_f32.clamp(settings.minimum_scale, settings.maximum_scale);
        zoom.SetScaleAndSettings(scale, settings);
        self.resize_pending.set(false);
        self.scroll_pending.set(false);
    }

    // VisualViewport::MainFrameDidChangeSize (visual_viewport.cc:426-440).
    pub(super) fn ClampToBoundaries(&self, visible: gfx::Size, contents: gfx::Size) {
        let mut zoom = self.zoom.borrow_mut();
        let max = zoom.MaximumScrollOffset(visible, contents);
        let offset = zoom.VisualOffset();
        let delta = gfx::Vector2dF::new(
            offset.x().clamp(0., max.x()) - offset.x(),
            offset.y().clamp(0., max.y()) - offset.y(),
        );
        if delta != gfx::Vector2dF::default() {
            zoom.ApplyVisualOffsetDelta(delta);
            self.scroll_pending.set(true);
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
    /// WebKit LocalFrameView::fixedContainerEdges, for a solid top edge.
    /// Reuse Blink's prepared hit test and client geometry in a single view
    /// borrow. Only a changed color crosses the WebViewClient boundary.
    pub(super) fn UpdateTopFixedColor(&self, engine: &dyn interaction::embedder::IInteractionEngine) -> io::Result<()> {
        let page = &self.state;
        if !page.widget.LayerTree().is_some_and(|tree| tree.HasHost()) {
            return Ok(());
        }
        let next = if page.widget.ViewportInsets().top == 0 {
            None
        } else {
            let _trace = browser_tracing::span("lifecycle", "Page.TopFixedColor");
            let Some(frame) = frame_view_host::FrameViewHost::Binding(page.MainFrame()) else { return Ok(()) };
            let result = frame.ReadView(|view| {
                if !view.IsPrePaintClean() {
                    return None;
                }
                let layout = view.LayoutOutput()?;
                if !layout.HasViewportConstrainedObjects() {
                    return Some(None);
                }
                let zoom = view.LayoutZoomFactor();
                let origin = view.page.visual_viewport_offset;
                let width = view.page.widget_viewport_size.width() as f32 / view.PageScaleFactor();
                // PageColorSampler::fixedContainerSampleRectMargin in CSS pixels.
                let point = Offset {
                    x: f64::from((origin.x() + width * 0.5) / zoom),
                    y: f64::from(origin.y() / zoom) + 4.0,
                };
                let hit = engine.Query().VisualNodeAtPoint(view, point).ok()?;
                Some(hit.and_then(|id| {
                    let (node, color) = layout.Node(id)?.ViewportConstrainedBackground()?;
                    // Absolute quads include sticky offsets and fixed containers.
                    let bounds = node.HTMLBoundingClientRectNoLifecycleUpdate(1.);
                    let overlap = bounds.right().min(origin.x() + width) - bounds.x().max(origin.x());
                    (bounds.y() <= origin.y() && bounds.bottom() > origin.y()
                        && overlap >= width * 0.9 && bounds.height() > 10.0 * zoom)
                        .then_some(color)
                }))
            });
            // A busy frame or unavailable layout has no new observation.
            let Ok(Some(color)) = result else { return Ok(()) };
            color
        };
        if page.visual_viewport.top_fixed_color.get() != next {
            let color = next.map(|color| {
                let (red, green, blue) = color.ToSRGB();
                CompositorColor4f { red, green, blue, alpha: 1.0 }
            });
            page.widget.Mutate(
                main_compositor::ViewportMutation::TopOverscrollColor(color),
            )?;
            page.visual_viewport.top_fixed_color.set(next);
            page.view_client.borrow_mut().DidChangeTopFixedColor(next);
        }
        Ok(())
    }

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
    /// WebViewImpl::ResizeVisualViewport. The keyboard can pan the inner
    /// viewport without resizing the layout viewport or output surface.
    pub(super) fn SetViewportInsets(&self, insets: ViewportInsets) {
        let page = &self.state;
        if page.widget.ViewportInsets() == insets {
            return;
        }
        page.widget.SetViewportInsets(insets);
        let frame = page.MainFrameSize();
        let visible = page.VisibleViewportSize();
        let editor = if insets.occluded > 0 { self.FocusedEditableBounds() } else { None };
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
        let layout = main.engines.layout.as_ref()?.layout().borrow();
        let native = {
            let _document_lease = super::LeaseLayoutDocument(&main.engines.document);
            layout.Query().PageScaleGeometry()?
        };
        // LocalFrameView::Size of the main frame.
        main_frame.View().layout_viewport.get()?;
        let frame_view_size = page.MainFrameSize();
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
        let size = page.MainFrameSize();
        let zoom = self.zoom.borrow();
        let visible = page.VisibleViewportSize();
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
                origin_y: page.widget.ViewportInsets().top as i32,
                bottom_inset: page.widget.ViewportInsets().bottom as i32,
                scale: zoom.Scale(),
                offset: zoom.VisualOffset(),
                size: visible,
                contents_size: size,
                maximum_scroll_offset: zoom.MaximumScrollOffset(visible, size),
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
        let top = self.lifecycle.state.widget.ViewportInsets().top;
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
                main_compositor::ViewportMutation::StartPageScaleAnimation {
                    target_offset: compositor_tree::geometry::Point::new(
                        animation.target_position.x(),
                        animation.target_position.y(),
                    ),
                    use_anchor: animation.use_anchor,
                    scale: animation.scale,
                    duration_milliseconds: animation.duration_milliseconds,
                },
            )?;
        }
        Ok(())
    }
}
