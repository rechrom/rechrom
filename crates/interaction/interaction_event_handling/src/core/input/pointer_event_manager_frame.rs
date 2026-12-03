//! PointerEventManager's and TouchEventManager's frame_ for one member call
//! (pointer_event_manager.cc:74-92, touch_event_manager.cc:131-145): the
//! LocalFrame, its Document, LocalFrameView, Page and the frame
//! EventHandler's MouseEventManager member, read through the input's turn
//! and the frame's dispatcher.
//!
//! The EventHandler's PointerEventManager member constructs the translated
//! PointerEventManager (and its touch_event_manager_) over its retained state
//! and one [`FramePointerFrame`]. The Document's Node reads are the frame
//! Document's own; LocalFrameView geometry (hit tests, touch adjustment,
//! effective touch action, scroll offset, zoom), the Page's scale factors
//! and the widget's touch/pan actions are the dispatcher's
//! [`LocalFrameEventDispatch`], [`LocalFrameView`] and [`LocalFramePage`]
//! leaves. Core names no facade type.

use std::rc::Rc;

use foundation::{LayoutUnit, PhysicalOffset, PhysicalSize};
use interaction_event_dispatch::core::dom::events::{
    event::{EventRef, EventTargetRef},
    event_dispatch_result::DispatchEventResult,
    node_event_targets::DomEventTargets,
};
use interaction_event_dispatch::core::events::{
    mouse_event::MouseCoordinateContext,
    pointer_event::PointerEventRef,
    pointer_event_factory::PointerTargetRef,
    ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
};
use interaction_event_dispatch::core::input::boundary_event_dispatcher::{
    BoundaryAncestorChainSnapshotRef, BoundaryEventDOM,
};
use interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult;
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_input::public::common::input::{
    pointer_id::PointerId,
    web_mouse_event::WebMouseEvent,
    web_pointer_event::WebPointerEvent,
    web_pointer_properties::{PointF, PointerType},
};

use super::event_handler::{EventHandlerTurn, HitTestResult as Hit, LocalFrameEventDispatch};
use super::mouse_event_manager::{
    MouseClickDispatchPort, MouseEventManager, MouseEventManagerState, MousePointerTarget,
};
use super::pointer_event_manager::{
    self as pointer, MousePointerEventDispatchPort, PointerAdjustment,
    PointerAdjustmentCandidateType, PointerAdjustmentHitTest, PointerEventDOMPort,
    PointerEventEnvironment, PointerEventTarget, PointerMouseManager, PointerNodeEventContexts,
    PointerPanAction, PointerResizeArea, PointerTouchAction,
};

use super::touch_adjustment::{PointerAdjustmentDOMFacts, TouchAdjustmentCandidateType};
use super::touch_event_manager::TouchEventEnvironment;
use crate::core::frame::local_frame_view::{LocalFramePage, LocalFrameView};

/// The EventHandlerRegistry event handler classes the pointer and touch
/// managers query (event_handler_registry.h EventHandlerClass).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventHandlerClass {
    /// kPointerEvent.
    kPointerEvent,
    /// kPointerRawUpdateEvent.
    kPointerRawUpdateEvent,
    /// Any of the touch classes (kTouchStartOrMoveEvent*, kTouchEndOrCancel*),
    /// as TouchEventManager asks whether the Document has touch handlers.
    kTouchEvent,
}

/// MouseEventManager's dispatch of the frame's mouse, click and
/// compatibility pointer events (mouse_event_manager.cc:197-374,
/// pointer_event_manager.cc:1327-1410).
// TODO(I2): combination alias over MouseClickDispatchPort + MousePointerEventDispatchPort; its only implementor is the facade's event dispatcher. Merge into the one upward dispatch facet.
pub trait MouseFrameDispatch: MouseClickDispatchPort + MousePointerEventDispatchPort {}
impl<T: MouseClickDispatchPort + MousePointerEventDispatchPort + ?Sized> MouseFrameDispatch for T {}

