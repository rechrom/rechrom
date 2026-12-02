//! EventHandler's LocalFrame over live frame owners, constructed once per
//! frame Document (`FrameEventHandling::LocalFrame`).
//! Source: core/input/event_handler.h:77-101,282-288; event_handler.cc:
//! 899-930,960-967,1002-1068,1102-1133,1208-1245,1278-1286,1319-1339,
//! 1563-1640,2184-2223,2615-2631,2680-2690.
//!
//! Browser supplies only typed frame/client leaves. Handler, hit testing, DOM
//! identity, capabilities and retained state are assembled here. In particular
//! no callback has broad access to Page or a mutable DOM/Layout engine. The
//! frame holds no input state: other frames, the frame's dispatcher and its
//! Document's hover state are reached through the input's turn
//! (`EventHandlerTurn`), which every method that needs them takes.
//!
//! EventHandler's nodes and results are interaction_hit_testing's concrete
//! Node and HitTestResult; `PageEventHandlerNodes` only names the dispatch
//! EventTarget of a node of this frame's Document, and back.
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    event_dispatch_unit::dom_event::DomEventTargets,
    hit_testing_unit::pointer_hit_test::{PagePointerGeometry, PointerHitResult},
};
use crate::{
    core::input::event_handler::{
        EventHandler, EventHandlerFrame, EventHandlerHitTest, EventHandlerScrollbar,
        EventHandlerTurn, HitTestResult, NodeRef,
    },
    ownership::InteractionDocument,
};
use foundation::{gfx, PhysicalOffset, PhysicalRect, PhysicalSize};
use interaction_default::core::page::autoscroll_controller::{
    AutoscrollController, AutoscrollControllerState, AutoscrollFrame,
};
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef, events::ui_event::InputDeviceCapabilitiesRef,
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_result::HitTestResultRequest,
};
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_mouse_event::WebMouseEvent,
};
use std::rc::Rc;

