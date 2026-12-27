// LayerTreeHostImpl: the cc::CompositorDelegateForInput implementation
// (cc/input/compositor_input_interfaces.h:125-208; LayerTreeHostImpl derives
// from it in cc/trees/layer_tree_host_impl.h). Each method is the
// LayerTreeHostImpl member of the same name on the per-call borrow split.
    use super::HostImplInputFacade;
    use compositor_input::{
        browser_controls_state::BrowserControlsState,
        compositor_commit_data::CompositorCommitData,
        compositor_input_interfaces::{CompositorDelegateForInput, InputScrollbarHost, Transform},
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

    impl CompositorDelegateForInput for HostImplInputFacade<'_> {
    // ---- compositor_input_interfaces.h:131-201 ----------------------------
    // BindToInputHandler (h:131-132) is LayerTreeHostImpl::BindToInputHandler,
    // called by its owner with the Box InputHandler::CreateUnbound returns.

    // h:134 GetScrollTree(): CurrentlyScrollingNode and the ScrollNode* fields.
    fn ScrollTree_CurrentlyScrollingNode(&mut self) -> Option<InputScrollNodeId> {
        HostImplInputFacade::ScrollTree_CurrentlyScrollingNode(self)
    }
    fn ScrollTree_MutableFindNodeFromElementId(&mut self, id: ElementId)
        -> Option<InputScrollNodeId> {
        HostImplInputFacade::ScrollTree_MutableFindNodeFromElementId(self, id)
    }
    fn ScrollTree_MutableNode(&mut self, id: i32) -> InputScrollNodeId {
        HostImplInputFacade::ScrollTree_MutableNode(self, id)
    }
    fn ScrollTree_HasParent(&mut self, node: &InputScrollNodeId) -> bool {
        HostImplInputFacade::ScrollTree_HasParent(self, node)
    }
    fn ScrollTree_MutableParent(&mut self, node: &InputScrollNodeId) -> InputScrollNodeId {
        HostImplInputFacade::ScrollTree_MutableParent(self, node)
    }
    fn ScrollTree_CanRealizeScrollsOnPendingTree(&mut self, node: &InputScrollNodeId) -> bool {
        HostImplInputFacade::ScrollTree_CanRealizeScrollsOnPendingTree(self, node)
    }
    fn ScrollTree_ShouldRealizeScrollsOnMain(&mut self, node: &InputScrollNodeId) -> bool {
        HostImplInputFacade::ScrollTree_ShouldRealizeScrollsOnMain(self, node)
    }
    fn ScrollTree_current_scroll_offset(&mut self, id: ElementId) -> PointF {
        HostImplInputFacade::ScrollTree_current_scroll_offset(self, id)
    }
    fn ScrollTree_ClampScrollOffsetToLimits(
        &mut self,
        offset: PointF,
        node: &InputScrollNodeId,
    ) -> PointF {
        HostImplInputFacade::ScrollTree_ClampScrollOffsetToLimits(self, offset, node)
    }
    fn ScrollTree_outer_viewport_container_bounds_delta(&mut self) -> Vector2dF {
        HostImplInputFacade::ScrollTree_outer_viewport_container_bounds_delta(self)
    }
    fn ScrollTree_ScreenSpaceTransform(&mut self, id: i32) -> Transform {
        HostImplInputFacade::ScrollTree_ScreenSpaceTransform(self, id)
    }
    // ScrollTree::CollectScrollDeltas (input_handler.cc:1330-1336).
    fn CollectScrollDeltas(
        &mut self,
        data: &mut CompositorCommitData,
        inner: ElementId,
        fractional: bool,
        snapped: BTreeMap<ElementId, TargetSnapAreaElementIds>,
        mutator: Option<&MutatorHost>,
        next_bmf: bool,
    ) {
        HostImplInputFacade::CollectScrollDeltas(self, data, inner, fractional, snapped, mutator, next_bmf)
    }
    // The resident ScrollNode* read and written for one call.
    fn ReadScrollNode<R>(
        &mut self,
        node: &InputScrollNodeId,
        read: impl FnOnce(&ScrollNode) -> R,
    ) -> R {
        HostImplInputFacade::ReadScrollNode(self, node, read)
    }
    fn WriteScrollNode<R>(
        &mut self,
        node: &InputScrollNodeId,
        write: impl FnOnce(&mut ScrollNode) -> R,
    ) -> R {
        HostImplInputFacade::WriteScrollNode(self, node, write)
    }
    // ScrollTree::ScrollBy through LayerTreeHostImpl (input_handler.cc:2083,2110).
    fn ScrollBy(&mut self, node: &InputScrollNodeId, delta: Vector2dF) {
        HostImplInputFacade::ScrollBy(self, node, delta)
    }

    // h:135-201.
    fn ScrollAnimationAbort(&mut self, element_id: ElementId) {
        HostImplInputFacade::ScrollAnimationAbort(self, element_id)
    }
    fn GetBrowserControlsTopOffset(&self) -> f32 {
        HostImplInputFacade::GetBrowserControlsTopOffset(self)
    }
    fn ScrollBegin(&mut self) {
        HostImplInputFacade::ScrollBegin(self)
    }
    fn ScrollEnd(&mut self, delta: &Vector2dF) {
        HostImplInputFacade::ScrollEnd(self, delta)
    }
    fn StartScrollSequence(
        &mut self,
        sequence: FrameSequenceTrackerType,
        thread: SmoothEffectDrivingThread,
    ) {
        HostImplInputFacade::StartScrollSequence(self, sequence, thread)
    }
    fn StopSequence(&mut self, sequence: FrameSequenceTrackerType) {
        HostImplInputFacade::StopSequence(self, sequence)
    }
    fn ScrollbarAnimationMouseLeave(&mut self, id: ElementId) {
        HostImplInputFacade::ScrollbarAnimationMouseLeave(self, id)
    }
    fn ScrollbarAnimationMouseMove(&mut self, id: ElementId, point: PointF) {
        HostImplInputFacade::ScrollbarAnimationMouseMove(self, id, point)
    }
    fn ScrollbarAnimationMouseDown(&mut self, id: ElementId) -> bool {
        HostImplInputFacade::ScrollbarAnimationMouseDown(self, id)
    }
    fn ScrollbarAnimationMouseUp(&mut self, id: ElementId) -> bool {
        HostImplInputFacade::ScrollbarAnimationMouseUp(self, id)
    }
    fn PinchBegin(&mut self) {
        HostImplInputFacade::PinchBegin(self)
    }
    fn PinchEnd(&mut self) {
        HostImplInputFacade::PinchEnd(self)
    }
    fn SetNeedsAnimateInput(&mut self) {
        HostImplInputFacade::SetNeedsAnimateInput(self)
    }
    fn ScrollAnimationCreate(
        &mut self,
        scroll_node: &InputScrollNodeId,
        delta: &Vector2dF,
        delayed_by: TimeDelta,
    ) -> bool {
        HostImplInputFacade::ScrollAnimationCreate(self, scroll_node, delta, delayed_by)
    }
    fn TickScrollAnimations(&mut self) {
        HostImplInputFacade::TickScrollAnimations(self)
    }
    fn CreateLatencyInfoSwapPromiseMonitor(
        &mut self,
        latency: Option<&mut LatencyInfo>,
    ) -> Option<Box<dyn LatencyInfoSwapPromiseMonitor>> {
        HostImplInputFacade::CreateLatencyInfoSwapPromiseMonitor(self, latency)
    }
    fn GetScopedEventMetricsMonitor(
        &mut self,
        done_callback: EventMetricsDoneCallback,
    ) -> Option<Box<dyn EventMetricsScopedMonitor>> {
        HostImplInputFacade::GetScopedEventMetricsMonitor(self, done_callback)
    }
    fn DidScrollForMetrics(&mut self) {
        HostImplInputFacade::DidScrollForMetrics(self)
    }
    fn PredictViewportBoundsDelta(&self, current: f64, distance: Vector2dF) -> f64 {
        HostImplInputFacade::PredictViewportBoundsDelta(self, current, distance)
    }
    fn NotifyInputEvent(&mut self, is_fling: bool) {
        HostImplInputFacade::NotifyInputEvent(self, is_fling)
    }
    fn ElementHasImplOnlyScrollAnimation(&self, id: ElementId) -> bool {
        HostImplInputFacade::ElementHasImplOnlyScrollAnimation(self, id)
    }
    fn UpdateImplAnimationScrollTargetWithDelta(
        &mut self,
        delta: Vector2dF,
        node_id: i32,
        delayed_by: TimeDelta,
        id: ElementId,
    ) -> Option<PointF> {
        HostImplInputFacade::UpdateImplAnimationScrollTargetWithDelta(self, delta, node_id, delayed_by, id)
    }
    fn HasAnimatedScrollbars(&self) -> bool {
        HostImplInputFacade::HasAnimatedScrollbars(self)
    }
    fn SetNeedsCommit(&mut self, reason: BeginMainFrameReason) {
        HostImplInputFacade::SetNeedsCommit(self, reason)
    }
    fn SetDeferBeginMainFrame(&mut self, defer: bool) {
        HostImplInputFacade::SetDeferBeginMainFrame(self, defer)
    }
    fn DidUpdateScrollAnimationCurve(&mut self) {
        HostImplInputFacade::DidUpdateScrollAnimationCurve(self)
    }
    fn DidStartPinchZoom(&mut self) {
        HostImplInputFacade::DidStartPinchZoom(self)
    }
    fn DidUpdatePinchZoom(&mut self) {
        HostImplInputFacade::DidUpdatePinchZoom(self)
    }
    fn DidEndPinchZoom(&mut self) {
        HostImplInputFacade::DidEndPinchZoom(self)
    }
    fn DidStartScroll(&mut self) {
        HostImplInputFacade::DidStartScroll(self)
    }
    fn DidEndScroll(&mut self) {
        HostImplInputFacade::DidEndScroll(self)
    }
    fn DidMouseEnterNonViewportScroller(&mut self, element_id: ElementId) {
        HostImplInputFacade::DidMouseEnterNonViewportScroller(self, element_id)
    }
    fn DidMouseLeave(&mut self) {
        HostImplInputFacade::DidMouseLeave(self)
    }
    fn IsInHighLatencyMode(&self) -> bool {
        HostImplInputFacade::IsInHighLatencyMode(self)
    }
    fn WillScrollContent(&mut self, element_id: ElementId) {
        HostImplInputFacade::WillScrollContent(self, element_id)
    }
    // The InputHandlerView carries the InputHandler state LayerTreeHostImpl's
    // observers read back through InputDelegateForCompositor (h:100-118).
    fn DidScrollContent(
        &mut self,
        view: &InputHandlerView<'_>,
        element_id: ElementId,
        animated: bool,
        scroll_delta: &Vector2dF,
    ) {
        HostImplInputFacade::DidScrollContent(self, view, element_id, animated, scroll_delta)
    }
    fn PageScaleFactor(&self) -> f32 {
        HostImplInputFacade::PageScaleFactor(self)
    }
    fn VisualDeviceViewportSize(&self) -> Size {
        HostImplInputFacade::VisualDeviceViewportSize(self)
    }
    fn GetSettings(&self) -> &LayerTreeSettings {
        HostImplInputFacade::GetSettings(self)
    }
    fn UpdateBrowserControlsState(
        &mut self,
        constraints: BrowserControlsState,
        current: BrowserControlsState,
        animate: bool,
        offset_tag_modifications: Option<&BrowserControlsOffsetTagModifications>,
    ) {
        HostImplInputFacade::UpdateBrowserControlsState(self, constraints, current, animate, offset_tag_modifications)
    }
    fn HasScrollLinkedAnimation(&self, for_scroller: ElementId) -> bool {
        HostImplInputFacade::HasScrollLinkedAnimation(self, for_scroller)
    }

    // ---- GetImplDeprecated().active_tree() (input_handler.cc:1709-1717) ----
    fn ActiveTreeId(&mut self) -> LayerTreeId {
        HostImplInputFacade::ActiveTreeId(self)
    }
    fn ActiveTree_FindFrameElementIdAtPoint(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> ElementId {
        HostImplInputFacade::ActiveTree_FindFrameElementIdAtPoint(self, view, point)
    }
    fn ActiveTree_FindLayerThatIsHitByPointInWheelEventHandlerRegion(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> Option<InputLayerId> {
        HostImplInputFacade::ActiveTree_FindLayerThatIsHitByPointInWheelEventHandlerRegion(self, view, point)
    }
    fn ActiveTree_FindLayerThatIsHitByPointInTouchHandlerRegion(
        &mut self,
        view: &InputHandlerView<'_>,
        rect: RectF,
    ) -> Option<InputLayerId> {
        HostImplInputFacade::ActiveTree_FindLayerThatIsHitByPointInTouchHandlerRegion(self, view, rect)
    }
    fn ActiveTree_FindLayerThatIsHitByPoint(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> Option<InputLayerId> {
        HostImplInputFacade::ActiveTree_FindLayerThatIsHitByPoint(self, view, point)
    }
    fn ActiveTree_FindLayersUpToFirstScrollableOrOpaqueToHitTest(
        &mut self,
        view: &InputHandlerView<'_>,
        point: PointF,
    ) -> Vec<InputLayerId> {
        HostImplInputFacade::ActiveTree_FindLayersUpToFirstScrollableOrOpaqueToHitTest(self, view, point)
    }
    fn ActiveTree_InnerViewportScrollNode(&mut self) -> Option<InputScrollNodeId> {
        HostImplInputFacade::ActiveTree_InnerViewportScrollNode(self)
    }
    fn ActiveTree_OuterViewportScrollNode(&mut self) -> Option<InputScrollNodeId> {
        HostImplInputFacade::ActiveTree_OuterViewportScrollNode(self)
    }
    fn ActiveTree_device_scale_factor(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_device_scale_factor(self)
    }
    fn ActiveTree_painted_device_scale_factor(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_painted_device_scale_factor(self)
    }
    fn ActiveTree_external_page_scale_factor(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_external_page_scale_factor(self)
    }
    fn ActiveTree_min_page_scale_factor(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_min_page_scale_factor(self)
    }
    fn ActiveTree_max_page_scale_factor(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_max_page_scale_factor(self)
    }
    fn ActiveTree_overscroll_behavior(&mut self) -> OverscrollBehavior {
        HostImplInputFacade::ActiveTree_overscroll_behavior(self)
    }
    fn ActiveTree_TotalScrollOffset(&mut self) -> PointF {
        HostImplInputFacade::ActiveTree_TotalScrollOffset(self)
    }
    fn ActiveTree_TotalMaxScrollOffset(&mut self) -> PointF {
        HostImplInputFacade::ActiveTree_TotalMaxScrollOffset(self)
    }
    fn ActiveTree_ScrollableSize(&mut self) -> SizeF {
        HostImplInputFacade::ActiveTree_ScrollableSize(self)
    }
    fn ActiveTree_LayerListIsEmpty(&mut self) -> bool {
        HostImplInputFacade::ActiveTree_LayerListIsEmpty(self)
    }
    fn ActiveTree_current_page_scale_factor(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_current_page_scale_factor(self)
    }
    fn ActiveTree_page_scale_factor_for_scroll(&mut self) -> f32 {
        HostImplInputFacade::ActiveTree_page_scale_factor_for_scroll(self)
    }
    fn ActiveTree_event_listener_properties(
        &mut self,
        class: EventListenerClass,
    ) -> EventListenerProperties {
        HostImplInputFacade::ActiveTree_event_listener_properties(self, class)
    }
    fn ActiveTree_PointHitsMainThreadScrollHitTestRegion(
        &mut self,
        point: PointF,
        layer: &InputLayerId,
    ) -> bool {
        HostImplInputFacade::ActiveTree_PointHitsMainThreadScrollHitTestRegion(self, point, layer)
    }
    fn ActiveTree_PointHitsNonCompositedScroll(
        &mut self,
        point: PointF,
        layer: &InputLayerId,
    ) -> ElementId {
        HostImplInputFacade::ActiveTree_PointHitsNonCompositedScroll(self, point, layer)
    }
    // ActiveTree().SetCurrentlyScrollingNode / ClearCurrentlyScrollingNode.
    fn SetCurrentlyScrollingNode(&mut self, node: InputScrollNodeId) {
        HostImplInputFacade::SetCurrentlyScrollingNode(self, node)
    }
    fn ClearCurrentlyScrollingNode(&mut self) {
        HostImplInputFacade::ClearCurrentlyScrollingNode(self)
    }
    // The LayerImpl* the active-tree hit tests return.
    fn LayerGetAllowedTouchAction(&mut self, layer: &InputLayerId, rect: Rect) -> TouchAction {
        HostImplInputFacade::LayerGetAllowedTouchAction(self, layer, rect)
    }
    fn LayerScrollTreeIndex(&mut self, layer: &InputLayerId) -> i32 {
        HostImplInputFacade::LayerScrollTreeIndex(self, layer)
    }
    fn LayerOpaqueToHitTest(&mut self, layer: &InputLayerId) -> bool {
        HostImplInputFacade::LayerOpaqueToHitTest(self, layer)
    }
    fn LayerIsScrollerOrScrollbar(&mut self, layer: &InputLayerId) -> bool {
        HostImplInputFacade::LayerIsScrollerOrScrollbar(self, layer)
    }
    fn LayerBelongsToActiveTree(&mut self, layer: &InputLayerId) -> bool {
        HostImplInputFacade::LayerBelongsToActiveTree(self, layer)
    }
    fn LayerIsScrollbarLayer(&mut self, layer: &InputLayerId) -> bool {
        HostImplInputFacade::LayerIsScrollbarLayer(self, layer)
    }
    fn LayerScrollbarScrollElementId(&mut self, layer: &InputLayerId) -> ElementId {
        HostImplInputFacade::LayerScrollbarScrollElementId(self, layer)
    }
    fn LayerScreenSpaceTransform(&mut self, layer: &InputLayerId) -> Transform {
        HostImplInputFacade::LayerScreenSpaceTransform(self, layer)
    }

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
    ) -> ViewportScrollResult {
        HostImplInputFacade::ViewportScrollBy(self, view, delta, point, direct, controls, outer, inertial)
    }
    fn ViewportScrollAnimated(
        &mut self,
        view: &InputHandlerView<'_>,
        delta: Vector2dF,
        delayed_by: TimeDelta,
    ) -> ViewportScrollResult {
        HostImplInputFacade::ViewportScrollAnimated(self, view, delta, delayed_by)
    }
    fn ViewportPinchUpdate(&mut self, view: &InputHandlerView<'_>, magnify: f32, anchor: Point) {
        HostImplInputFacade::ViewportPinchUpdate(self, view, magnify, anchor)
    }
    fn ViewportPinchEnd(&mut self, view: &InputHandlerView<'_>, anchor: Point, snap_to_min: bool) {
        HostImplInputFacade::ViewportPinchEnd(self, view, anchor, snap_to_min)
    }
    fn Viewport_ShouldScroll(&mut self, node: &InputScrollNodeId) -> bool {
        HostImplInputFacade::Viewport_ShouldScroll(self, node)
    }
    fn Viewport_CanScroll(
        &mut self,
        view: &InputHandlerView<'_>,
        node: &InputScrollNodeId,
        state: &ScrollState,
    ) -> bool {
        HostImplInputFacade::Viewport_CanScroll(self, view, node, state)
    }
    fn Viewport_TotalScrollOffset(&mut self) -> PointF {
        HostImplInputFacade::Viewport_TotalScrollOffset(self)
    }

    // ---- GetImplDeprecated() for the owned helpers -------------------------
    // ScrollbarController(&GetImplDeprecated()) (input_handler.cc:112).
    fn WithScrollbarHost<R>(
        &mut self,
        view: &InputHandlerView<'_>,
        last_scroll_update_state: Option<&ScrollState>,
        callback: impl FnOnce(&mut InputScrollbarHost<'_>) -> R,
    ) -> R {
        HostImplInputFacade::WithScrollbarHost(self, view, last_scroll_update_state, callback)
    }
    // ScrollElasticityHelper::CreateForLayerTreeHostImpl(&GetImplDeprecated())
    // (input_handler.cc:1063-1079) and the helper's LayerTreeHostImpl calls.
    fn CreateScrollElasticityHelper(&mut self) -> Box<ScrollElasticityHelperImpl> {
        HostImplInputFacade::CreateScrollElasticityHelper(self)
    }
    fn ResetStretchAmounts(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>) {
        HostImplInputFacade::ResetStretchAmounts(self, helper)
    }
    fn ApplyStretchAmountsToPending(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>) {
        HostImplInputFacade::ApplyStretchAmountsToPending(self, helper)
    }
    fn ApplyStretchAmountsToActive(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>) {
        HostImplInputFacade::ApplyStretchAmountsToActive(self, helper)
    }
    fn StretchAmount(&self, helper: &Box<ScrollElasticityHelperImpl>, id: ElementId) -> Vector2dF {
        HostImplInputFacade::StretchAmount(self, helper, id)
    }
    fn ConstrainOverscrollDelta(
        &self,
        helper: &Box<ScrollElasticityHelperImpl>,
        id: ElementId,
        delta: &Vector2dF,
    ) -> Vector2dF {
        HostImplInputFacade::ConstrainOverscrollDelta(self, helper, id, delta)
    }
    fn IsUserOverscrollable(&self, helper: &Box<ScrollElasticityHelperImpl>, id: ElementId)
        -> bool {
        HostImplInputFacade::IsUserOverscrollable(self, helper, id)
    }
    fn SetStretchAmount(
        &mut self,
        helper: &mut Box<ScrollElasticityHelperImpl>,
        id: ElementId,
        amount: &Vector2dF,
    ) {
        HostImplInputFacade::SetStretchAmount(self, helper, id, amount)
    }
    fn ElasticScrollBoundsInWidget(&self, helper: &ScrollElasticityHelperImpl, id: ElementId)
        -> Vector2dF {
        self.ElasticScrollBoundsInWidgetForInput(helper, id)
    }
    fn ElasticScrollOffset(&self, helper: &Box<ScrollElasticityHelperImpl>, id: ElementId)
        -> PointF {
        HostImplInputFacade::ElasticScrollOffset(self, helper, id)
    }
    fn ElasticMaxScrollOffset(
        &self,
        helper: &Box<ScrollElasticityHelperImpl>,
        id: ElementId,
    ) -> PointF {
        HostImplInputFacade::ElasticMaxScrollOffset(self, helper, id)
    }
    fn ElasticScrollBy(
        &mut self,
        helper: &mut Box<ScrollElasticityHelperImpl>,
        id: ElementId,
        delta: &Vector2dF,
    ) {
        HostImplInputFacade::ElasticScrollBy(self, helper, id, delta)
    }
    fn ElasticRequestOneBeginFrame(&mut self, helper: &mut Box<ScrollElasticityHelperImpl>) {
        HostImplInputFacade::ElasticRequestOneBeginFrame(self, helper)
    }

    // ---- base:: / features:: services input_handler.cc calls statically ----
    fn input_handler_id(&self) -> u64 {
        HostImplInputFacade::input_handler_id(self)
    }
    fn Now(&self) -> TimeTicks {
        HostImplInputFacade::Now(self)
    }
    fn feature(&self, feature: InputFeature) -> bool {
        HostImplInputFacade::feature(self, feature)
    }
    fn scroll_event_dispatch_mode(&self) -> String {
        HostImplInputFacade::scroll_event_dispatch_mode(self)
    }
    fn late_scroll_deadline_ratio(&self) -> f64 {
        HostImplInputFacade::late_scroll_deadline_ratio(self)
    }
    fn TrackerType(&self, kind: ScrollTrackingType) -> FrameSequenceTrackerType {
        HostImplInputFacade::TrackerType(self, kind)
    }
    fn DrivingThread(&self, thread: ScrollingThread) -> SmoothEffectDrivingThread {
        HostImplInputFacade::DrivingThread(self, thread)
    }
    // InputHandler::SetNeedsCommit's BeginMainFrameReason::kScroll
    // (input_handler.cc:1705-1707).
    fn ScrollBeginMainFrameReason(&self) -> BeginMainFrameReason {
        HostImplInputFacade::ScrollBeginMainFrameReason(self)
    }
    fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool {
        HostImplInputFacade::ShouldRecordSubsampledMetric(self, probability)
    }
    fn HistogramCounts(&self, name: &str, value: f32) {
        HostImplInputFacade::HistogramCounts(self, name, value)
    }
    fn HistogramTimes(&self, name: &str, value: TimeDelta) {
        HostImplInputFacade::HistogramTimes(self, name, value)
    }
    fn BeginTrace(&self, event: &'static str, fields: &[InputTraceField]) -> InputTraceSpan {
        HostImplInputFacade::BeginTrace(self, event, fields)
    }
    fn InstantTrace(&self, event: &str, fields: &[InputTraceField]) {
        HostImplInputFacade::InstantTrace(self, event, fields)
    }
    }