/// Event::GetEventPath()'s NodeEventContexts as PointerEventManager reads
/// them for its removal checks (pointer_event_manager.cc:1090-1096). The
/// path owns the contexts; no node list is copied.
fn EventPathContexts(event: &EventRef) -> Rc<dyn PointerNodeEventContexts> {
    use interaction_event_dispatch::core::dom::events::event_dispatcher::DispatchPathRef;
    struct Contexts(DispatchPathRef);
    impl PointerNodeEventContexts for Contexts {
        fn Len(&self) -> usize {
            self.0.borrow().NodeEventContexts().len()
        }
        fn GetNode(&self, index: usize) -> EventTargetRef {
            self.0.borrow().at(index).NodeTarget()
        }
    }
    Rc::new(Contexts(event.borrow().BaseEvent().GetEventPath()))
}

/// PointerEventManager's frame_ (with touch_event_manager_'s frame and the
/// frame EventHandler's mouse_event_manager_) for one member call.
pub struct FramePointerFrame<'d, 'scope> {
    turn: &'d dyn EventHandlerTurn<'scope>,
    /// The LocalFrame's identity (frame_).
    frame: Rc<()>,
    dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
    /// frame_->GetDocument().
    document: Rc<DomEventTargets>,
    /// frame_->View(); the member is constructed only while it is present.
    view: Rc<dyn LocalFrameView + 'd>,
    /// frame_->GetPage().
    page: Rc<dyn LocalFramePage + 'd>,
    /// The frame EventHandler's MouseEventManager state
    /// (pointer_event_manager.h mouse_event_manager_).
    mouse: Rc<MouseEventManagerState>,
    /// The PointerEventManager member's retained state, for the
    /// touch-cancel list the frame environment appends to.
    pointer: Rc<pointer::PointerEventManagerState>,
}

impl<'d, 'scope> FramePointerFrame<'d, 'scope> {
    /// The frame interfaces for one member call; None when the frame has no
    /// LocalFrameView (the call is then skipped and the input fails at its
    /// end, as the resident geometry it reads is missing).
    pub fn new(
        turn: &'d dyn EventHandlerTurn<'scope>,
        frame: Rc<()>,
        dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
        mouse: Rc<MouseEventManagerState>,
        pointer: Rc<pointer::PointerEventManagerState>,
    ) -> Option<Self> {
        let Some(view) = dispatcher.View() else {
            dispatcher.MissingSourceLeaf("LocalFrame::View pointer input");
            return None;
        };
        Some(Self {
            turn,
            frame,
            document: dispatcher.GetDocument(),
            page: dispatcher.GetPage(),
            dispatcher,
            view,
            mouse,
            pointer,
        })
    }
    /// The frame Document.
    pub fn Document(&self) -> &Rc<DomEventTargets> {
        &self.document
    }
    /// The frame EventHandler's MouseEventManager state.
    pub fn MouseState(&self) -> &Rc<MouseEventManagerState> {
        &self.mouse
    }
    /// LocalFrameView::ConvertFromRootFrame of a root-frame point; the
    /// root-frame point when the view's coordinate owner is unavailable.
    fn FromRootFrame(&self, point: PointF) -> PointF {
        self.view.ConvertFromRootFrame(point).unwrap_or(point)
    }
    fn Hit(&self, point: PointF, bits: u32) -> Option<Hit> {
        let point = self.FromRootFrame(point);
        let location = HitTestLocation::FromPhysicalOffset(PhysicalOffset::new(
            LayoutUnit::FromFloatRound(point.x()),
            LayoutUnit::FromFloatRound(point.y()),
        ));
        self.view.HitTest(location, bits)
    }
    // The HitTestResult's inner element, its frame and its scrollbar
    // (pointer_event_manager.cc:1174-1220 ComputePointerEventTarget).
    fn Target(&self, result: Hit) -> PointerEventTarget {
        let target = result
            .InnerElement()
            .map(|node| node.Id())
            .and_then(|id| self.document.ResolveTarget(id));
        let scrollbar = result
            .GetScrollbar()
            .and_then(|scrollbar| scrollbar.NativeScrollbarOwner())
            .cloned()
            .map(|owner| self.view.ScrollControls().Scrollbar(owner));
        let frame = target.as_ref().and_then(|node| self.FrameForElement(node));
        PointerEventTarget {
            target_element: target,
            target_frame: frame,
            scrollbar,
        }
    }
    /// Releases the frame's scrollbar and resize-area projections the
    /// manager's captures name, with PointerEventManager::Clear.
    pub fn ClearScrollControls(&self) {
        self.view.ScrollControls().Clear();
    }
    /// touch_adjustment::FindBestTouchAdjustmentCandidate over the frame's
    /// list-based result (event_handler.cc:1706-1749).
    pub fn FindBestTouchAdjustmentCandidate(
        &self,
        candidate: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &Hit,
    ) -> Option<(dom::Node, foundation::gfx::Point)> {
        let (id, point) = self.view.BestTouchAdjustment(candidate, location, result, self)?;
        let node = result
            .ListBasedTestResult()
            .iter()
            .find(|node| node.Id() == id)
            .cloned()
            .or_else(|| self.view.HitTestNode(id))?;
        Some((node, point))
    }
}