/// A child-frame query preserves the distinction between no embedded view and
/// a remote view. A remote frame is not treated as a missing local frame.
pub enum PageEventHandlerSubframe {
    None,
    Local(Rc<()>),
    Remote,
}
pub trait PageEventHandlerFrameDomain {
    fn Identity(&self) -> Rc<()>;
    fn LocalFrameRootIdentity(&self) -> Rc<()>;
    fn FocusedCoreFrameIdentity(&self) -> Option<Rc<()>>;
    fn FocusedLocalFrameInWidgetIdentity(&self) -> Option<Rc<()>>;
    fn ParentLocalFrameIdentity(&self) -> Option<Rc<()>>;
    fn OwnerElement(&self) -> Option<EventTargetRef>;
    fn NodeFrameIdentity(&self, target: &EventTargetRef) -> Option<Rc<()>>;
    fn HitNodeFrameIdentity(
        &self,
        node: &interaction_hit_testing::core::layout::hit_test_result::NodeRef,
    ) -> Option<Rc<()>>;
    fn AdjustmentScales(&self) -> (f32, f32, f32);
    fn HasPage(&self) -> bool;
    fn IsAttached(&self) -> bool;
    fn IsOutermostMainFrame(&self) -> bool;
    fn IsDescendantOf(&self, identity: &Rc<()>) -> bool;
    fn SubframeForTarget(&self, target: &EventTargetRef) -> PageEventHandlerSubframe;
}
/// The input's facade services the frame interfaces of EventHandler's
/// members read (the dispatcher's frame leaves): each frame's dispatcher bound to the
/// input, the input's modifiers and key, and the frame's Page activity,
/// cursor visibility and LocalFrame domain.
pub trait PageEventHandlerFrameRegistry<'scope> {
    /// The input this registry binds frames for.
    fn Turn(&self) -> &dyn EventHandlerTurn<'scope>;
    /// The frame's facade dispatcher bound to this input (the frame is
    /// bound first; a frame that cannot be bound ends the input).
    fn InputDispatcher(
        &self,
        identity: &Rc<()>,
    ) -> crate::event_dispatch_unit::dispatcher::EventDispatcher<'scope, 'scope>;
    /// The input's modifier state (WebInputEvent::GetModifiers), 0 without one.
    fn Modifiers(&self) -> i32;
    /// The input's host key and its converted WebKeyboardEvent, for a key.
    fn CurrentKey(
        &self,
    ) -> Option<(
        &crate::input_event::KeyEvent,
        &interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent,
    )>;
    /// The frame's Page activity (Page::GetFocusController().IsActive()).
    fn PageActive(&self, identity: &Rc<()>) -> bool;
    /// ChromeClient::IsCursorVisible for the frame; None without a client.
    fn CursorVisible(&self, identity: &Rc<()>) -> Option<bool>;
    /// The frame's LocalFrame domain leaves.
    fn FrameDomain(&self, identity: &Rc<()>) -> Rc<dyn PageEventHandlerFrameDomain>;
}
/// Calls the source client, activation, AutoscrollController and FrameSelection
/// owners. All leaves are required; a missing owner is an assembly error.
pub trait PageEventHandlerFrameInputClient {
    fn HasClient(&self) -> bool;
    fn SetMouseCapture(&self, capture: bool);
    fn ShouldDiscardEventTargetingFrame(&self, event: &WebMouseEvent) -> bool;
    fn ShouldDiscardGestureEventTargetingFrame(&self, event: &WebGestureEvent) -> bool;
    fn NotifyUserActivation(&self);
    fn SetCaretBlinkingSuspended(&self, suspended: bool);
}
/// Required ChromeClient notifications. The embedding publishes its actual
/// typed client effects. Source ChromeClient calls remain synchronous,
/// including calls made after a listener reenters.
pub trait PageEventHandlerChromeClient {
    fn WillDispatchPointerDown(&self, target: &EventTargetRef);
    fn DidDispatchMouseDown(&self, target: &EventTargetRef);
    fn MouseDidMoveOverElement(&self, location: &HitTestLocation, result: &HitTestResult);
    fn ClearToolTip(&self);
}
pub trait PageEventHandlerCursorClient {
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &HitTestResult);
    fn CursorUpdateTimerFired(&self);
}

/// The owners one frame's LocalFrame is constructed over; a frame whose
/// owners change (a new Document, embedding, EventHandler or resident
/// geometry) constructs a new one.
pub struct PageEventHandlerFrameOwners {
    pub embedding: Rc<dyn crate::event_handling_unit::event_handler_binding::PageEventHandlerEmbedding>,
    pub document: InteractionDocument,
    pub targets: Rc<DomEventTargets>,
    pub geometry: Rc<dyn PagePointerGeometry>,
    pub controls: Rc<PagePointerScrollControlOwners>,
    pub handler: Rc<EventHandler>,
    /// The Page's AutoscrollController state (the local root's).
    pub autoscroll: Rc<AutoscrollControllerState>,
    pub mouse: Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
}
impl PageEventHandlerFrameOwners {
    fn Same(&self, other: &Self) -> bool {
        Rc::as_ptr(&self.embedding) as *const () == Rc::as_ptr(&other.embedding) as *const ()
            && Rc::ptr_eq(&self.document, &other.document)
            && Rc::ptr_eq(&self.targets, &other.targets)
            && Rc::as_ptr(&self.geometry) as *const () == Rc::as_ptr(&other.geometry) as *const ()
            && Rc::ptr_eq(&self.controls, &other.controls)
            && Rc::ptr_eq(&self.handler, &other.handler)
            && Rc::ptr_eq(&self.autoscroll, &other.autoscroll)
            && Rc::ptr_eq(&self.mouse, &other.mouse)
    }
}

