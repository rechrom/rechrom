// Source: cc/input/compositor_input_interfaces.h:125-208
// (cc::CompositorDelegateForInput). Copyright 2020 The Chromium Authors.
//
// InputHandler (cc/input/input_handler.cc) talks to LayerTreeHostImpl only
// through this interface; LayerTreeHostImpl is its one implementation
// (compositor_trees: the HostImplInputFacade borrow split of
// LayerTreeHostImpl). The reverse direction is the optional bound
// IInputDelegateForCompositor (compositor_input_interfaces.h:47-123).
//
// Rust adaptations, kept one-to-one with the source call sites:
// - The source's const/virtual split maps to `&self` / `&mut self` as the
//   borrow split needs; generic methods (ReadScrollNode, WriteScrollNode,
//   WithScrollbarHost) make the trait static-dispatch only, so InputHandler
//   takes `D: CompositorDelegateForInput` on its scroll paths (the source
//   pays a virtual call there).
// - `GetScrollTree()` returns a ScrollTree& whose ScrollNode* the source
//   keeps across calls; here the node is the stable `InputScrollNodeId` and
//   each field read or write resolves it for that call only.
// - GetImplDeprecated() (compositor_input_interfaces.h:203-207), the source's
//   escape hatch, is used by InputHandler for ActiveTree() and GetViewport()
//   (input_handler.cc:1701-1717). The ActiveTree_*, Viewport_* and Layer*
//   methods below are exactly those LayerTreeImpl, Viewport and LayerImpl
//   calls, named for the object the source reaches.
// - Metrics, trace and feature reads (Now, TrackerType, BeginTrace,
//   HistogramCounts, feature, ...) are the base:: / features:: services the
//   source calls statically from input_handler.cc; LayerTreeHostImpl's
//   injected services supply them.

mod input_delegate_for_compositor;
pub use input_delegate_for_compositor::{IInputDelegateForCompositor, IInputHandler};

use crate::{
    browser_controls_state::BrowserControlsState,
    compositor_commit_data::CompositorCommitData,
    event_listener_properties::{EventListenerClass, EventListenerProperties},
    input_handler::{InputHandlerView, InputTraceField},
    input_handler_types::{InputFeature, ScrollTrackingType, ScrollingThread},
    input_types::{ElementId, InputLayerId, InputScrollNodeId},
    metrics::{
        BeginMainFrameReason, EventMetricsDoneCallback, EventMetricsScopedMonitor,
        FrameSequenceTrackerType, InputTraceSpan, LatencyInfo, LatencyInfoSwapPromiseMonitor,
        MutatorHost, SmoothEffectDrivingThread,
    },
    offset_tag::BrowserControlsOffsetTagModifications,
    overscroll_behavior::OverscrollBehavior,
    scroll_elasticity_helper::ScrollElasticityHelperImpl,
    scroll_snap_data::TargetSnapAreaElementIds,
    scroll_state::ScrollState,
    scrollbar_controller_boundary::ScrollbarHost,
    touch_action::TouchAction,
    viewport::ViewportScrollResult,
};
use compositor_tree::{
    geometry::{Point, PointF, Rect, RectF, Size, SizeF, Vector2dF},
    LayerTreeId,
};
use layerize_commit::{layer_tree_settings::LayerTreeSettings, scroll_node::ScrollNode};
use scroll_animation::{TimeDelta, TimeTicks};
use std::collections::BTreeMap;

/// gfx::Transform as LayerTreeHostImpl's trees store it.
pub type Transform = compositor_values::transform::Transform;

/// The ScrollbarController's LayerTreeHostImpl (cc/input/scrollbar_controller.h:
/// `layer_tree_host_impl_`), lent for one InputHandler call.
pub type InputScrollbarHost<'a> = dyn ScrollbarHost + 'a;

// Kept: cc::CompositorDelegateForInput (cc/input/compositor_input_interfaces.h), impl in compositor_trees
pub trait CompositorDelegateForInput {
    // ---- compositor_input_interfaces.h:131-201 ----------------------------
    // BindToInputHandler (h:131-132) is LayerTreeHostImpl::BindToInputHandler,
    // called by its owner with the Box InputHandler::CreateUnbound returns.