impl BoundaryEventDOM for FramePointerFrame<'_, '_> {
    fn IsInDocument(&self, node: &EventTargetRef) -> bool {
        self.dispatcher.BoundaryDOM().IsInDocument(node)
    }
    fn FlatTreeAncestorChain(&self, node: &EventTargetRef) -> BoundaryAncestorChainSnapshotRef {
        self.dispatcher.BoundaryDOM().FlatTreeAncestorChain(node)
    }
    fn HasCapturingEventListeners(&self, node: &EventTargetRef, name: &str) -> bool {
        self.dispatcher.BoundaryDOM().HasCapturingEventListeners(node, name)
    }
}

impl PointerEventDOMPort for FramePointerFrame<'_, '_> {
    fn CoordinateContext(&self) -> MouseCoordinateContext {
        self.dispatcher.MouseCoordinateContext()
    }
    // frame_->GetEventHandlerRegistry().HasEventHandlers(kPointerEvent).
    fn HasPointerEventHandlers(&self) -> bool {
        self.dispatcher.HasEventHandlers(EventHandlerClass::kPointerEvent)
    }
    // ...HasEventHandlers(kPointerRawUpdateEvent).
    fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.dispatcher
            .HasEventHandlers(EventHandlerClass::kPointerRawUpdateEvent)
    }
    fn HasEventListeners(&self, target: &EventTargetRef, name: &str) -> bool {
        self.dispatcher.HasEventListeners(target, name)
    }
    // The frame Document's tree relations, read on its live Document
    // (Node::parentNode, ParentOrShadowHostElement,
    // IsShadowIncludingInclusiveAncestorOf, IsElement).
    fn IsElement(&self, node: &EventTargetRef) -> bool {
        self.document.IsElement(node)
    }
    fn ParentNode(&self, node: &EventTargetRef) -> Option<EventTargetRef> {
        self.document.ParentNode(node)
    }
    fn ParentOrShadowHostElement(&self, node: &EventTargetRef) -> Option<EventTargetRef> {
        self.document.ParentOrShadowHostElement(node)
    }
    fn IsShadowIncludingInclusiveAncestorOf(
        &self,
        a: &EventTargetRef,
        node: &EventTargetRef,
    ) -> bool {
        self.document.IsShadowIncludingInclusiveAncestorOf(a, node)
    }
    fn OwnerDocument(&self, node: &EventTargetRef) -> EventTargetRef {
        self.document
            .OwnerDocumentTarget(node)
            .expect("pointer target belongs to the frame Document")
    }
    // node.GetDocument().GetFrame(): this frame for a node of its Document.
    fn FrameForElement(&self, node: &EventTargetRef) -> Option<Rc<()>> {
        self.document.ReadNode(node, |_, _| self.frame.clone())
    }
    // frame_->GetDocument()->domWindow(), present with the view.
    fn View(&self) -> Option<AbstractViewRef> {
        Some(self.document.WindowView())
    }
    fn ViewForElement(&self, node: &EventTargetRef) -> Option<AbstractViewRef> {
        self.FrameForElement(node).and_then(|_| self.View())
    }
    // frame_->DomWindow()->IsSecureContext().
    fn IsSecureContext(&self) -> bool {
        self.document
            .ReadDocument(|document| document.SecurityContext().IsSecureContext())
    }
    // HTMLCanvasElement::NeedsUnbufferedInputEvents (pointer_event_manager.cc:
    // 315-322).
    fn NeedsUnbufferedInputEvents(&self, node: &EventTargetRef) -> bool {
        self.document
            .ReadNode(node, |document, index| {
                document.CanvasNeedsUnbufferedInputEvents(index)
            })
            .unwrap_or(false)
    }
    fn RequestUnbufferedInputEvents(&self) {
        self.dispatcher.RequestUnbufferedInputEvents()
    }
    fn AnchorElementInteractionTrackerOnPointerEvent(
        &self,
        target: &EventTargetRef,
        event: &PointerEventRef,
    ) {
        self.dispatcher
            .AnchorElementInteractionTrackerOnPointerEvent(target, event)
    }
    fn HandlePopoverLightDismiss(&self, event: &PointerEventRef, target: &EventTargetRef) {
        self.dispatcher.HandlePopoverLightDismiss(event, target)
    }
    fn HandleDialogLightDismiss(&self, event: &PointerEventRef, target: &EventTargetRef) {
        self.dispatcher.HandleDialogLightDismiss(event, target)
    }
    fn HandlePointerEventsForInterestFor(&self, target: &EventTargetRef, name: &str) {
        self.dispatcher.HandlePointerEventsForInterestFor(target, name)
    }
    // EventTarget::DispatchEvent (pointer_event_manager.cc:288-340): a
    // trusted dispatch through the frame's dispatcher.
    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        _: &PointerEventRef,
        event: EventRef,
    ) -> DispatchEventResult {
        self.dispatcher.MouseDispatch().DispatchEvent(target, &event)
    }
    // pointer_event_manager.cc:1174-1220: HitTestResultInFrame with
    // kTouchEvent | kReadOnly | kActive.
    fn HitTestTouchPointer(&self, event: &WebPointerEvent) -> PointerEventTarget {
        self.Hit(
            *event.pointer_properties.PositionInWidget(),
            RequestType::kTouchEvent as u32
                | RequestType::kReadOnly as u32
                | RequestType::kActive as u32,
        )
        .map_or_else(PointerEventTarget::default, |hit| self.Target(hit))
    }
    // pointer_event_manager.cc:1351-1360: the mouse release's kRelease hit.
    fn HitTestMouseRelease(&self, event: &WebMouseEvent) -> Option<EventTargetRef> {
        self.Hit(
            *event.pointer_properties.PositionInWidget(),
            RequestType::kRelease as u32,
        )
        .and_then(|hit| self.Target(hit).target_element)
    }
    fn NodeEventContexts(&self, event: &EventRef) -> Rc<dyn PointerNodeEventContexts> {
        EventPathContexts(event)
    }
    // frame.GetEventHandler().GetPointerEventManager()
    // .AppendTouchIdForCanceledPointerDown: only this frame's member is
    // reachable from its turn.
    fn AppendTouchIdForCanceledPointerDown(&self, frame: &Rc<()>, id: u32) {
        if Rc::ptr_eq(frame, &self.frame) {
            self.pointer.AppendTouchIdForCanceledPointerDown(id)
        } else {
            self.dispatcher
                .MissingSourceLeaf("PointerEventManager::AppendTouchIdForCanceledPointerDown subframe");
        }
    }
}

