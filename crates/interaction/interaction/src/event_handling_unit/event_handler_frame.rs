//! Call-scoped EventHandler frame projection over live LocalFrame owners.
//! Source: core/input/event_handler.h:77-101,282-288; event_handler.cc:
//! 899-930,960-967,1002-1068,1102-1133,1208-1245,1278-1286,1319-1339,
//! 1563-1640,2184-2223,2615-2631,2680-2690.
//!
//! Browser supplies only typed frame/client leaves. Handler, hit testing, DOM
//! identity, capabilities and retained state are assembled here. In particular
//! no callback has broad access to Page or a mutable DOM/Layout engine.
//!
//! EventHandler's nodes and results are interaction_hit_testing's concrete
//! Node and HitTestResult; `PageEventHandlerNodes` only names the dispatch
//! EventTarget of a node of this frame's Document, and back.
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    event_dispatch_unit::dom_event::DomEventTargets,
    event_dispatch_unit::event::EventTargetResolver,
    hit_testing_unit::pointer_hit_test::{PagePointerGeometry, PointerHitResult},
};
use crate::{
    core::input::event_handler::{
        EventHandler, EventHandlerFrame, EventHandlerHitTest, EventHandlerScrollbar,
        HitTestResult, NodeRef,
    },
    ownership::InteractionDocument,
};
use foundation::{gfx, PhysicalOffset, PhysicalRect, PhysicalSize};
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef, events::ui_event::InputDeviceCapabilitiesRef,
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
    hit_test_result::HitTestResultRequest,
};
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_mouse_event::WebMouseEvent,
};
use std::{
    rc::{Rc, Weak},
};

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
/// The interaction binder owns the call-scoped handler cache. Browser's frame
/// domain carries only stable frame facts, never these manager bindings.
pub trait PageEventHandlerFrameRegistry<'scope> {
    fn FrameForIdentity(
        &self,
        identity: &Rc<()>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    fn NodeForTarget(&self, target: &EventTargetRef) -> Option<NodeRef>;
    fn EventTarget(&self, node: &NodeRef) -> Option<EventTargetRef>;
    fn OwnerElementForFrame(&self, identity: &Rc<()>) -> Option<EventTargetRef>;
    /// The input this registry binds frames for.
    fn Turn(&self) -> &dyn crate::core::input::event_handler::EventHandlerTurn<'scope>;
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
pub trait PageEventHandlerFrameInput: PageEventHandlerFrameInputClient {
    fn HandleMouseMoveForMiddleClickAutoscroll(&self, event: &WebMouseEvent);
    fn HandleMouseReleaseForMiddleClickAutoscroll(&self, middle_button: bool);
    fn StartMiddleClickAutoscroll(
        &self,
        scrollable: Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>,
        position: interaction_input::public::common::input::web_pointer_properties::PointF,
        screen_position: interaction_input::public::common::input::web_pointer_properties::PointF,
    );
}
/// Source ChromeClient, AnchorElementInteractionTracker and MenuSafeTriangle
/// calls remain synchronous, including calls made after a listener reenters.
pub trait PageEventHandlerFrameChrome {
    fn WillDispatchPointerDown(&self, target: &EventTargetRef);
    fn DidDispatchMouseDown(&self, target: &EventTargetRef);
    fn MouseDidMoveOverElement(
        &self,
        location: &HitTestLocation,
        result: &HitTestResult,
    );
    fn ClearToolTip(&self);
    fn AnchorTrackerOnMouseMove(&self, event: &WebMouseEvent);
    fn RecheckMenuSafeTriangle(&self);
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &HitTestResult);
    fn CursorUpdateTimerFired(&self);
}
pub struct PageEventHandlerFrameServices<'scope> {
    pub domain: Option<Rc<dyn PageEventHandlerFrameDomain + 'scope>>,
    pub registry: Option<Rc<dyn PageEventHandlerFrameRegistry<'scope> + 'scope>>,
    pub input: Option<Rc<dyn PageEventHandlerFrameInput + 'scope>>,
    pub chrome: Option<Rc<dyn PageEventHandlerFrameChrome + 'scope>>,
}
pub struct PageEventHandlerFrame<'scope> {
    domain: Rc<dyn PageEventHandlerFrameDomain + 'scope>,
    registry: Weak<dyn PageEventHandlerFrameRegistry<'scope> + 'scope>,
    input: Rc<dyn PageEventHandlerFrameInput + 'scope>,
    chrome: Rc<dyn PageEventHandlerFrameChrome + 'scope>,
    hit: PageEventHandlerHitTest<'scope>,
    nodes: Rc<PageEventHandlerNodes>,
    document: InteractionDocument,
    /// The frame's own EventHandler (its EventHandlingUnit entry).
    handler: Rc<EventHandler>,
    self_: Weak<Self>,
}
impl<'scope> PageEventHandlerFrame<'scope> {
    /// The frame's LocalFrame for one input, over the frame's own
    /// EventHandler; every leaf is required.
    pub fn Assemble(
        services: PageEventHandlerFrameServices<'scope>,
        hit: PageEventHandlerHitTest<'scope>,
        nodes: Rc<PageEventHandlerNodes>,
        document: InteractionDocument,
        handler: Rc<EventHandler>,
    ) -> Result<Rc<Self>, RequiredEventHandlerPort> {
        let domain = services
            .domain
            .ok_or(RequiredEventHandlerPort::FrameDomain)?;
        let registry = services
            .registry
            .ok_or(RequiredEventHandlerPort::FrameRegistry)?;
        let input = services.input.ok_or(RequiredEventHandlerPort::FrameInput)?;
        let chrome = services
            .chrome
            .ok_or(RequiredEventHandlerPort::FrameChrome)?;
        assert!(Rc::ptr_eq(&document, &nodes.Targets().DocumentOwner()));
        let frame = Rc::new_cyclic(|self_| Self {
            domain,
            registry: Rc::downgrade(&registry),
            input,
            chrome,
            hit,
            nodes,
            document,
            handler,
            self_: self_.clone(),
        });
        Ok(frame)
    }
    fn Frame(
        &self,
        identity: &Rc<()>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        if Rc::ptr_eq(identity, &self.domain.Identity()) {
            Some(self.self_.upgrade().expect("live frame binding"))
        } else {
            self.registry
                .upgrade()
                .expect("interaction binder retains the frame registry")
                .FrameForIdentity(identity)
        }
    }
    fn Subframe(&self, node: Option<&NodeRef>) -> PageEventHandlerSubframe {
        let Some(target) = node.and_then(|node| {
            self.registry
                .upgrade()
                .expect("interaction binder retains the frame registry")
                .EventTarget(node)
        }) else {
            return PageEventHandlerSubframe::None;
        };
        self.domain.SubframeForTarget(&target)
    }
}
impl<'scope> EventHandlerFrame<'scope>
    for PageEventHandlerFrame<'scope>
{
    fn Identity(&self) -> Rc<()> {
        self.domain.Identity()
    }
    fn FrameForIdentity(
        &self,
        identity: &Rc<()>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.Frame(identity)
    }
    fn IsLocalRoot(&self) -> bool {
        Rc::ptr_eq(
            &self.domain.Identity(),
            &self.domain.LocalFrameRootIdentity(),
        )
    }
    fn LocalFrameRoot(
        &self,
    ) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        self.Frame(&self.domain.LocalFrameRootIdentity())
            .expect("assembly registers the source LocalFrameRoot binding")
    }
    fn Handler(&self) -> Rc<EventHandler> {
        self.handler.clone()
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
        node: &NodeRef,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        let registry = self
            .registry
            .upgrade()
            .expect("interaction binder retains the frame registry");
        let target = registry.EventTarget(node)?;
        let identity = self.domain.NodeFrameIdentity(&target)?;
        self.Frame(&identity)
    }
    fn ParentLocalFrame(&self) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        self.Frame(&self.domain.ParentLocalFrameIdentity()?)
    }
    fn OwnerElement(&self) -> Option<NodeRef> {
        let target = self.domain.OwnerElement()?;
        self.registry
            .upgrade()
            .expect("interaction binder retains the frame registry")
            .NodeForTarget(&target)
    }
    fn ContentFrameForOwner(
        &self,
        node: &NodeRef,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(Some(node)) {
            PageEventHandlerSubframe::None | PageEventHandlerSubframe::Remote => None,
            PageEventHandlerSubframe::Local(identity) => self.Frame(&identity),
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
        let id = target.NodeId().expect("focus starting point is a Node");
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        let node = document.FindNodeById(id);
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
    fn HandleMouseMoveForMiddleClickAutoscroll(&self, event: &WebMouseEvent) {
        self.input.HandleMouseMoveForMiddleClickAutoscroll(event);
    }
    fn HandleMouseReleaseForMiddleClickAutoscroll(&self, middle_button: bool) {
        self.input
            .HandleMouseReleaseForMiddleClickAutoscroll(middle_button);
    }
    fn StartMiddleClickAutoscroll(
        &self,
        scrollable: Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>,
        position: interaction_input::public::common::input::web_pointer_properties::PointF,
        screen_position: interaction_input::public::common::input::web_pointer_properties::PointF,
    ) {
        self.input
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
        result: &HitTestResult,
    ) -> (
        Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>,
        bool,
    ) {
        match self.Subframe(result.InnerNode()) {
            PageEventHandlerSubframe::None => (None, false),
            PageEventHandlerSubframe::Remote => (None, true),
            PageEventHandlerSubframe::Local(identity) => (
                Some(
                    self.Frame(&identity)
                        .expect("assembly binds the source local child frame"),
                ),
                false,
            ),
        }
    }
    fn SubframeForTargetNode(
        &self,
        node: Option<&NodeRef>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        match self.Subframe(node) {
            PageEventHandlerSubframe::Local(identity) => Some(
                self.Frame(&identity)
                    .expect("assembly binds the source local child frame"),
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
    fn AnchorTrackerOnMouseMove(&self, event: &WebMouseEvent) {
        self.chrome.AnchorTrackerOnMouseMove(event);
    }
    fn RecheckMenuSafeTriangle(&self) {
        self.chrome.RecheckMenuSafeTriangle();
    }
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &HitTestResult) {
        self.chrome.SelectAndSetCursor(location, result);
    }
    fn CursorUpdateTimerFired(&self) {
        self.chrome.CursorUpdateTimerFired();
    }
    fn UpdateStyleAndLayoutForContextMenu(&self) {
        self.hit.PrepareLifecycleExceptPaint();
    }
}

/// Missing capabilities are rejected while assembling the binding, before an
/// input can alter retained manager state. There are deliberately no defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequiredEventHandlerPort {
    ScrollControls,
    HitTestGeometry,
    HitTestLifecycle,
    FrameCoordinates,
    HoverActiveState,
    FrameDomain,
    FrameRegistry,
    FrameInput,
    FrameChrome,
    ChromeClient,
    Cursor,
    ActiveIntervalTimer,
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
        Rc::ptr_eq(node.DocumentOwner(), &self.targets.DocumentOwner())
    }
    pub fn NodeForId(&self, id: u64) -> Option<NodeRef> {
        match self.geometry.EventHandlerHitTestNode(id) {
            Ok(node) => node,
            // No resident layout yet: the node has no LayoutObject to root.
            Err(_) => interaction_hit_testing::core::dom::node::Node::ForId(
                &self.targets.DocumentOwner(),
                id,
                None,
                interaction_hit_testing::core::dom::node::NodeContext::new(None, None),
            )
            .map(Rc::new),
        }
    }
    pub fn NodeForTarget(&self, target: &EventTargetRef) -> Option<NodeRef> {
        let id = self.targets.NodeId(target)?;
        if id == 0 {
            return None;
        }
        self.NodeForId(id)
    }
    pub fn EventTarget(&self, node: &NodeRef) -> Option<EventTargetRef> {
        if !self.OwnsNode(node) {
            return None;
        }
        self.targets.ResolveTarget(node.DOMNodeId()?)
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
pub trait PageEventHandlerHoverState {
    fn UpdateHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        node: Option<NodeRef>,
    );
}

/// EventHandler hit testing over Page's call-scoped resident Layout/Paint
/// query. Source: core/input/event_handler.h:282-288; event_handler.cc:
/// 371-451,888-891,2633-2674; core/dom/document.cc:5407-5443;
/// core/input/event_handling_util.cc:25-45,92-100.
pub struct PageEventHandlerHitTest<'scope> {
    geometry: Rc<dyn PagePointerGeometry>,
    lifecycle: Rc<dyn PageEventHandlerHitTestLifecycle + 'scope>,
    coordinates: Rc<dyn PageEventHandlerCoordinates + 'scope>,
    hover: Rc<dyn PageEventHandlerHoverState + 'scope>,
    controls: Rc<PagePointerScrollControlOwners>,
}
impl<'scope> PageEventHandlerHitTest<'scope> {
    pub fn new(
        geometry: Option<Rc<dyn PagePointerGeometry>>,
        lifecycle: Option<Rc<dyn PageEventHandlerHitTestLifecycle + 'scope>>,
        coordinates: Option<Rc<dyn PageEventHandlerCoordinates + 'scope>>,
        hover: Option<Rc<dyn PageEventHandlerHoverState + 'scope>>,
        controls: Option<Rc<PagePointerScrollControlOwners>>,
    ) -> Result<Self, RequiredEventHandlerPort> {
        Ok(Self {
            geometry: geometry.ok_or(RequiredEventHandlerPort::HitTestGeometry)?,
            lifecycle: lifecycle.ok_or(RequiredEventHandlerPort::HitTestLifecycle)?,
            coordinates: coordinates.ok_or(RequiredEventHandlerPort::FrameCoordinates)?,
            hover: hover.ok_or(RequiredEventHandlerPort::HoverActiveState)?,
            controls: controls.ok_or(RequiredEventHandlerPort::ScrollControls)?,
        })
    }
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
impl EventHandlerHitTest for PageEventHandlerHitTest<'_> {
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
        let Some(id) = node.DOMNodeId() else {
            return location.clone();
        };
        match self.geometry.EventHandlerAbsoluteToLocalPoint(id, location) {
            Ok(point) => point,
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
        self.controls.EnclosingLayerScrollableArea(node.DOMNodeId()?)
    }
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> gfx::Point {
        let converted = self
            .coordinates
            .ConvertPointFromRootFrame(gfx::PointF::new(point.x() as f32, point.y() as f32));
        gfx::Point::new(converted.x().round() as i32, converted.y().round() as i32)
    }
    fn UpdateHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        node: Option<NodeRef>,
    ) {
        self.hover
            .UpdateHoverActiveState(active, update_active_chain, node);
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
    fn PerformMouseEventHitTest(
        &self,
        hit_type: u32,
        location: &HitTestLocation,
        _event: &WebMouseEvent,
    ) -> HitTestResult {
        if !self.HasContentLayoutObject() || !self.HasView() || !self.DidFirstLayout() {
            return self.NewResult(
                hit_type,
                &HitTestLocation::FromPointF(gfx::PointF::default()),
            );
        }
        let result = self.Query(location, hit_type, false);
        if hit_type & RequestType::kReadOnly as u32 == 0 {
            self.UpdateHoverActiveState(
                hit_type & RequestType::kActive as u32 != 0,
                hit_type & RequestType::kMove as u32 == 0,
                result.InnerPossiblyPseudoElement().cloned(),
            );
        }
        result
    }
}