/// One LocalFrame as EventHandler names it (`EventHandlerFrame`).
pub struct PageEventHandlerFrame {
    owners: PageEventHandlerFrameOwners,
    domain: Rc<dyn PageEventHandlerFrameDomain>,
    input: Rc<dyn PageEventHandlerFrameInputClient>,
    chrome: Rc<dyn PageEventHandlerChromeClient>,
    cursor: Rc<dyn PageEventHandlerCursorClient>,
    middle_click_frame: Option<Rc<dyn AutoscrollFrame>>,
    hit: PageEventHandlerHitTest,
    nodes: Rc<PageEventHandlerNodes>,
}
impl PageEventHandlerFrame {
    /// The frame's LocalFrame over its owners; every leaf is required.
    pub fn new(owners: PageEventHandlerFrameOwners) -> Result<Rc<Self>, RequiredEventHandlerPort> {
        let embedding = &owners.embedding;
        let middle_click_frame = embedding.MiddleClickAutoscrollFrame();
        if foundation::RuntimeEnabledFeatures::MiddleClickAutoscrollEnabled()
            && middle_click_frame.is_none()
        {
            return Err(RequiredEventHandlerPort::MiddleClickAutoscroll);
        }
        let nodes = PageEventHandlerNodes::new(owners.targets.clone(), owners.geometry.clone());
        assert!(Rc::ptr_eq(&owners.document, &nodes.Targets().DocumentOwner()));
        let hit = PageEventHandlerHitTest {
            geometry: owners.geometry.clone(),
            lifecycle: embedding.HitTestLifecycle(),
            coordinates: embedding.Coordinates(),
            controls: owners.controls.clone(),
        };
        Ok(Rc::new(Self {
            domain: embedding.FrameDomain(),
            input: embedding.FrameInputClient(),
            chrome: embedding.ChromeClient(),
            cursor: embedding.CursorClient(),
            middle_click_frame,
            hit,
            nodes,
            owners,
        }))
    }
    /// Whether this frame was constructed over these owners.
    pub fn IsConstructedWith(&self, owners: &PageEventHandlerFrameOwners) -> bool {
        self.owners.Same(owners)
    }
    pub fn Nodes(&self) -> &Rc<PageEventHandlerNodes> {
        &self.nodes
    }
    /// The EventTarget of a node of any local frame, named by the node's
    /// own frame (binding it to the input first).
    fn NodeTarget<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &NodeRef,
    ) -> Option<EventTargetRef> {
        if self.nodes.OwnsNode(node) {
            return self.nodes.EventTarget(node);
        }
        let identity = self.domain.HitNodeFrameIdentity(node)?;
        turn.TryFrame(&identity)?.EventTarget(node)
    }
    fn Subframe<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: Option<&NodeRef>,
    ) -> PageEventHandlerSubframe {
        let Some(target) = node.and_then(|node| self.NodeTarget(turn, node)) else {
            return PageEventHandlerSubframe::None;
        };
        self.domain.SubframeForTarget(&target)
    }
    fn MiddleClickController(&self) -> AutoscrollController<'_, dyn AutoscrollFrame> {
        let frame = self
            .middle_click_frame
            .as_ref()
            .expect("enabled middle-click autoscroll requires its source frame owner");
        AutoscrollController::WithState(frame.as_ref(), &self.owners.autoscroll)
    }
}
impl<'scope> EventHandlerFrame<'scope> for PageEventHandlerFrame {
    fn Document(&self) -> crate::core::input::event_handler::NodeDocument {
        self.owners.document.clone()
    }
    fn Identity(&self) -> Rc<()> {
        self.domain.Identity()
    }
    fn IsLocalRoot(&self) -> bool {
        Rc::ptr_eq(
            &self.domain.Identity(),
            &self.domain.LocalFrameRootIdentity(),
        )
    }
    fn LocalFrameRoot(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        turn.TryFrame(&self.domain.LocalFrameRootIdentity())
            .expect("the input binds the source LocalFrameRoot")
    }
    fn Handler(&self) -> Rc<EventHandler> {
        self.owners.handler.clone()
    }
    fn HitTesting(&self) -> &dyn EventHandlerHitTest {
        &self.hit
    }
    fn HasPage(&self) -> bool {
        self.domain.HasPage()
    }
    fn IsAttached(&self) -> bool {
        self.domain.IsAttached()
    }
    fn IsOutermostMainFrame(&self) -> bool {
        self.domain.IsOutermostMainFrame()
    }
    fn IsDescendantOf(
        &self,
        frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
    ) -> bool {
        self.domain.IsDescendantOf(&frame.Identity())
    }
    fn NodeFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &NodeRef,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        let target = self.NodeTarget(turn, node)?;
        let identity = self.domain.NodeFrameIdentity(&target)?;
        turn.TryFrame(&identity)
    }
    fn ParentLocalFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        turn.TryFrame(&self.domain.ParentLocalFrameIdentity()?)
    }
    fn OwnerElement(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<NodeRef> {
        // The owner element is a node of the parent frame's Document, which
        // names its Node.
        let target = self.domain.OwnerElement()?;
        let identity = self.domain.NodeFrameIdentity(&target)?;
        turn.TryFrame(&identity)?;
        turn.Dispatcher(&identity).NodeForEventTarget(&target)
    }
    fn ContentFrameForOwner(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &NodeRef,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(turn, Some(node)) {
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
            PageEventHandlerSubframe::Local(identity) => turn.TryFrame(&identity),
        }
    }
    fn TouchAdjustmentScales(&self) -> (f32, f32, f32) {
        self.domain.AdjustmentScales()
    }
    fn HasClient(&self) -> bool {
        self.input.HasClient()
    }
    fn SetMouseCapture(&self, capture: bool) {
        self.input.SetMouseCapture(capture);
    }
    fn EventTarget(&self, node: &NodeRef) -> Option<EventTargetRef> {
        self.nodes.EventTarget(node)
    }
    fn SetSequentialFocusNavigationStartingPoint(&self, node: NodeRef) {
        let target = self
            .nodes
            .EventTarget(&node)
            .expect("focus starting point belongs to the bound DOM owner");
        let starting_point = target.ToNode().expect("focus starting point is a Node");
        let mut owner = self.owners.document.borrow_mut();
        let document = owner.GetDocumentMut();
        let node = starting_point.Index(document);
        document.SetSequentialFocusNavigationStartingPoint(node);
    }
    fn ShouldDiscardEventTargetingFrame(&self, event: &WebMouseEvent) -> bool {
        self.input.ShouldDiscardEventTargetingFrame(event)
    }
    fn ShouldDiscardGestureEventTargetingFrame(&self, event: &WebGestureEvent) -> bool {
        self.input.ShouldDiscardGestureEventTargetingFrame(event)
    }
    fn NotifyUserActivation(&self) {
        self.input.NotifyUserActivation();
    }
    fn MiddleClickAutoscrollEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::MiddleClickAutoscrollEnabled()
    }
    fn HandleMouseMoveForMiddleClickAutoscroll(&self, _event: &WebMouseEvent) {
        self.MiddleClickController()
            .HandleMouseMoveForMiddleClickAutoscroll(self.owners.mouse.LastKnownMouseScreenPosition());
    }
    fn HandleMouseReleaseForMiddleClickAutoscroll(&self, middle_button: bool) {
        self.MiddleClickController()
            .HandleMouseReleaseForMiddleClickAutoscroll(middle_button);
    }
    // Blink's middle-click controller belongs to Page, including events
    // entering a child Frame: this is the local root's retained state.
    fn StartMiddleClickAutoscroll(
        &self,
        scrollable: Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>,
        position: interaction_input::public::common::input::web_pointer_properties::PointF,
        screen_position: interaction_input::public::common::input::web_pointer_properties::PointF,
    ) {
        self.MiddleClickController()
            .StartMiddleClickAutoscroll(scrollable, position, screen_position);
    }
    fn SetCaretBlinkingSuspended(&self, suspended: bool) {
        self.input.SetCaretBlinkingSuspended(suspended);
    }
    fn FiresTouchEvents(&self, from_touch: bool) -> InputDeviceCapabilitiesRef {
        self.nodes.Targets().InputDeviceCapabilities(from_touch)
    }
    fn WillDispatchPointerDown(&self, node: NodeRef) {
        self.chrome.WillDispatchPointerDown(
            &self
                .nodes
                .EventTarget(&node)
                .expect("pointer-down node belongs to the bound DOM owner"),
        );
    }
    fn DidDispatchMouseDown(&self, node: NodeRef) {
        self.chrome.DidDispatchMouseDown(
            &self
                .nodes
                .EventTarget(&node)
                .expect("mouse-down node belongs to the bound DOM owner"),
        );
    }
    fn TargetSubframe(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &HitTestResult,
    ) -> (
        Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>,
        bool,
    ) {
        match self.Subframe(turn, result.InnerNode()) {
            PageEventHandlerSubframe::None => (None, false),
            PageEventHandlerSubframe::Remote => (None, true),
            PageEventHandlerSubframe::Local(identity) => (
                Some(
                    turn.TryFrame(&identity)
                        .expect("the input binds the source local child frame"),
                ),
                false,
            ),
        }
    }
    fn SubframeForTargetNode(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: Option<&NodeRef>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(turn, node) {
            PageEventHandlerSubframe::Local(identity) => Some(
                turn.TryFrame(&identity)
                    .expect("the input binds the source local child frame"),
            ),
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
        }
    }
    fn MouseDidMoveOverElement(
        &self,
        location: &HitTestLocation,
        result: &HitTestResult,
    ) {
        self.chrome.MouseDidMoveOverElement(location, result);
    }
    fn ClearToolTip(&self) {
        self.chrome.ClearToolTip();
    }
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &HitTestResult) {
        self.cursor.SelectAndSetCursor(location, result);
    }
    fn CursorUpdateTimerFired(&self) {
        self.cursor.CursorUpdateTimerFired();
    }
    fn UpdateStyleAndLayoutForContextMenu(&self) {
        self.hit.PrepareLifecycleExceptPaint();
    }
}

