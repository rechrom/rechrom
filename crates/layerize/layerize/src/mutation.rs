//! Layerize's input door: every outside input the Page sends to its main
//! compositor half (`LayerizeEngine::Apply`), and the values of the
//! lifecycle door (`LayerizeEngine::Update`).
//!
//! Each `LayerizeMutation` variant stands for one call Blink's
//! WebFrameWidgetImpl / LayerTreeView, CompositorAnimations or
//! PaintArtifactCompositor makes on the main LayerTreeHost, AnimationHost or
//! PAC (cited per variant, Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//! The engine changes its owners in place; each change requests its own
//! commit through ProxyMain (LayerTreeHost::SetNeedsCommit), so `Apply`
//! reports only the document lifecycle phases the input left dirty.
//!
//! The ProxyMain deferral entry points (SetDeferMainFrameUpdate,
//! Start/StopDeferringCommits, proxy_main.cc:792-878) are ProxyMain's, not
//! LayerTreeHost's state; they stay on `layerize::host::ProxyMain`.
use crate::commit::{
    event_listener_properties::{EventListenerClass, EventListenerProperties},
    geometry::Rect,
    input_types::ElementId,
    main_effects::LocalSurfaceId,
};
use std::sync::Arc;

/// The callback of `LayerizeMutation::QueueImageDecode`.
pub use crate::layerize_engine::ImageDecodeCallback;
/// The callbacks of `LayerizeMutation::RequestPresentationTimeForNextFrame`
/// and `RequestSuccessfulPresentationTimeForNextFrame`.
pub use crate::commit::presentation_time_callback::{
    PresentationCallback, SuccessfulPresentationCallback,
};