/// The rect-based hit test of one touch adjustment.
struct AdjustmentHit(Option<(HitTestLocation, Hit)>);
impl PointerAdjustmentHitTest for AdjustmentHit {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
}

impl PointerEventEnvironment for FramePointerFrame<'_, '_> {
    fn CurrentFrame(&self) -> Rc<()> {
        self.frame.clone()
    }
    fn PointerLockedElement(&self) -> Option<EventTargetRef> {
        // The current native host has no PointerLockController owner.
        None
    }
    // The pointer event of a remote or other local frame
    // (pointer_event_manager.cc:788-796): this frame's turn routes only its
    // own events.
    fn HandlePointerEventOnFrame(
        &self,
        _: &Rc<()>,
        _: &WebPointerEvent,
        _: &[WebPointerEvent],
        _: &[WebPointerEvent],
    ) {
        self.dispatcher
            .MissingSourceLeaf("PointerEventManager::HandlePointerEvent subframe routing")
    }
    fn ShouldDiscardEventTargetingFrame(&self, _: &WebPointerEvent, frame: &Rc<()>) -> bool {
        // This Page's root frame has no embedding frame rectangle to move.
        !Rc::ptr_eq(frame, &self.frame)
    }
    fn DomNodeId(&self, node: &EventTargetRef) -> i32 {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)
            .and_then(|id| i32::try_from(id).ok())
            .unwrap_or(0)
    }
    // LocalFrame::NotifyUserActivation(frame, kInteraction).
    fn NotifyUserActivation(&self, frame: &Rc<()>) {
        if Rc::ptr_eq(frame, &self.frame) {
            self.dispatcher.NotifyUserActivation();
        } else {
            self.dispatcher
                .MissingSourceLeaf("LocalFrame::NotifyUserActivation subframe");
        }
    }
    fn EffectiveTouchActionAtPointerDown(
        &self,
        event: &WebPointerEvent,
        node: &EventTargetRef,
    ) -> PointerTouchAction {
        self.EffectiveTouchActionAtPointer(event, node)
    }
    // TouchActionUtil::EffectiveTouchActionAtPointer (touch_action_util.cc).
    fn EffectiveTouchActionAtPointer(
        &self,
        event: &WebPointerEvent,
        node: &EventTargetRef,
    ) -> PointerTouchAction {
        let id = interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)
            .expect("touch-action node of the frame Document");
        self.view.EffectiveTouchAction(
            id,
            matches!(
                event.pointer_properties.pointer_type,
                PointerType::kPen | PointerType::kEraser
            ),
        )
    }
    fn SetTouchAction(&self, action: PointerTouchAction) {
        self.dispatcher.SetTouchAction(action)
    }
    fn SetPanAction(&self, action: PointerPanAction) {
        self.dispatcher.SetPanAction(action)
    }
    fn EnclosingLayerScrollableArea(
        &self,
        node: &EventTargetRef,
    ) -> Option<Rc<dyn PointerResizeArea>> {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)
            .and_then(|id| self.view.ScrollControls().EnclosingLayerScrollableArea(id))
    }
    fn ConvertFromRootFrame(&self, _: &Rc<()>, point: PointF) -> PointF {
        self.FromRootFrame(point)
    }
    fn DeviceScaleFactor(&self) -> f32 {
        self.page.DeviceScaleFactor()
    }
    fn PageScaleFactor(&self) -> f32 {
        self.page.PageScaleFactor()
    }
    fn HandwritingRadius(&self) -> i32 {
        pointer::kStylusWritableAdjustmentSizeDip as i32
    }
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> (f32, f32) {
        self.view.GetHitTestRectForAdjustment(width, height)
    }
    fn HitTestAdjustmentRect(
        &self,
        point: PointF,
        size: (f32, f32),
    ) -> Rc<dyn PointerAdjustmentHitTest> {
        let point = self.FromRootFrame(point);
        let size = PhysicalSize::new(
            LayoutUnit::FromFloatRound(size.0),
            LayoutUnit::FromFloatRound(size.1),
        );
        Rc::new(AdjustmentHit(self.view.HitTestAdjustmentRect(point, size)))
    }
    fn BestNodeForHitTestResult(
        &self,
        kind: PointerAdjustmentCandidateType,
        hit: &dyn PointerAdjustmentHitTest,
    ) -> Option<PointerAdjustment> {
        let (location, result) = hit
            .AsAny()
            .downcast_ref::<AdjustmentHit>()
            .expect("the frame's adjustment hit")
            .0
            .as_ref()?;
        let kind = match kind {
            PointerAdjustmentCandidateType::kClickable => TouchAdjustmentCandidateType::kClickable,
            PointerAdjustmentCandidateType::kStylusWritable => {
                TouchAdjustmentCandidateType::kStylusWritable
            }
        };
        self.view
            .BestTouchAdjustment(kind, location, result, self)
            .map(|(id, point)| PointerAdjustment {
                point: PointF::new(point.x() as f32, point.y() as f32),
                node: self.document.ResolveTarget(id),
            })
    }
    // frame_->GetEventHandler().CacheTouchAdjustmentResult
    // (pointer_event_manager.cc:1015-1036).
    fn CacheTouchAdjustmentResult(&self, id: u32, point: PointF) {
        self.turn
            .Frame(&self.frame)
            .Handler()
            .CacheTouchAdjustmentResult(id, foundation::gfx::PointF::new(point.x(), point.y()));
    }
}

