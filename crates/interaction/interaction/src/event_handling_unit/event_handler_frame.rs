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
//! LocalFrameView's lifecycle facts, coordinate conversions, stability
//! history and the frame's attachment are read from the frame's borrowed
//! `FrameView` (local_frame_view.cc, visual_viewport.cc,
//! event_handling_util.cc), one view per query, never held across dispatch.
//!
//! EventHandler's nodes and results are interaction_hit_testing's concrete
//! Node and HitTestResult; `PageEventHandlerNodes` only names the dispatch
//! EventTarget of a node of this frame's Document, and back.
use crate::frame_host::FrameHostBinding;
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    event_dispatch_unit::dom_event::DomEventTargets,
    hit_testing_unit::pointer_hit_test::{FramePointerGeometry, PointerHitResult},
};
use crate::{
    core::input::event_handler::{
        EventHandler, EventHandlerFrame, EventHandlerHitTest, Scrollbar,
        EventHandlerTurn, HitTestResult, },
    ownership::InteractionDocument,
};
use foundation::{PhysicalOffset, PhysicalRect};
use interaction_default::core::page::autoscroll_controller::{
    AutoscrollController, AutoscrollControllerState, AutoscrollFrame,
};
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef, events::ui_event::InputDeviceCapabilitiesRef,
};
use interaction_event_dispatch::core::input::event_handling_util::{
    self, FrameDiscardInput,
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_result::HitTestResultRequest,
};
use interaction_hit_testing::frame::FrameView;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_input_event::WebInputEvent,
    web_mouse_event::WebMouseEvent,
};
use std::rc::Rc;