    // h:134 GetScrollTree(): CurrentlyScrollingNode and the ScrollNode* fields.
    fn ScrollTree_CurrentlyScrollingNode(&mut self) -> Option<InputScrollNodeId>;
    fn ScrollTree_MutableFindNodeFromElementId(&mut self, id: ElementId)
        -> Option<InputScrollNodeId>;
    fn ScrollTree_MutableNode(&mut self, id: i32) -> InputScrollNodeId;
    fn ScrollTree_HasParent(&mut self, node: &InputScrollNodeId) -> bool;
    fn ScrollTree_MutableParent(&mut self, node: &InputScrollNodeId) -> InputScrollNodeId;
    fn ScrollTree_CanRealizeScrollsOnPendingTree(&mut self, node: &InputScrollNodeId) -> bool;
    fn ScrollTree_ShouldRealizeScrollsOnMain(&mut self, node: &InputScrollNodeId) -> bool;
    fn ScrollTree_current_scroll_offset(&mut self, id: ElementId) -> PointF;
    fn ScrollTree_ClampScrollOffsetToLimits(
        &mut self,
        offset: PointF,
        node: &InputScrollNodeId,
    ) -> PointF;
    fn ScrollTree_outer_viewport_container_bounds_delta(&mut self) -> Vector2dF;
    fn ScrollTree_ScreenSpaceTransform(&mut self, id: i32) -> Transform;
    // ScrollTree::CollectScrollDeltas (input_handler.cc:1330-1336).
    fn CollectScrollDeltas(
        &mut self,
        data: &mut CompositorCommitData,
        inner: ElementId,
        fractional: bool,
        snapped: BTreeMap<ElementId, TargetSnapAreaElementIds>,
        mutator: Option<&MutatorHost>,
        next_bmf: bool,
    );
    // The resident ScrollNode* read and written for one call.
    fn ReadScrollNode<R>(
        &mut self,
        node: &InputScrollNodeId,
        read: impl FnOnce(&ScrollNode) -> R,
    ) -> R;
    fn WriteScrollNode<R>(
        &mut self,
        node: &InputScrollNodeId,
        write: impl FnOnce(&mut ScrollNode) -> R,
    ) -> R;
    // ScrollTree::ScrollBy through LayerTreeHostImpl (input_handler.cc:2083,2110).
    fn ScrollBy(&mut self, node: &InputScrollNodeId, delta: Vector2dF);

    // h:135-201.
    fn ScrollAnimationAbort(&mut self, element_id: ElementId);
    fn GetBrowserControlsTopOffset(&self) -> f32;
    fn ScrollBegin(&mut self);
    fn ScrollEnd(&mut self, delta: &Vector2dF);
    fn StartScrollSequence(
        &mut self,
        sequence: FrameSequenceTrackerType,
        thread: SmoothEffectDrivingThread,
    );
    fn StopSequence(&mut self, sequence: FrameSequenceTrackerType);
    fn ScrollbarAnimationMouseLeave(&mut self, id: ElementId);
    fn ScrollbarAnimationMouseMove(&mut self, id: ElementId, point: PointF);
    fn ScrollbarAnimationMouseDown(&mut self, id: ElementId) -> bool;
    fn ScrollbarAnimationMouseUp(&mut self, id: ElementId) -> bool;
    fn PinchBegin(&mut self);
    fn PinchEnd(&mut self);
    fn SetNeedsAnimateInput(&mut self);
    fn ScrollAnimationCreate(
        &mut self,
        scroll_node: &InputScrollNodeId,
        delta: &Vector2dF,
        delayed_by: TimeDelta,
    ) -> bool;
    fn TickScrollAnimations(&mut self);
    fn CreateLatencyInfoSwapPromiseMonitor(
        &mut self,
        latency: Option<&mut LatencyInfo>,
    ) -> Option<Box<dyn LatencyInfoSwapPromiseMonitor>>;
    fn GetScopedEventMetricsMonitor(
        &mut self,
        done_callback: EventMetricsDoneCallback,
    ) -> Option<Box<dyn EventMetricsScopedMonitor>>;
    fn DidScrollForMetrics(&mut self);
    fn PredictViewportBoundsDelta(&self, current: f64, distance: Vector2dF) -> f64;
    fn NotifyInputEvent(&mut self, is_fling: bool);
    fn ElementHasImplOnlyScrollAnimation(&self, id: ElementId) -> bool;
    fn UpdateImplAnimationScrollTargetWithDelta(
        &mut self,
        delta: Vector2dF,
        node_id: i32,
        delayed_by: TimeDelta,
        id: ElementId,
    ) -> Option<PointF>;
    fn HasAnimatedScrollbars(&self) -> bool;
    fn SetNeedsCommit(&mut self, reason: BeginMainFrameReason);
    fn SetDeferBeginMainFrame(&mut self, defer: bool);
    fn DidUpdateScrollAnimationCurve(&mut self);
    fn DidStartPinchZoom(&mut self);
    fn DidUpdatePinchZoom(&mut self);
    fn DidEndPinchZoom(&mut self);
    fn DidStartScroll(&mut self);
    fn DidEndScroll(&mut self);
    fn DidMouseEnterNonViewportScroller(&mut self, element_id: ElementId);
    fn DidMouseLeave(&mut self);
    fn IsInHighLatencyMode(&self) -> bool;
    fn WillScrollContent(&mut self, element_id: ElementId);
    // The InputHandlerView carries the InputHandler state LayerTreeHostImpl's
    // observers read back through InputDelegateForCompositor (h:100-118).
    fn DidScrollContent(
        &mut self,
        view: &InputHandlerView<'_>,
        element_id: ElementId,
        animated: bool,
        scroll_delta: &Vector2dF,
    );
    fn PageScaleFactor(&self) -> f32;
    fn VisualDeviceViewportSize(&self) -> Size;
    fn GetSettings(&self) -> &LayerTreeSettings;
    fn UpdateBrowserControlsState(
        &mut self,
        constraints: BrowserControlsState,
        current: BrowserControlsState,
        animate: bool,
        offset_tag_modifications: Option<&BrowserControlsOffsetTagModifications>,
    );
    fn HasScrollLinkedAnimation(&self, for_scroller: ElementId) -> bool;