/// Missing capabilities are rejected while constructing the frame, before an
/// input can alter retained manager state. There are deliberately no defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequiredEventHandlerPort {
    MiddleClickAutoscroll,
}

/// The EventTarget that dispatch names for a Node of this frame's Document,
/// and the Node (with its native LayoutObject owner) for an EventTarget.
/// Nothing is cached: both directions read the live owners.
pub struct PageEventHandlerNodes {
    targets: Rc<DomEventTargets>,
    geometry: Rc<dyn PagePointerGeometry>,
}
impl PageEventHandlerNodes {
    pub fn new(targets: Rc<DomEventTargets>, geometry: Rc<dyn PagePointerGeometry>) -> Rc<Self> {
        Rc::new(Self { targets, geometry })
    }
    pub fn Targets(&self) -> &Rc<DomEventTargets> {
        &self.targets
    }
    /// Whether the node belongs to this frame's Document.
    pub fn OwnsNode(&self, node: &NodeRef) -> bool {
        node.ArenaId() == self.targets.DocumentOwner().borrow().GetDocument().ArenaId()
    }
    pub fn NodeForId(&self, id: u64) -> Option<NodeRef> {
            let owner = self.targets.DocumentOwner();
            let owner = owner.borrow();
            let document = owner.GetDocument();
            document.FindNodeById(id).map(|index| document.NodeHandle(index))
        }
    pub fn NodeForTarget(&self, target: &EventTargetRef) -> Option<NodeRef> {
        // EventTarget::ToNode; the hit-testing Node is still built from the
        // node id (seam until round B2).
        self.NodeForId(target.ToNode()?.Id())
    }
    pub fn EventTarget(&self, node: &NodeRef) -> Option<EventTargetRef> {
        if !self.OwnsNode(node) {
            return None;
        }
        self.targets.ResolveTarget(node.Id())
    }
}