/// An outside input of the main compositor half.
pub enum LayerizeMutation<'a> {
    /// LayerTreeHost::SetViewportRectAndScale (cc/trees/layer_tree_host.cc:
    /// 1477-1532), from WebFrameWidgetImpl's VisualProperties with the
    /// parent LocalSurfaceId.
    SetViewportRectAndScale {
        device_viewport_rect: Rect,
        device_scale_factor: f32,
        local_surface_id_from_parent: LocalSurfaceId,
    },
    /// WidgetBase::UpdateVisualProperties
    /// (platform/widget/widget_base.cc:564-566) ->
    /// LayerTreeHost::SetVisualDeviceViewportSize (layer_tree_host.cc:
    /// 1543-1551).
    SetVisualDeviceViewportSize(crate::commit::geometry::Size),
    /// Optional background exposed above the root viewport during elastic scrolling.
    SetTopOverscrollColor(Option<compositor_values::color4f::Color4f>),
    /// WebFrameWidgetImpl::SetPageScaleStateAndLimits
    /// (core/frame/web_frame_widget_impl.cc:5362-5368) ->
    /// LayerTreeHost::SetPageScaleFactorAndLimits (layer_tree_host.cc:
    /// 1592-1625).
    SetPageScaleFactorAndLimits {
        page_scale_factor: f32,
        min_page_scale_factor: f32,
        max_page_scale_factor: f32,
    },
    /// WebFrameWidgetImpl::StartPageScaleAnimation
    /// (web_frame_widget_impl.cc:1738-1744) ->
    /// LayerTreeHost::StartPageScaleAnimation (layer_tree_host.cc:1627-1636).
    StartPageScaleAnimation {
        target_offset: compositor_tree::input_geometry::Point,
        use_anchor: bool,
        scale: f32,
        duration: scroll_animation::TimeDelta,
    },
    /// WebFrameWidgetImpl::SetHaveScrollEventHandlers
    /// (web_frame_widget_impl.cc:2220-2222) ->
    /// LayerTreeHost::SetHaveScrollEventHandlers (layer_tree_host.cc:
    /// 1459-1465).
    SetHaveScrollEventHandlers(bool),
    /// WebFrameWidgetImpl::SetEventListenerProperties
    /// (web_frame_widget_impl.cc:2224-2233) ->
    /// LayerTreeHost::SetEventListenerProperties (layer_tree_host.cc:
    /// 1467-1475).
    SetEventListenerProperties {
        class: EventListenerClass,
        properties: EventListenerProperties,
    },
    /// CompositorAnimations::StartAnimationOnCompositor /
    /// CancelAnimationOnCompositor -> cc::Animation::AddKeyframeModel /
    /// RemoveKeyframeModel on the main AnimationHost, then
    /// MutatorHostClient::SetMutatorsNeedCommit -> LayerTreeHost::
    /// SetNeedsCommit (cc/animation/animation_host.cc:485-518).
    PropertyAnimation(compositor_animation::compositor_mutation::PropertyAnimationMutation),
    /// ScrollAnimatorCompositorCoordinator's CompositorAnimation on the same
    /// main AnimationHost as the document's other keyframe models.
    ScrollAnimation(scroll_animation::compositor_mutation::ScrollAnimationMutation),
    /// PaintArtifactCompositor::DirectlyUpdateTransform /
    /// DirectlyUpdateCompositedOpacityValue (paint_artifact_compositor.cc:
    /// 1458-1469,1479-1495), called by PaintPropertyTreeBuilder for a
    /// composited animation's property change. Reports `paint` when a node
    /// was rejected: the caller runs the full Paint, as Blink does.
    CompositedAnimationProperties(&'a ::paint::artifact::CompositedAnimationPropertyUpdate),
    /// Blink's live WebScrollbar values on PAC's resident
    /// PaintedScrollbarLayer for `element` (scrollbar_display_item.h:93-106,
    /// cc/layers/painted_scrollbar_layer.cc:185-283); the layer asks
    /// LayerTreeHost for a commit. Reports `paint` when the scrollbar has no
    /// resident composited layer: the caller falls back to Blink's ordinary
    /// targeted scrollbar paint invalidation.
    ScrollbarPaint {
        element: ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    },
    /// ScrollingCoordinator::UpdateCompositorScrollOffset
    /// (core/page/scrolling/scrolling_coordinator.cc:103-112) ->
    /// PaintArtifactCompositor::DirectlySetScrollOffset
    /// (paint_artifact_compositor.cc:1520-1533), called by
    /// PaintLayerScrollableArea::UpdateScrollOffset for every offset change
    /// (paint_layer_scrollable_area.cc:478-482): the area's ScrollPosition
    /// becomes the main cc ScrollTree's offset for `element` now, and a
    /// change requests a commit (property_tree_manager.cc:253-266). Reports
    /// nothing: when PAC has no node for `element` yet, the scroll offset
    /// invalidation the caller already reported runs the lifecycle whose
    /// PaintArtifactCompositor update carries the offset
    /// (SetPaintArtifactCompositorNeedsUpdate).
    DirectlySetScrollOffset {
        element: ElementId,
        offset: crate::commit::geometry::PointF,
    },
    /// LayerTreeView / WebFrameWidgetImpl::RequestDecode ->
    /// LayerTreeHost::QueueImageDecode (cc/trees/layer_tree_host.cc:
    /// 2068-2083; Blink's ImageLoader / HTMLImageElement::decode()). The
    /// callback runs on the main thread when ProxyMain learns the result
    /// (LayerTreeHost::NotifyImageDecodeFinished, layer_tree_host.cc:
    /// 579-587), or with `false` at shutdown.
    QueueImageDecode {
        image: crate::commit::paint::DrawImage,
        callback: crate::layerize_engine::ImageDecodeCallback,
        speculative: bool,
    },
    /// LayerTreeView::AddPresentationCallback ->
    /// LayerTreeHost::RequestPresentationTimeForNextFrame
    /// (layer_tree_host.cc:1372-1376): the callback rides the next commit
    /// and runs with the frame's gfx::PresentationFeedback.
    RequestPresentationTimeForNextFrame(
        crate::commit::presentation_time_callback::PresentationCallback,
    ),
    /// LayerTreeView::AddSuccessfulPresentationCallback ->
    /// LayerTreeHost::RequestSuccessfulPresentationTimeForNextFrame
    /// (layer_tree_host.cc:1378-1382), e.g. Blink's EventTiming and
    /// paint-timing presentation callbacks.
    RequestSuccessfulPresentationTimeForNextFrame(
        crate::commit::presentation_time_callback::SuccessfulPresentationCallback,
    ),
}

/// The input of `LayerizeEngine::Update`: Blink's
/// LocalFrameView::PushPaintArtifactToCompositor (local_frame_view.cc:
/// 3253-3348) pushes the committed PaintArtifact of the lifecycle that
/// reached Paint.
pub struct LayerizeUpdateInput<'a> {
    /// The artifact Paint committed; it becomes the resident one.
    pub artifact: &'a Arc<::paint::artifact::PaintArtifact>,
    /// The page's Settings::GetLCDTextPreference, which
    /// PushPaintArtifactToCompositor hands PaintArtifactCompositor::
    /// SetLCDTextPreference before every update (local_frame_view.cc:
    /// 3276-3277).
    pub lcd_text_preference: LcdTextPreference,
}

/// PaintArtifactCompositor's LCDTextPreference
/// (paint_artifact_compositor.h:33-42).
pub use crate::third_party::blink::renderer::platform::graphics::compositing::pending_layer::LcdTextPreference;

/// The output of `LayerizeEngine::Update`.
pub struct LayerizeUpdateResult {
    /// PAC's canvas-child recordings of this source frame, for the
    /// document's drawElementImage canvases (`None` when the frame has none).
    pub canvas_child_records: Option<Arc<canvas::CanvasChildRecordPublication>>,
}