/// A child-frame query preserves the distinction between no embedded view and
/// a remote view. A remote frame is not treated as a missing local frame.
pub enum PageEventHandlerSubframe {
    None,
    Local(Rc<()>),
    Remote,
}
/// The frame's identities in the Page's frame tree (the frames' EventHandler
/// owners). The frame's attachment, main-frame role and adjustment scales
/// are read from its `FrameView`.
// Kept: embedder service (LocalFrame / FrameTree, local_frame.h;
// implemented in browser).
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
        node: &dom::Node,
    ) -> Option<Rc<()>>;
    fn IsDescendantOf(&self, identity: &Rc<()>) -> bool;
    fn SubframeForTarget(&self, target: &EventTargetRef) -> PageEventHandlerSubframe;
}
/// Calls the source client, activation and FrameCaret owners. All leaves are
/// required; a missing owner is an assembly error. Whether the frame has a
/// client and whether an input targeting it is discarded are read from its
/// `FrameView`.
// Kept: embedder service (LocalFrameClient / Frame user activation,
// local_frame_client.h; implemented in browser).
pub trait PageEventHandlerFrameInputClient {
    fn SetMouseCapture(&self, capture: bool);
    fn NotifyUserActivation(&self);
    fn SetCaretBlinkingSuspended(&self, suspended: bool);
}
/// Required ChromeClient notifications. The embedding publishes its actual
/// typed client effects. Source ChromeClient calls remain synchronous,
/// including calls made after a listener reenters.
// Kept: Chromium virtual (ChromeClient, chrome_client.h; implemented in
// browser).
pub trait PageEventHandlerChromeClient {
    fn WillDispatchPointerDown(&self, target: &EventTargetRef);
    fn DidDispatchMouseDown(&self, target: &EventTargetRef);
    fn MouseDidMoveOverElement(&self, location: &HitTestLocation, result: &HitTestResult);
    fn ClearToolTip(&self);
}
// Kept: Chromium virtual (ChromeClient::SetCursorForPlugin / cursor
// client, chrome_client.h; implemented in browser).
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
    /// The frame and its tree's FrameHost: the frame's view, lifecycle and
    /// hit-test geometry.
    pub host: FrameHostBinding,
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
            && self.host.frame == other.host.frame
            && Rc::as_ptr(&self.host.host) as *const () == Rc::as_ptr(&other.host.host) as *const ()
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
        let nodes = PageEventHandlerNodes::new(owners.targets.clone());
        assert!(Rc::ptr_eq(&owners.document, &nodes.Targets().DocumentOwner()));
        // EventHandler's own hit tests read no Settings (only touch
        // adjustment's context-menu candidates do, through the managers).
        let hit = PageEventHandlerHitTest {
            host: owners.host.clone(),
            geometry: FramePointerGeometry::new(owners.host.clone(), None),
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
        node: &dom::Node,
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
        node: Option<&dom::Node>,
    ) -> PageEventHandlerSubframe {
        let Some(target) = node.and_then(|node| self.NodeTarget(turn, node)) else {
            return PageEventHandlerSubframe::None;
        };
        self.domain.SubframeForTarget(&target)
    }
    /// The frame's view for one read.
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        self.owners.host.ReadView(read).ok()
    }
    /// EventHandlingUtil::ShouldDiscardEventTargetingFrame for this frame
    /// (event_handling_util.cc:115-156): the frame's origin against the
    /// outermost main frame's, then its view's rect-in-parent stability.
    /// features::kDiscardInputEventsToRecentlyMovedFrames defaults off.
    fn ShouldDiscard(&self, event: &WebInputEvent) -> bool {
        let host = &self.owners.host;
        let root = host.host.Root();
        let root_origin = (*host.host)
            .ReadFrameView(root, |root| root.dom.GetDocument().SecurityContext().Origin().clone())
            .expect("attached local root Document");
        host.ReadView(|view| {
            let cross_origin = !view
                .dom
                .GetDocument()
                .SecurityContext()
                .Origin()
                .CanAccess(root_origin.as_ref());
            let stable_for_iov2 =
                |timestamp: TimeTicks| view.RectInParentIsStable(timestamp.ToInternalValue(), true);
            let stable =
                |timestamp: TimeTicks| view.RectInParentIsStable(timestamp.ToInternalValue(), false);
            event_handling_util::ShouldDiscardEventTargetingFrame(
                event,
                &FrameDiscardInput {
                    is_cross_origin_to_outermost_main_frame: cross_origin,
                    needs_occlusion_tracking: view.view.needs_occlusion_tracking,
                    rect_in_parent_is_stable_for_iov2: &stable_for_iov2,
                    rect_in_parent_is_stable: &stable,
                },
                false,
            )
        })
        .expect("attached Frame Document")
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
    /// LocalFrame::GetPage: the frame is still in its Page's frame tree.
    fn HasPage(&self) -> bool {
        let host = &self.owners.host;
        host.host.Generation(host.frame).is_some()
    }
    fn IsAttached(&self) -> bool {
        self.ReadView(|view| view.IsAttached()).unwrap_or(false)
    }
    /// Frame::IsOutermostMainFrame: the frame is its tree's root.
    fn IsOutermostMainFrame(&self) -> bool {
        let host = &self.owners.host;
        host.frame == host.host.Root()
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
        node: &dom::Node,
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
    fn OwnerElement(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<dom::Node> {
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
        node: &dom::Node,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(turn, Some(node)) {
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
            PageEventHandlerSubframe::Local(identity) => turn.TryFrame(&identity),
        }
    }
    /// Touch adjustment's device scale, emulation scale and page scale
    /// (pointer_event_manager.cc AdjustTouchPointerEvent).
    fn TouchAdjustmentScales(&self) -> (f32, f32, f32) {
        self.ReadView(|view| (view.DeviceScaleFactor(), 1.0, view.PageScaleFactor()))
            .expect("attached frame scales")
    }
    /// LocalFrame::Client() is not null while the frame is attached to its
    /// Page.
    fn HasClient(&self) -> bool {
        self.ReadView(|view| view.IsAttached()).unwrap_or(false)
    }
    fn SetMouseCapture(&self, capture: bool) {
        self.input.SetMouseCapture(capture);
    }
    fn EventTarget(&self, node: &dom::Node) -> Option<EventTargetRef> {
        self.nodes.EventTarget(node)
    }
    fn SetSequentialFocusNavigationStartingPoint(&self, node: dom::Node) {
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
        self.ShouldDiscard(event)
    }
    fn ShouldDiscardGestureEventTargetingFrame(&self, event: &WebGestureEvent) -> bool {
        self.ShouldDiscard(event)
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
    fn WillDispatchPointerDown(&self, node: dom::Node) {
        self.chrome.WillDispatchPointerDown(
            &self
                .nodes
                .EventTarget(&node)
                .expect("pointer-down node belongs to the bound DOM owner"),
        );
    }
    fn DidDispatchMouseDown(&self, node: dom::Node) {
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
        node: Option<&dom::Node>,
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
}
impl PageEventHandlerNodes {
    pub fn new(targets: Rc<DomEventTargets>) -> Rc<Self> {
        Rc::new(Self { targets })
    }
    pub fn Targets(&self) -> &Rc<DomEventTargets> {
        &self.targets
    }
    /// Whether the node belongs to this frame's Document.
    pub fn OwnsNode(&self, node: &dom::Node) -> bool {
        node.ArenaId() == self.targets.DocumentOwner().borrow().GetDocument().ArenaId()
    }
    pub fn NodeForId(&self, id: u64) -> Option<dom::Node> {
            let owner = self.targets.DocumentOwner();
            let owner = owner.borrow();
            let document = owner.GetDocument();
            document.FindNodeById(id).map(|index| document.NodeHandle(index))
        }
    pub fn NodeForTarget(&self, target: &EventTargetRef) -> Option<dom::Node> {
        // EventTarget::ToNode; the hit-testing Node is still built from the
        // node id (seam until round B2).
        self.NodeForId(target.ToNode()?.Id())
    }
    pub fn EventTarget(&self, node: &dom::Node) -> Option<EventTargetRef> {
        if !self.OwnsNode(node) {
            return None;
        }
        self.targets.LiveTarget(*node)
    }
}

/// A located point or quad mapped point by point (LocalFrameView's
/// ConvertToRootFrame / ConvertFromRootFrame of a HitTestLocation).
fn MapLocation(
    location: &HitTestLocation,
    map: impl Fn(gfx::PointF) -> gfx::PointF,
) -> HitTestLocation {
    let point = map(*location.TransformedPoint());
    if location.IsRectBasedTest() {
        let rect = location.TransformedRect();
        HitTestLocation::FromPointAndQuad(
            point,
            gfx::QuadF::new(
                map(*rect.p1()),
                map(*rect.p2()),
                map(*rect.p3()),
                map(*rect.p4()),
            ),
        )
    } else {
        HitTestLocation::FromPointF(point)
    }
}

/// EventHandler hit testing over the frame's call-scoped `FrameView`.
/// Source: core/input/event_handler.h:282-288; event_handler.cc:
/// 371-451,888-891,2633-2674; core/input/event_handling_util.cc:25-45,
/// 92-100. Document::PerformMouseEventHitTest and its hover update are
/// EventHandler's (`EventHandler::PerformMouseEventHitTest`). Readiness is
/// read from the live LocalFrameView at each source call; in particular
/// DidFirstLayout is not inferred from an empty/nonempty fragment.
pub struct PageEventHandlerHitTest {
    host: FrameHostBinding,
    geometry: FramePointerGeometry,
    controls: Rc<PagePointerScrollControlOwners>,
}
impl PageEventHandlerHitTest {
    /// The frame's view for one read; the frame's EventHandler exists only
    /// while its view does.
    fn View<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> T {
        self.host
            .ReadView(read)
            .unwrap_or_else(|error| panic!("live EventHandler frame view: {error:?}"))
    }
    /// LocalFrameView::ConvertFromRootFrame(gfx::PointF).
    fn ConvertPointFromRootFrame(&self, point: gfx::PointF) -> gfx::PointF {
        self.View(|view| {
            view.ConvertFromRootFrame(point)
                .expect("resident FrameView coordinate mapping")
        })
    }
    pub(crate) fn PrepareLifecycleExceptPaint(&self) {
        if let Err(error) = self.geometry.PrepareLifecycleExceptPaint() {
            panic!("pointer hit-test lifecycle: {error:?}");
        }
    }
    fn NewResult(&self, hit_type: u32, location: &HitTestLocation) -> HitTestResult {
        PointerHitResult::new(&HitTestResultRequest::new(hit_type, None), location)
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
    /// LocalFrame::ContentLayoutObject is not null.
    fn HasContentLayoutObject(&self) -> bool {
        self.host
            .ReadView(|view| view.layout.Pointer().HasLayoutView())
            .unwrap_or(false)
    }
    /// LocalFrame::View is not null on an attached frame.
    fn HasView(&self) -> bool {
        self.host.ReadView(|view| view.IsAttached()).unwrap_or(false)
    }
    fn DidFirstLayout(&self) -> bool {
        self.host
            .ReadView(|view| view.view.did_first_layout)
            .unwrap_or(false)
    }
    fn LifecycleUpdatesActive(&self) -> bool {
        self.host
            .ReadView(|view| view.view.lifecycle_updates_active)
            .unwrap_or(false)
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
    fn AbsoluteToLocalPoint(&self, node: &dom::Node, location: &HitTestLocation) -> HitTestLocation {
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
        node: dom::Node,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::HitTestNode> {
        match self.geometry.EventHandlerHitTestNode(node.Id()) {
            Ok(hit) => hit,
            Err(error) => std::panic::panic_any(error),
        }
    }
    fn Scrollbar(&self, result: &HitTestResult) -> Option<Rc<dyn Scrollbar>> {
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
        scrollbar: &Rc<dyn Scrollbar>,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::ScrollbarRef> {
        self.controls.HitTestScrollbar(scrollbar)
    }
    fn EnclosingLayerResizer(
        &self,
        node: &dom::Node,
    ) -> Option<Rc<dyn crate::core::input::pointer_event_manager::PointerResizeArea>> {
        self.controls.EnclosingLayerScrollableArea(node.Id())
    }
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> gfx::Point {
        let converted =
            self.ConvertPointFromRootFrame(gfx::PointF::new(point.x() as f32, point.y() as f32));
        gfx::Point::new(converted.x().round() as i32, converted.y().round() as i32)
    }
    /// LocalFrameView::ConvertToRootFrame of a location (event_handler.cc
    /// HitTestResultAtLocation): a rect test without visual overflow moves
    /// its origin only; with it, the enclosing rect of the mapped rect.
    fn ConvertLocationToRoot(
        &self,
        location: &HitTestLocation,
        visual_overflow: bool,
    ) -> HitTestLocation {
        self.View(|view| {
            if location.IsRectBasedTest() && !visual_overflow {
                let rect = location.BoundingBox();
                let point = view.ConvertToRootFrame(gfx::PointF::new(
                    rect.offset.left.ToFloat(),
                    rect.offset.top.ToFloat(),
                ));
                return HitTestLocation::FromPhysicalRect(PhysicalRect::new(
                    PhysicalOffset::FromPointFFloor(&point),
                    rect.size,
                ));
            }
            if location.IsRectBasedTest() {
                let rect = view.ConvertToRootFrameRect(gfx::RectF::from(*location.BoundingBox()));
                return HitTestLocation::FromPhysicalRect(PhysicalRect::EnclosingRect(&rect));
            }
            MapLocation(location, |point| view.ConvertToRootFrame(point))
        })
    }
    /// LocalFrameView::ConvertFromRootFrame of a location.
    fn ConvertLocationFromRoot(&self, location: &HitTestLocation) -> HitTestLocation {
        self.View(|view| {
            MapLocation(location, |point| {
                view.ConvertFromRootFrame(point)
                    .expect("resident FrameView coordinate mapping")
            })
        })
    }
    /// LocalFrameView::ViewportToFrame of a location (VisualViewport to the
    /// root frame, then ConvertFromRootFrame).
    fn ViewportToFrame(&self, location: &HitTestLocation) -> HitTestLocation {
        self.View(|view| {
            MapLocation(location, |point| {
                view.ViewportToFrame(point)
                    .expect("resident FrameView coordinate mapping")
            })
        })
    }
    fn ContentPointFromRootFrame(&self, event: &WebMouseEvent) -> HitTestLocation {
        let point = event.PositionInRootFrame();
        let point = gfx::PointF::new(point.x(), point.y());
        let point = if self.HasView() {
            self.ConvertPointFromRootFrame(point)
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
        // No unbounded activation producer exists; the source feature is
        // disabled, so LocalFrameView never reports active unbounded
        // elements.
        let unbounded_enabled = foundation::RuntimeEnabledFeatures::UnboundedElementEnabled();
        assert!(
            !unbounded_enabled,
            "unbounded FrameView owner is required when enabled"
        );
        if self.HasView()
            && !location.Intersects(&PhysicalRect::new(
                PhysicalOffset::default(),
                self.View(|view| view.view.physical_size),
            ))
        {
            return result;
        }
        self.Query(location, hit_type, false)
    }
}