impl PointerMouseManager for FramePointerFrame<'_, '_> {
    fn Clear(&self) {
        self.mouse.ClearSourceInputState();
    }
    fn SetElementUnderMouse(&self, target: Option<EventTargetRef>, event: &WebMouseEvent) {
        MousePointerEventDispatchPort::SetElementUnderMouse(
            &*self.dispatcher.MouseDispatch(),
            &self.mouse,
            target.as_ref(),
            event,
        );
    }
    fn GetElementUnderMouse(&self) -> Option<EventTargetRef> {
        MouseEventManager::WithState(self.mouse.clone()).GetElementUnderMouse()
    }
    fn DispatchMouseEvent(
        &self,
        target: Option<EventTargetRef>,
        name: &str,
        event: &WebMouseEvent,
        last: &PointF,
    ) -> (Option<EventRef>, WebInputEventResult) {
        let dispatch = self.dispatcher.MouseDispatch();
        MouseEventManager::WithState(self.mouse.clone()).DispatchMouseEventWithDispatch(
            &*dispatch,
            target.as_ref(),
            name,
            event,
            Some(*last),
            None,
            false,
        )
    }
    // mouse_event_manager.cc:327-374; the click's own result.
    fn DispatchMouseClickIfNeeded(
        &self,
        target: Option<EventTargetRef>,
        captured: Option<EventTargetRef>,
        event: &WebMouseEvent,
        id: PointerId,
        kind: &str,
        down: Option<PointerTargetRef>,
        up: Option<PointerTargetRef>,
    ) -> WebInputEventResult {
        let dispatch = self.dispatcher.MouseDispatch();
        let down = down.as_ref().map(|value| value as &dyn MousePointerTarget);
        let up = up.as_ref().map(|value| value as &dyn MousePointerTarget);
        MouseEventManager::WithState(self.mouse.clone()).DispatchMouseClickIfNeededWithDispatch(
            &*dispatch,
            target.as_ref(),
            captured.as_ref(),
            event,
            id,
            kind,
            down,
            up,
        )
    }
}