    // ---- GetImplDeprecated().active_tree() (input_handler.cc:1709-1717) ----
    fn ActiveTreeId(&mut self) -> LayerTreeId;
    fn ActiveTree_FindFrameElementIdAtPoint(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> ElementId;
    fn ActiveTree_FindLayerThatIsHitByPointInWheelEventHandlerRegion(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> Option<InputLayerId>;
    fn ActiveTree_FindLayerThatIsHitByPointInTouchHandlerRegion(
        &mut self,
        view: &InputHandlerView<'_>,
        rect: RectF,
    ) -> Option<InputLayerId>;
    fn ActiveTree_FindLayerThatIsHitByPoint(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> Option<InputLayerId>;
    fn ActiveTree_FindLayersUpToFirstScrollableOrOpaqueToHitTest(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> Vec<InputLayerId>;
    fn ActiveTree_InnerViewportScrollNode(&mut self) -> Option<InputScrollNodeId>;
    fn ActiveTree_OuterViewportScrollNode(&mut self) -> Option<InputScrollNodeId>;
    fn ActiveTree_device_scale_factor(&mut self) -> f32;
    fn ActiveTree_painted_device_scale_factor(&mut self) -> f32;
    fn ActiveTree_external_page_scale_factor(&mut self) -> f32;
    fn ActiveTree_min_page_scale_factor(&mut self) -> f32;
    fn ActiveTree_max_page_scale_factor(&mut self) -> f32;
    fn ActiveTree_overscroll_behavior(&mut self) -> OverscrollBehavior;
    fn ActiveTree_TotalScrollOffset(&mut self) -> PointF;
    fn ActiveTree_TotalMaxScrollOffset(&mut self) -> PointF;
    fn ActiveTree_ScrollableSize(&mut self) -> SizeF;
    fn ActiveTree_LayerListIsEmpty(&mut self) -> bool;
    fn ActiveTree_current_page_scale_factor(&mut self) -> f32;
    fn ActiveTree_page_scale_factor_for_scroll(&mut self) -> f32;
    fn ActiveTree_event_listener_properties(
        &mut self,
        class: EventListenerClass,
    ) -> EventListenerProperties;
    fn ActiveTree_PointHitsMainThreadScrollHitTestRegion(
        &mut self,
        point: PointF,
        layer: &InputLayerId,
    ) -> bool;
    fn ActiveTree_PointHitsNonCompositedScroll(
        &mut self,
        point: PointF,
        layer: &InputLayerId,
    ) -> ElementId;
    // ActiveTree().SetCurrentlyScrollingNode / ClearCurrentlyScrollingNode.
    fn SetCurrentlyScrollingNode(&mut self, node: InputScrollNodeId);
    fn ClearCurrentlyScrollingNode(&mut self);
    // The LayerImpl* the active-tree hit tests return.
    fn LayerGetAllowedTouchAction(&mut self, layer: &InputLayerId, rect: Rect) -> TouchAction;
    fn LayerScrollTreeIndex(&mut self, layer: &InputLayerId) -> i32;
    fn LayerOpaqueToHitTest(&mut self, layer: &InputLayerId) -> bool;
    fn LayerIsScrollerOrScrollbar(&mut self, layer: &InputLayerId) -> bool;
    fn LayerBelongsToActiveTree(&mut self, layer: &InputLayerId) -> bool;
    fn LayerIsScrollbarLayer(&mut self, layer: &InputLayerId) -> bool;
    fn LayerScrollbarScrollElementId(&mut self, layer: &InputLayerId) -> ElementId;
    fn LayerScreenSpaceTransform(&mut self, layer: &InputLayerId) -> Transform;

    // ---- GetImplDeprecated().viewport() (input_handler.cc:1701-1703) ------
    fn ViewportScrollBy(
        &mut self,
        view: &InputHandlerView<'_>,
        delta: Vector2dF,
        point: Point,
        direct: bool,
        controls: bool,
        outer: bool,
        inertial: bool,
    ) -> ViewportScrollResult;
    fn ViewportScrollAnimated(
        &mut self,
        view: &InputHandlerView<'_>,
        delta: Vector2dF,
        delayed_by: TimeDelta,
    ) -> ViewportScrollResult;
    fn ViewportPinchUpdate(&mut self, view: &InputHandlerView<'_>, magnify: f32, anchor: Point);
    fn ViewportPinchEnd(&mut self, view: &InputHandlerView<'_>, anchor: Point, snap_to_min: bool);
    fn Viewport_ShouldScroll(&mut self, node: &InputScrollNodeId) -> bool;
    fn Viewport_CanScroll(
        &mut self,
        view: &InputHandlerView<'_>,
        node: &InputScrollNodeId,
        state: &ScrollState,
    ) -> bool;
    fn Viewport_TotalScrollOffset(&mut self) -> PointF;

    // ---- GetImplDeprecated() for the owned helpers -------------------------
    // ScrollbarController(&GetImplDeprecated()) (input_handler.cc:112).
    fn WithScrollbarHost<R>(
        &mut self,
        view: &InputHandlerView<'_>,
        last_scroll_update_state: Option<&ScrollState>,
        callback: impl FnOnce(&mut InputScrollbarHost<'_>) -> R,
    ) -> R;
    // ScrollElasticityHelper::CreateForLayerTreeHostImpl(&GetImplDeprecated())
    // (input_handler.cc:1063-1079) and the helper's LayerTreeHostImpl calls.
    fn CreateScrollElasticityHelper(&mut self) -> Box<ScrollElasticityHelperImpl>;
    fn ResetStretchAmounts(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>);
    fn ApplyStretchAmountsToPending(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>);
    fn ApplyStretchAmountsToActive(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>);
    fn StretchAmount(&self, helper: &Box<ScrollElasticityHelperImpl>, id: ElementId) -> Vector2dF;
    fn ConstrainOverscrollDelta(
        &self,
        helper: &Box<ScrollElasticityHelperImpl>,
        id: ElementId,
        delta: &Vector2dF,
    ) -> Vector2dF;
    fn IsUserOverscrollable(&self, helper: &Box<ScrollElasticityHelperImpl>, id: ElementId)
        -> bool;
    fn SetStretchAmount(
        &mut self,
        helper: &mut Box<ScrollElasticityHelperImpl>,
        id: ElementId,
        amount: &Vector2dF,
    );
    fn ElasticScrollBoundsInWidget(&self, helper: &ScrollElasticityHelperImpl, id: ElementId)
        -> Vector2dF;
    fn ElasticScrollOffset(&self, helper: &Box<ScrollElasticityHelperImpl>, id: ElementId)
        -> PointF;
    fn ElasticMaxScrollOffset(
        &self,
        helper: &Box<ScrollElasticityHelperImpl>,
        id: ElementId,
    ) -> PointF;
    fn ElasticScrollBy(
        &mut self,
        helper: &mut Box<ScrollElasticityHelperImpl>,
        id: ElementId,
        delta: &Vector2dF,
    );
    fn ElasticRequestOneBeginFrame(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>);

    // ---- base:: / features:: services input_handler.cc calls statically ----
    fn input_handler_id(&self) -> u64;
    fn Now(&self) -> TimeTicks;
    fn feature(&self, feature: InputFeature) -> bool;
    fn scroll_event_dispatch_mode(&self) -> String;
    fn late_scroll_deadline_ratio(&self) -> f64;
    fn TrackerType(&self, kind: ScrollTrackingType) -> FrameSequenceTrackerType;
    fn DrivingThread(&self, thread: ScrollingThread) -> SmoothEffectDrivingThread;
    // InputHandler::SetNeedsCommit's BeginMainFrameReason::kScroll
    // (input_handler.cc:1705-1707).
    fn ScrollBeginMainFrameReason(&self) -> BeginMainFrameReason;
    fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool;
    fn HistogramCounts(&self, name: &str, value: f32);
    fn HistogramTimes(&self, name: &str, value: TimeDelta);
    fn BeginTrace(&self, event: &'static str, fields: &[InputTraceField]) -> InputTraceSpan;
    fn InstantTrace(&self, event: &str, fields: &[InputTraceField]);
}