/// Reads readiness from the live LocalFrameView at each source call. In
/// particular DidFirstLayout is not inferred from an empty/nonempty fragment.
pub trait PageEventHandlerHitTestLifecycle {
    fn HasContentLayoutObject(&self) -> bool;
    fn HasView(&self) -> bool;
    fn DidFirstLayout(&self) -> bool;
    fn LifecycleUpdatesActive(&self) -> bool;
    fn FrameViewSize(&self) -> PhysicalSize;
    fn UnboundedElementEnabled(&self) -> bool;
    fn HasActiveUnboundedElements(&self) -> bool;
}
pub trait PageEventHandlerCoordinates {
    fn ConvertLocationToRoot(
        &self,
        location: &HitTestLocation,
        visual_overflow: bool,
    ) -> HitTestLocation;
    fn ConvertLocationFromRoot(&self, location: &HitTestLocation) -> HitTestLocation;
    fn ViewportToFrame(&self, location: &HitTestLocation) -> HitTestLocation;
    fn ConvertPointFromRootFrame(&self, point: gfx::PointF) -> gfx::PointF;
}

/// EventHandler hit testing over Page's call-scoped resident Layout/Paint
/// query. Source: core/input/event_handler.h:282-288; event_handler.cc:
/// 371-451,888-891,2633-2674; core/input/event_handling_util.cc:25-45,
/// 92-100. Document::PerformMouseEventHitTest and its hover update are
/// EventHandler's (`EventHandler::PerformMouseEventHitTest`).
pub struct PageEventHandlerHitTest {
    geometry: Rc<dyn PagePointerGeometry>,
    lifecycle: Rc<dyn PageEventHandlerHitTestLifecycle>,
    coordinates: Rc<dyn PageEventHandlerCoordinates>,
    controls: Rc<PagePointerScrollControlOwners>,
}
impl PageEventHandlerHitTest {
    pub(crate) fn PrepareLifecycleExceptPaint(&self) {
        if let Err(error) = self.geometry.PrepareLifecycleExceptPaint() {
            panic!("pointer hit-test lifecycle: {error:?}");
        }
    }
    fn NewResult(&self, hit_type: u32, location: &HitTestLocation) -> HitTestResult {
        PointerHitResult::new(&HitTestResultRequest::new(hit_type, None, None), location)
    }
    fn Query(
        &self,
        location: &HitTestLocation,
        bits: u32,
        no_lifecycle_update: bool,
    ) -> HitTestResult {
        if !no_lifecycle_update {
            self.PrepareLifecycleExceptPaint();
        }
        match self
            .geometry
            .EventHandlerHitTestNoLifecycleUpdate(location.clone(), bits)
        {
            Ok(hit) => hit.result,
            Err(error) => panic!("pointer hit-test geometry: {error:?}"),
        }
    }
}
impl EventHandlerHitTest for PageEventHandlerHitTest {
    fn HasContentLayoutObject(&self) -> bool {
        self.lifecycle.HasContentLayoutObject()
    }
    fn HasView(&self) -> bool {
        self.lifecycle.HasView()
    }
    fn DidFirstLayout(&self) -> bool {
        self.lifecycle.DidFirstLayout()
    }
    fn LifecycleUpdatesActive(&self) -> bool {
        self.lifecycle.LifecycleUpdatesActive()
    }
    fn HitTest(
        &self,
        location: &HitTestLocation,
        result: &mut HitTestResult,
        no_lifecycle_update: bool,
    ) {
        *result = self.Query(
            location,
            result.GetHitTestRequest().GetType(),
            no_lifecycle_update,
        );
    }
    // event_handler.cc:2654-2657: a target without a LayoutObject keeps the
    // document point (the query's own fallback).
    fn AbsoluteToLocalPoint(&self, node: &NodeRef, location: &HitTestLocation) -> HitTestLocation {
        let Some(id) = Some(node.Id()) else {
            return location.clone();
        };
        match self.geometry.EventHandlerAbsoluteToLocalPoint(id, location) {
            Ok(point) => point,
            Err(error) => std::panic::panic_any(error),
        }
    }
    fn HitNode(
        &self,
        node: NodeRef,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::HitTestNode> {
        match self.geometry.EventHandlerHitTestNode(node.Id()) {
            Ok(hit) => hit,
            Err(error) => std::panic::panic_any(error),
        }
    }
    fn Scrollbar(&self, result: &HitTestResult) -> Option<Rc<dyn EventHandlerScrollbar>> {
        Some(
            self.controls.EventHandlerScrollbar(
                result
                    .GetScrollbar()?
                    .NativeScrollbarOwner()
                    .expect("resident hit testing returns the native scrollbar owner")
                    .clone(),
            ),
        )
    }
    fn HitTestScrollbar(
        &self,
        scrollbar: &Rc<dyn EventHandlerScrollbar>,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::ScrollbarRef> {
        self.controls.HitTestScrollbar(scrollbar)
    }
    fn EnclosingLayerResizer(
        &self,
        node: &NodeRef,
    ) -> Option<Rc<dyn crate::core::input::pointer_event_manager::PointerResizeArea>> {
        self.controls.EnclosingLayerScrollableArea(node.Id())
    }
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> gfx::Point {
        let converted = self
            .coordinates
            .ConvertPointFromRootFrame(gfx::PointF::new(point.x() as f32, point.y() as f32));
        gfx::Point::new(converted.x().round() as i32, converted.y().round() as i32)
    }
    fn ConvertLocationToRoot(
        &self,
        location: &HitTestLocation,
        visual_overflow: bool,
    ) -> HitTestLocation {
        self.coordinates
            .ConvertLocationToRoot(location, visual_overflow)
    }
    fn ConvertLocationFromRoot(&self, location: &HitTestLocation) -> HitTestLocation {
        self.coordinates.ConvertLocationFromRoot(location)
    }
    fn ViewportToFrame(&self, location: &HitTestLocation) -> HitTestLocation {
        self.coordinates.ViewportToFrame(location)
    }
    fn ContentPointFromRootFrame(&self, event: &WebMouseEvent) -> HitTestLocation {
        let point = event.PositionInRootFrame();
        let point = gfx::PointF::new(point.x(), point.y());
        let point = if self.HasView() {
            self.coordinates.ConvertPointFromRootFrame(point)
        } else {
            point
        };
        HitTestLocation::FromPhysicalOffset(PhysicalOffset::FromPointFRound(&point))
    }
    fn DocumentPointForMousePress(&self, event: &WebMouseEvent) -> HitTestLocation {
        let point = event.PositionInRootFrame();
        self.ConvertLocationFromRoot(&HitTestLocation::FromPoint(gfx::Point::new(
            point.x().floor() as i32,
            point.y().floor() as i32,
        )))
    }
    fn HitTestResultInFrame(&self, hit_type: u32, location: &HitTestLocation) -> HitTestResult {
        debug_assert!(!location.IsRectBasedTest());
        let result = self.NewResult(hit_type, location);
        if !self.HasContentLayoutObject() {
            return result;
        }
        if self.HasView()
            && (!self.lifecycle.UnboundedElementEnabled()
                || !self.lifecycle.HasActiveUnboundedElements())
            && !location.Intersects(&PhysicalRect::new(
                PhysicalOffset::default(),
                self.lifecycle.FrameViewSize(),
            ))
        {
            return result;
        }
        self.Query(location, hit_type, false)
    }
}