impl TouchEventEnvironment for FramePointerFrame<'_, '_> {
    fn OwnerDocument(&self, node: &EventTargetRef) -> EventTargetRef {
        PointerEventDOMPort::OwnerDocument(self, node)
    }
    // touch_sequence_document_->GetFrame()->View().
    fn FrameHasView(&self, document: &EventTargetRef) -> bool {
        self.FrameForElement(document).is_some()
    }
    // touch_sequence_document_->GetPage().
    fn DocumentHasPage(&self, document: &EventTargetRef) -> bool {
        self.FrameForElement(document).is_some()
            && self.document.ReadDocument(|document| document.IsActive())
    }
    // touch_event_manager.cc:466-470: the frame's touch handler classes.
    fn HasTouchHandlers(&self, _: &EventTargetRef) -> bool {
        self.dispatcher.HasEventHandlers(EventHandlerClass::kTouchEvent)
    }
    fn ViewForDocument(&self, document: &EventTargetRef) -> Option<AbstractViewRef> {
        self.ViewForElement(document)
    }
    fn TouchCapabilitiesForDocument(
        &self,
        document: &EventTargetRef,
    ) -> Option<InputDeviceCapabilitiesRef> {
        self.FrameForElement(document)
            .map(|_| self.document.InputDeviceCapabilities(true))
    }
    fn LayoutZoomFactor(&self, _: &EventTargetRef) -> f32 {
        self.view.LayoutZoomFactor()
    }
    // touch_event_manager.cc:131-145: the root-frame point in the
    // Document's contents.
    fn RootFrameToDocument(&self, _: &EventTargetRef, point: PointF) -> PointF {
        let point = self.FromRootFrame(point);
        let offset = self.view.LayoutViewportScrollOffset();
        PointF::new(point.x() + offset.x(), point.y() + offset.y())
    }
    fn LayoutViewportScrollOffset(&self, _: &EventTargetRef) -> PointF {
        self.view.LayoutViewportScrollOffset()
    }
    fn DocumentToFrame(&self, _: &EventTargetRef, point: PointF) -> PointF {
        let offset = self.view.LayoutViewportScrollOffset();
        PointF::new(point.x() - offset.x(), point.y() - offset.y())
    }
    fn HitTestTouchNode(
        &self,
        _: &EventTargetRef,
        event: &WebPointerEvent,
    ) -> Option<EventTargetRef> {
        self.HitTestTouchPointer(event).target_element
    }
    fn IsVerticalScrollEnforced(&self, _: &EventTargetRef) -> bool {
        // No host policy currently enables Document's vertical-scroll
        // enforcement (document.cc IsVerticalScrollEnforced's permissions
        // policy default).
        false
    }
    fn HasBlockingTouchHandlerInAncestorPath(&self, node: &EventTargetRef) -> bool {
        self.dispatcher.HasBlockingTouchHandlerInAncestorPath(node)
    }
    fn SetTouchAction(&self, action: PointerTouchAction) {
        self.dispatcher.SetTouchAction(action)
    }
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult {
        self.dispatcher.MouseDispatch().DispatchEvent(target, &event)
    }
}

impl PointerAdjustmentDOMFacts for FramePointerFrame<'_, '_> {
    // Node::WillRespondToMouseClickEvents (node.cc): an enabled element that
    // is editable or has a click-family listener.
    fn WillRespondToMouseClickEvents(&self, id: u64) -> bool {
        let Some(target) = self.document.ResolveTarget(id) else {
            return false;
        };
        let (enabled, editable) = self
            .document
            .ReadNode(&target, |d, i| (!d.IsDisabledFormControl(i), d.IsEditableForEditing(i)))
            .unwrap_or((false, false));
        enabled
            && (editable
                || ["click", "mousedown", "mouseup", "DOMActivate"]
                    .iter()
                    .any(|name| self.dispatcher.HasEventListeners(&target, name)))
    }
    // Node::WillRespondToMouseMoveEvents (node.cc).
    fn WillRespondToMouseMoveEvents(&self, id: u64) -> bool {
        let Some(target) = self.document.ResolveTarget(id) else {
            return false;
        };
        self.document
            .ReadNode(&target, |d, i| !d.IsDisabledFormControl(i))
            .unwrap_or(false)
            && ["mousemove", "mouseover", "mouseout"]
                .iter()
                .any(|name| self.dispatcher.HasEventListeners(&target, name))
    }
    // Element::IsMouseFocusable (element.cc:8994-9017), the Document's focus
    // query (interaction_focus element_mouse_focus).
    fn IsMouseFocusable(&self, id: u64) -> bool {
        self.dispatcher.GetDocumentFocus().IsMouseFocusable(id)
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, id: u64) -> bool {
        self.view.ChildrenOrSiblingsAffectedByActiveOrHover(id)
    }
}
