/*
 * Copyright (C) 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc. All rights
 * reserved.
 * Copyright (C) 2006 Alexey Proskuryakov (ap@webkit.org)
 * Copyright (C) 2012 Digia Plc. and/or its subsidiary(-ies)
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/event_handler.h:77-101,111-124,131-140,155-169,172-177,207-214,222-233,237-245,249,253-261,268-276,282-288,301-305,316-321,326-328,349,351,355,375-402,406-415,424-461,467-489
// Source: third_party/blink/renderer/core/input/event_handler.cc:144-152,196-216,269-351,371-451,856-1356,1525-1553,1563-1652,1658-1668,1678-1687,1751-1775,2184-2223,2384-2412,2418-2493,2504-2698
// Selected: manager construction/identity and clearing, resident hit testing,
// mouse/pointer dispatch and capture, keyboard/focus forwarding and text input.
// Gesture root routing and targeting are translated in event_handler_gesture.rs
// (event_handler.cc:1689-1749,1782-2182).
// Nonlocated context-menu placement is translated in
// event_handler_nonlocated_context_menu.rs (event_handler.cc:153-165,2226-2382).
// Scroll-owned definitions remain in interaction_scrolling's EventHandler
// slice. Drag/drop, cursor selection, and their helpers (event_handler.cc:167-194,
// 218-268,477-854,1358-1523,1555-1561,1654-1656,1778-1780,2224,
// 2495-2502) are explicitly outside this slice.
// Composition is owned by InputMethodController, not EventHandler: no second
// composition state or dispatch algorithm is introduced here.
// Ports project the existing manager, DOM and resident hit-result owners.
// They must not materialize another interaction tree or schedule deferred
// replacements for synchronous source calls. Interior mutability at the live
// owners allows listeners to synchronously reenter EventHandler.

#![allow(non_snake_case, non_camel_case_types)]

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use interaction_event_dispatch::core::dom::events::event::{EventRef, EventTargetRef};
use interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef;
use interaction_event_dispatch::core::events::mouse_event::MouseEvent;
use interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef;
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_hit_testing::core::layout::hit_test_request::RequestType;
use interaction_hit_testing::frame::{
    FrameScheduler, FrameTaskHandle, FrameTaskType, InteractionFrameId,
};
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::pointer_id::PointerId;
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use interaction_input::public::common::input::web_pointer_event::WebPointerEvent;
use interaction_input::public::common::input::web_pointer_properties::Button;
use interaction_scrolling::core::input::event_handler::EventHandlerScrollRouting;
use interaction_scrolling::core::input::scroll_manager::{
    ResizeScrollableArea, ResizeScrollableAreaRef, ScrollManager,
};

/// Blink's Node (Member<Node>, Member<Element>) as EventHandler holds it:
/// interaction_hit_testing's concrete node over the live DOM owner.

/// Blink's HitTestResult (core/layout/hit_test_result.h), the result every
/// EventHandler hit test returns.
pub type HitTestResult =
    interaction_hit_testing::core::layout::hit_test_result::HitTestResult<'static, ()>;

/// Node identity (Blink compares Member<Node> pointers).
pub fn SameNode(a: &dom::Node, b: &dom::Node) -> bool {
    a == b
}
fn SameOptionalNode(a: Option<&dom::Node>, b: Option<&dom::Node>) -> bool {
    a == b
}
/// The live Document a node is read from (Node::GetDocument).
pub type NodeDocument = Rc<std::cell::RefCell<dom::DOM>>;
fn ReadNode<T>(
    document: &NodeDocument,
    node: dom::Node,
    read: impl FnOnce(&dom::Document, usize) -> T,
) -> Option<T> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let index = node.Index(document)?;
    Some(read(document, index))
}
// The Node and Document facts EventHandler reads (event_handler.cc:144-152,
// 196-216,1642-1648,2655-2660; node.cc:3018-3033), read from the live DOM.
fn NodeHasParent(document: &NodeDocument, node: dom::Node) -> bool {
    ReadNode(document, node, |d, i| d.Node(i).Parent().is_some()).unwrap_or(false)
}
fn IsShadowRootWithInputHost(document: &NodeDocument, node: dom::Node) -> bool {
    ReadNode(document, node, |d, i| {
        d.ShadowHost(i)
            .is_some_and(|host| d.Node(host).IsHTMLElement("input"))
    })
    .unwrap_or(false)
}
fn IsElementWithTitle(document: &NodeDocument, node: dom::Node) -> bool {
    ReadNode(document, node, |d, i| {
        d.HitTestElementKind(i).is_some() && d.ElementTitleForHitTest(i).is_some()
    })
    .unwrap_or(false)
}
fn IsSVGUseElement(document: &NodeDocument, node: dom::Node) -> bool {
    ReadNode(document, node, |d, i| {
        d.Node(i)
            .IsElement("use", dom::persistent_document::DOMNamespace::kSVG)
    })
    .unwrap_or(false)
}
fn ContainingShadowRootHasSVGUseHost(document: &NodeDocument, node: dom::Node) -> bool {
    ReadNode(document, node, |d, i| {
        d.OwnerShadowHost(i).is_some_and(|host| {
            d.Node(host)
                .IsElement("use", dom::persistent_document::DOMNamespace::kSVG)
        })
    })
    .unwrap_or(false)
}
fn StatePreservingAtomicMoveInProgress(document: &NodeDocument, node: dom::Node) -> bool {
    ReadNode(document, node, |d, _| d.StatePreservingAtomicMoveInProgress()).unwrap_or(false)
}
// Source: node.cc:3018-3033 (Node::EnclosingLinkEventParentOrSelf).
fn EnclosingLinkEventParentOrSelf(document: &NodeDocument, node: dom::Node) -> Option<dom::Element> {
    ReadNode(document, node, |d, i| {
        d.EnclosingLinkEventParentOrSelf(i)
            .and_then(|link| d.ElementHandle(link))
    })
    .flatten()
}
fn DomNodeId(node: &dom::Node) -> i32 {
    Some(node.Id())
        .map_or(0, |id| i32::try_from(id).expect("DOMNodeId must fit Chromium's source integer"))
}

// Source: event_handler.cc:1120-1122,1140-1142,1199-1202,1298-1301,2547-2577;
// pointer_event_manager.cc:884-898; gesture_manager.cc HandleGestureTap.
// Blink's Scrollbar as EventHandler, PointerEventManager and GestureManager
// call it.
// Kept: upward facet (the input managers -> the frame's Scrollbar owners in
// the facade's scrolling unit), one for its one implementing type.
pub trait Scrollbar {
    fn HandlePointerEvent(&self, event: &WebPointerEvent) -> bool;
    fn HandleGestureTapOrPress(
        &self,
        event: &interaction_input::public::common::input::web_gesture_event::WebGestureEvent,
    ) -> bool;
    fn Pressed(&self) -> bool;
    fn ThumbPressed(&self) -> bool;
    fn Enabled(&self) -> bool;
    fn MouseDown(&self, event: &WebMouseEvent);
    fn MouseUp(&self, event: &WebMouseEvent);
    fn MouseMoved(&self, event: &WebMouseEvent);
    fn MouseEntered(&self);
    fn MouseExited(&self);
}

// Source: event_handler.cc:2184-2223. The located context-menu transaction
// over the EventHandler and its input turn. Hit results retain the original
// target.
pub fn SendLocatedContextMenu(
    source: &LocatedContextMenu<'_, '_>,
    event: &WebMouseEvent,
    override_target: Option<dom::Node>,
) -> WebInputEventResult {
    if !source.HasView() {
        return WebInputEventResult::kNotHandled;
    }
    source.ReleaseMousePress();
    source.LastScrollbarMouseUp(event);
    let hit = source.HitTestContextMenu(event);
    source.UpdateStyleAndLayoutForContextMenu();
    source.DispatchContextMenuEvent(
        override_target.or_else(|| source.InnerPossiblyPseudoElement(&hit)),
        event,
    )
}

/// EventHandler::HandleMouseReleaseEvent, cc:1302-1317. The retained scrollbar
/// is the press/hover owner, even when the release hit is elsewhere. Both the
/// full handler and the production binder execute this source branch.
pub fn HandleLastScrollbarMouseUp(
    state: &EventHandlerCursorState,
    event: &WebMouseEvent,
    invalidate_click: impl FnOnce(),
    release_mouse_capture: impl FnOnce(),
) -> bool {
    let Some(scrollbar) = state.LastScrollbarUnderMouse() else {
        return false;
    };
    invalidate_click();
    scrollbar.MouseUp(event);
    if MouseEvent::WebInputEventModifiersToButtons(event.GetModifiers() as u32) == 0 {
        release_mouse_capture();
    }
    true
}

// Source: event_handler.cc:2541-2563. Keep the press owner's identity and
// widget-capture transition shared by the complete handler and native binder.
pub fn PassMousePressToScrollbar(
    state: &EventHandlerCursorState,
    scrollbar: Option<Rc<dyn Scrollbar>>,
    event: &WebMouseEvent,
    capture_mouse_to_widget: impl FnOnce(bool),
) -> bool {
    if state
        .LastScrollbarUnderMouse()
        .is_some_and(|last| last.Pressed())
    {
        return false;
    }
    state.UpdateLastScrollbarUnderMouse(scrollbar.clone(), true);
    let Some(scrollbar) = scrollbar else {
        return false;
    };
    if !scrollbar.Enabled() {
        return false;
    }
    scrollbar.MouseDown(event);
    if scrollbar.ThumbPressed() {
        capture_mouse_to_widget(true);
    }
    true
}

// Source: event_handler.cc:1105-1123,1138-1143. A lost native release must
// clear drag/capture before the saved scrollbar receives another move.
pub fn ResetMouseMoveWithNoButton(
    state: &EventHandlerCursorState,
    event: &WebMouseEvent,
    clear_drag: impl FnOnce(),
    release_capture: impl FnOnce(),
) {
    if event.pointer_properties.button == Button::kNoButton
        && event.GetModifiers() & WebInputEvent::kRelativeMotionEvent == 0
    {
        clear_drag();
        state.ClearMouseCapture();
        release_capture();
        if let Some(scrollbar) = state.LastScrollbarUnderMouse() {
            if scrollbar.Pressed() {
                scrollbar.MouseUp(event);
            }
        }
    }
}
pub fn HandleLastScrollbarMouseMove(
    state: &EventHandlerCursorState,
    event: &WebMouseEvent,
    mouse_pressed: bool,
) -> bool {
    if let Some(scrollbar) = state.LastScrollbarUnderMouse() {
        if mouse_pressed {
            scrollbar.MouseMoved(event);
            return true;
        }
    }
    false
}

/// Source: event_handler.h:441-443 (HeapTaskRunnerTimer<EventHandler>
// hover_timer_, cursor_update_timer_, active_interval_timer_);
// event_handler.cc:273-276,299-302,327-330,2384-2403; platform/timer.h
// TaskRunnerTimer (StartOneShot cancels the pending task; the timer keeps
// its TaskHandle). The timers post on the frame's FrameScheduler
// (LocalFrame::GetTaskRunner(TaskType::kUserInteraction)): the scheduler
// holds only the cancellable handle, the due task comes back as
// `InteractionMutation::RunTask(handle)` and the timer itself keeps the body
// ([`EventHandlerTimers::TakeTask`]). No clock or event pump is owned by the
// translated EventHandler.

/// One of EventHandler's three task-runner timers, constructed once with the
/// frame's EventHandler owners. Stopping or restarting it advances the
/// retained generation, so a delivery posted before is discarded.
pub struct EventHandlerTimer {
    scheduler: Rc<dyn FrameScheduler>,
    frame: InteractionFrameId,
    kind: EventHandlerTimerKind,
    state: Rc<EventHandlerState>,
    frame_identity: Rc<()>,
    /// TaskRunnerTimer's pending TaskHandle and the task it fires.
    pending: RefCell<Option<(FrameTaskHandle, EventHandlerTimerTask)>>,
}
impl EventHandlerTimer {
    pub fn new(
        scheduler: Rc<dyn FrameScheduler>,
        frame: InteractionFrameId,
        kind: EventHandlerTimerKind,
        state: Rc<EventHandlerState>,
        frame_identity: Rc<()>,
    ) -> Rc<Self> {
        Rc::new(Self {
            scheduler,
            frame,
            kind,
            state,
            frame_identity,
            pending: RefCell::new(None),
        })
    }
    /// TaskHandle::Cancel of the pending task, if any.
    fn CancelPending(&self) {
        let pending = self.pending.borrow_mut().take();
        if let Some((handle, _)) = pending {
            self.scheduler.CancelTask(self.frame, handle);
        }
    }
    pub fn Stop(&self) {
        self.state.InvalidateTimer(self.kind);
        self.CancelPending();
    }
    pub fn IsActive(&self) -> bool {
        self.pending.borrow().is_some()
    }
    fn StartOneShot(&self, delay: std::time::Duration) {
        self.CancelPending();
        let task = self
            .state
            .NextTimerTask(self.frame_identity.clone(), self.kind);
        // A frame that left its Page has no task runner: the timer stays
        // inactive, as the task would die with the frame's queues.
        if let Ok(handle) =
            self.scheduler
                .PostDelayedTask(self.frame, FrameTaskType::UserInteraction, delay)
        {
            *self.pending.borrow_mut() = Some((handle, task));
        }
    }
    pub fn StartOneShotMilliseconds(&self, milliseconds: u32) {
        self.StartOneShot(std::time::Duration::from_millis(milliseconds.into()));
    }
    pub fn StartOneShotMicroseconds(&self, microseconds: u64) {
        self.StartOneShot(std::time::Duration::from_micros(microseconds));
    }
    /// The task the scheduler fired under `handle`, once; the timer is no
    /// longer active (TaskRunnerTimer::RunInternal).
    fn TakeTask(&self, handle: FrameTaskHandle) -> Option<EventHandlerTimerTask> {
        let mut pending = self.pending.borrow_mut();
        if pending.as_ref().is_some_and(|(posted, _)| *posted == handle) {
            return pending.take().map(|(_, task)| task);
        }
        None
    }
}

/// EventHandler's timers in member order (event_handler.cc:273-276,299-302),
/// constructed once per frame Document by the EventHandlingUnit over the
/// frame's FrameScheduler.
pub struct EventHandlerTimers {
    pub hover: Rc<EventHandlerTimer>,
    pub cursor_update: Rc<EventHandlerTimer>,
    pub active_interval: Rc<EventHandlerTimer>,
}
impl EventHandlerTimers {
    pub fn new(
        scheduler: Rc<dyn FrameScheduler>,
        frame: InteractionFrameId,
        state: &Rc<EventHandlerState>,
        frame_identity: &Rc<()>,
    ) -> Self {
        let timer = |kind| {
            EventHandlerTimer::new(
                scheduler.clone(),
                frame,
                kind,
                state.clone(),
                frame_identity.clone(),
            )
        };
        Self {
            hover: timer(EventHandlerTimerKind::Hover),
            cursor_update: timer(EventHandlerTimerKind::CursorUpdate),
            active_interval: timer(EventHandlerTimerKind::ActiveInterval),
        }
    }
    /// The timer task the frame's FrameScheduler fired under `handle`, when
    /// it is one of these timers' pending task.
    pub fn TakeTask(&self, handle: FrameTaskHandle) -> Option<EventHandlerTimerTask> {
        [&self.hover, &self.cursor_update, &self.active_interval]
            .into_iter()
            .find_map(|timer| timer.TakeTask(handle))
    }
    /// EventHandler::Clear's timer stops (event_handler.cc:328-330).
    pub fn StopAll(&self) {
        self.hover.Stop();
        self.cursor_update.Stop();
        self.active_interval.Stop();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventHandlerTimerKind {
    Hover,
    CursorUpdate,
    ActiveInterval,
}
impl EventHandlerTimerKind {
    fn Index(self) -> usize {
        match self {
            Self::Hover => 0,
            Self::CursorUpdate => 1,
            Self::ActiveInterval => 2,
        }
    }
}
/// Task-runner delivery carries identity, never a borrowed handler or frame.
/// The generation belongs to the retained source owner, not the event pump.
#[derive(Clone)]
pub struct EventHandlerTimerTask {
    pub frame_identity: Rc<()>,
    pub kind: EventHandlerTimerKind,
    pub generation: u64,
}

// Source: event_handler.cc:269-302: EventHandler's members, in the order its
// constructor creates them. The frame's binding supplies each manager bound
// to the frame's retained state; the timers are the frame's own, constructed
// once (EventHandlerTimers).
// The managers (selection, mouse, keyboard, pointer with its touch manager,
// gesture, and EventHandler's gesture-targeting leaves) are the frame's own,
// constructed on first binding ([`EventHandlerManagers`]);
// each call takes the input's turn.
pub struct EventHandlerMembers<'a> {
    pub frame_identity: Rc<()>,
    pub timers: Rc<EventHandlerTimers>,
    pub scroll_manager: Rc<ScrollManager>,
    /// EventHandler's scroll slice (interaction_scrolling), which owns
    /// mouse_wheel_event_manager_ over the same ScrollManager.
    pub scroll_routing: Rc<EventHandlerScrollRouting>,
    pub managers: &'a EventHandlerManagers,
}

/// EventHandler's manager members (`event_handler_managers`).
pub use super::event_handler_managers::{
    EventHandlerManagers, FrameGestureManager, FrameGestureTargeting,
    FrameKeyboardEventManager, FrameMouseEventManager, FramePointerEventManager,
    FrameSelectionController,
};

// EventHandler holds no EventHandlerRegistry: it reaches the frame's through
// frame_->GetEventHandlerRegistry() (`EventHandlerFrame::
// GetEventHandlerRegistry`), as event_handler.cc does.
// ScrollManager::SetResizeScrollableArea takes the PaintLayer's
// ScrollableArea (scroll_manager.cc:366-372); the hit node's enclosing layer
// resizer (PointerResizeArea, the LayoutBox's PaintLayerScrollableArea).
struct ResizeArea(Rc<dyn super::pointer_event_manager::PointerResizeArea>);
struct ResizeTransform(gfx::Transform);
impl super::pointer_event_manager::PointerResizeTransform for ResizeTransform {
    fn Transform(&self) -> &gfx::Transform {
        &self.0
    }
}
impl ResizeScrollableArea for ResizeArea {
    fn InResizeMode(&self) -> bool {
        self.0.InResizeMode()
    }
    fn SetInResizeMode(&self, value: bool) {
        self.0.SetInResizeMode(value);
    }
    fn Resize(&self, position: gfx::Point, transform: &gfx::Transform) {
        self.0.Resize(
            gfx::PointF::new(position.x() as f32, position.y() as f32),
            &ResizeTransform(transform.clone()),
        );
    }
    fn InitializeResizeTransform(&self, position: gfx::Point) -> gfx::Transform {
        self.0
            .InitializeResizeTransform(gfx::PointF::new(
                position.x() as f32,
                position.y() as f32,
            ))
            .Transform()
            .clone()
    }
}

// Source: event_handler.cc:2504-2535. TextEvent's concrete source type and
// TextEventInputType stay with their event/editor owners. This port creates
// the original event and synchronously dispatches it, retaining EventRef's
// underlying-event identity across listener reentry.
// Kept: upward facet (EventHandler -> InputMethodController in the facade's editing unit). The one facet of its implementing type.
pub trait EventHandlerTextInput {
    type InputType;
    fn EventTargetNodeForDocument(&self) -> Option<EventTargetRef>;
    fn CreateTextEvent(&self, text: &[u16], input_type: Self::InputType) -> EventRef;
    fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef);
    fn EditorHandleTextEvent(&self, event: &EventRef) -> bool;
}

// Source: event_handler.cc:2504-2530. Shared by the complete handler and the
// Editor's call-scoped text-input edge; the original EventRef is dispatched.
pub fn HandleTextInputEvent<T: EventHandlerTextInput>(
    text: &[u16],
    underlying_event: Option<EventRef>,
    input_type: T::InputType,
    text_input: &T,
) -> bool {
    if let Some(event) = underlying_event.as_ref() {
        let event = event.borrow();
        debug_assert!(!event.IsKeyboardEvent() || event.BaseEvent().r#type() == "keypress");
    }
    let target = if let Some(event) = underlying_event.as_ref() {
        event.borrow().BaseEvent().RawTarget()
    } else {
        text_input.EventTargetNodeForDocument()
    };
    let Some(target) = target else {
        return false;
    };
    let event = text_input.CreateTextEvent(text, input_type);
    event
        .borrow_mut()
        .BaseEventMut()
        .SetUnderlyingEvent(underlying_event);
    text_input.DispatchEvent(&target, &event);
    let event = event.borrow();
    event.BaseEvent().DefaultHandled() || event.BaseEvent().defaultPrevented()
}

// Source: event_handler.cc:2532-2535. The Page default-action edge and the
// complete EventHandler use the same source default-handled transition.
pub fn DefaultTextInputEventHandler<T: EventHandlerTextInput>(event: &EventRef, text_input: &T) {
    if text_input.EditorHandleTextEvent(event) {
        event.borrow_mut().BaseEventMut().SetDefaultHandled();
    }
}

// Source: event_handler.cc:371-451. The readiness port describes the live
// LayoutView, not a copied fragment tree. Lifecycle preparation is supplied
// synchronously by Page at the source HitTest call, before the borrowed query.
// Kept: upward facet (EventHandler -> the frame's resident hit test, implemented by the facade). The one facet of its implementing type (EventHandlerFrame::HitTesting lends it).
pub trait EventHandlerHitTest {
    fn HasContentLayoutObject(&self) -> bool;
    fn HasView(&self) -> bool;
    fn DidFirstLayout(&self) -> bool;
    fn LifecycleUpdatesActive(&self) -> bool;
    fn HitTest(&self, location: &HitTestLocation, result: &mut HitTestResult, no_lifecycle_update: bool);
    // event_handler.cc:2654-2657. SetNodeAndPosition needs the capture
    // target and its local point from the same resident LayoutView.
    fn CapturedHit(
        &self,
        node: dom::Node,
        point: foundation::PhysicalOffset,
    ) -> Option<(interaction_hit_testing::core::layout::hit_test_result::HitTestNode, foundation::PhysicalOffset)>;
    // HitTestResult::GetScrollbar names the LayoutObject's Scrollbar; these
    // project it to and from the frame's retained scrollbar controller, which
    // owns its press and hover state.
    fn Scrollbar(&self, result: &HitTestResult) -> Option<Rc<dyn Scrollbar>>;
    fn HitTestScrollbar(
        &self,
        scrollbar: &Rc<dyn Scrollbar>,
    ) -> Option<interaction_hit_testing::core::layout::hit_test_result::ScrollbarRef>;
    // Source: event_handler.cc:992-995: the node's LayoutObject's
    // EnclosingLayer()'s ScrollableArea, for its resize control.
    fn EnclosingLayerResizer(
        &self,
        node: &dom::Node,
    ) -> Option<Rc<dyn super::pointer_event_manager::PointerResizeArea>>;
    // LocalFrameView::ConvertFromRootFrame(gfx::Point).
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> gfx::Point;
    fn ConvertLocationToRoot(
        &self,
        location: &HitTestLocation,
        visual_overflow: bool,
    ) -> HitTestLocation;
    fn ConvertLocationFromRoot(&self, location: &HitTestLocation) -> HitTestLocation;
    fn ViewportToFrame(&self, location: &HitTestLocation) -> HitTestLocation;
    fn ContentPointFromRootFrame(&self, event: &WebMouseEvent) -> HitTestLocation;
    // Source: event_handler.cc:888-891. Unlike ContentPointFromRootFrame's
    // fractional conversion followed by rounding, mouse press saves a point
    // floored in root coordinates before ConvertFromRootFrame.
    fn DocumentPointForMousePress(&self, event: &WebMouseEvent) -> HitTestLocation;
    // Source: event_handler.cc:1002-1003: this is the existing frame hit-test
    // helper, not a second Document::PerformMouseEventHitTest invocation.
    fn HitTestResultInFrame(&self, hit_type: u32, location: &HitTestLocation) -> HitTestResult;
}

// Source: event_handler.cc:899-930,960-967,1002-1028,1047-1060,1102-1133,
// 1208-1245,1280-1286,1319-1339,1563-1640,2615-2631,2680-2690.
// Frame identity and existing EventHandler handles are retained. These ports
// do not expose mutable DOM/Layout storage or perform hit traversal policy.
// Kept: upward facet (EventHandler -> LocalFrame, implemented by the facade's frame binding). The one facet of its implementing type.
pub trait EventHandlerFrame<'scope> {
    /// Stable LocalFrame identity shared across call-scoped projections.
    fn Identity(&self) -> Rc<()>;
    fn IsLocalRoot(&self) -> bool;
    /// LocalFrameRoot(), bound to the input's turn.
    fn LocalFrameRoot(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Rc<dyn EventHandlerFrame<'scope> + 'scope>;
    fn Handler(&self) -> Rc<EventHandler>;
    /// LocalFrame::GetEventHandlerRegistry (local_frame.h): the registry
    /// the frame's owner constructed with it.
    fn GetEventHandlerRegistry(
        &self,
    ) -> &Rc<crate::core::frame::event_handler_registry::EventHandlerRegistryTargets>;
    fn HitTesting(&self) -> &dyn EventHandlerHitTest;
    /// frame->GetDocument(): the live DOM owner its nodes are read from.
    fn Document(&self) -> NodeDocument;
    fn HasPage(&self) -> bool;
    fn IsAttached(&self) -> bool;
    fn IsOutermostMainFrame(&self) -> bool;
    fn IsDescendantOf(&self, frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>) -> bool;
    /// node.GetDocument().GetFrame() for a node of any local frame.
    fn NodeFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &dom::Node,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    /// DynamicTo<LocalFrame>(Tree().Parent()).
    fn ParentLocalFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    /// DeprecatedLocalOwner(): the frame's owner element in its parent.
    fn OwnerElement(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<dom::Node>;
    /// DynamicTo<LocalFrame>(To<HTMLFrameOwnerElement>(node).ContentFrame()).
    fn ContentFrameForOwner(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: &dom::Node,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    /// The contact area for this frame, in layout coordinates
    /// (event_handler.cc:1706-1749).
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> foundation::PhysicalSize;
    fn HasClient(&self) -> bool;
    fn SetMouseCapture(&self, capture: bool);
    fn SetSequentialFocusNavigationStartingPoint(&self, node: dom::Node);
    /// The EventTarget dispatch names for one of this frame's nodes.
    fn EventTarget(&self, node: &dom::Node) -> Option<EventTargetRef>;
    fn ShouldDiscardEventTargetingFrame(&self, event: &WebMouseEvent) -> bool;
    fn ShouldDiscardGestureEventTargetingFrame(
        &self,
        event: &interaction_input::public::common::input::web_gesture_event::WebGestureEvent,
    ) -> bool;
    fn NotifyUserActivation(&self);
    fn MiddleClickAutoscrollEnabled(&self) -> bool;
    fn HandleMouseMoveForMiddleClickAutoscroll(&self, event: &WebMouseEvent);
    fn HandleMouseReleaseForMiddleClickAutoscroll(&self, middle_button: bool);
    /// Page::GetAutoscrollController()->StartMiddleClickAutoscroll(frame_,
    /// scrollable, position in root frame, screen position)
    /// (event_handler.cc:361-366).
    fn StartMiddleClickAutoscroll(
        &self,
        scrollable: Rc<dyn interaction_autoscroll::AutoscrollLayout>,
        position: interaction_input::public::common::input::web_pointer_properties::PointF,
        screen_position: interaction_input::public::common::input::web_pointer_properties::PointF,
    );
    fn SetCaretBlinkingSuspended(&self, suspended: bool);
    fn FiresTouchEvents(&self, from_touch: bool) -> InputDeviceCapabilitiesRef;
    fn WillDispatchPointerDown(&self, node: dom::Node);
    fn DidDispatchMouseDown(&self, node: dom::Node);
    /// event_handling_util::SubframeForHitTestResult, and whether the hit
    /// names a remote frame.
    fn TargetSubframe(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &HitTestResult,
    ) -> (Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>, bool);
    // LocalFrameFromTargetNode (event_handler.cc:1357-1370) follows the
    // DOM owner even if layout changed during the preceding dragenter.
    fn LocalFrameFromTargetNode(&self, target: &EventTargetRef) -> Option<Rc<()>>;
    fn SubframeForTargetNode(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        node: Option<&dom::Node>,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    fn MouseDidMoveOverElement(&self, location: &HitTestLocation, result: &HitTestResult);
    fn ClearToolTip(&self);
    fn SelectAndSetCursor(&self, location: &HitTestLocation, result: &HitTestResult);
    fn UpdateStyleAndLayoutForContextMenu(&self);
    fn CursorUpdateTimerFired(&self);
}

// Source: event_handler.cc:144-152.
fn ShouldRefetchEventTarget(result: &HitTestResult) -> bool {
    let (Some(node), Some(context)) = (result.InnerNode().copied(), result.InnerNodeDocument()) else {
        return true;
    };
    if !NodeHasParent(&context.document, node) {
        return true;
    }
    IsShadowRootWithInputHost(&context.document, node)
}

// Source: event_handler.cc:196-216.
fn HasTitleAndNotSVGUseElement(result: &HitTestResult) -> bool {
    let (Some(node), Some(context)) = (result.InnerNode().copied(), result.InnerNodeDocument()) else {
        return false;
    };
    let document = &context.document;
    if !IsElementWithTitle(document, node) {
        return false;
    }
    if IsSVGUseElement(document, node) || ContainingShadowRootHasSVGUseHost(document, node) {
        return false;
    }
    true
}

// EventHandler::HoverTimerFired (event_handler.cc:2418-2436). Timer
// generation and the LocalFrame identity stay with the original handler.
struct HoverTimerFrame<'a, 'scope> {
    handler: &'a EventHandler,
    turn: &'a dyn EventHandlerTurn<'scope>,
}
impl interaction_hover::IHoverTimerFrame for HoverTimerFrame<'_, '_> {
    fn HitTest(
        &self,
        request: &interaction_hit_testing::core::layout::hit_test_result::HitTestResultRequest<'static, ()>,
    ) -> Option<HitTestResult> {
        let frame = self.handler.Frame(self.turn);
        let hit = frame.HitTesting();
        if !hit.HasContentLayoutObject() || !hit.HasView() {
            return None;
        }
        let mouse = self.handler.MouseEventManager();
        let location = hit.ViewportToFrame(&mouse.LastKnownMousePositionInViewport(self.turn));
        let mut result = HitTestResult::new(request, &location);
        hit.HitTest(&location, &mut result, false);
        Some(result)
    }

    fn UpdateHoverActiveState(&self, active: bool, update_chain: bool, target: Option<dom::Node>) {
        self.handler.UpdateDocumentHoverActiveState(self.turn, active, update_chain, target);
    }
}

/// HitTestResult(request, location) for a new EventHandler query.
fn NewHitTestResult(hit_type: u32, location: &HitTestLocation) -> HitTestResult {
    HitTestResult::new(
        &interaction_hit_testing::core::layout::hit_test_result::HitTestResultRequest::new(
            hit_type, None,
        ),
        location,
    )
}

// Source: event_handler.h:424-461,467-489; event_handler.cc:305-325.
// Rc owns exactly the traced source identities. RefCells cover only individual
// source fields and never remain borrowed while dispatching listeners.
//
// The cursor-visible slots are a distinct retained source owner so the Page
// facade and a fully assembled EventHandler can share the same mouse-capture
// and accessibility state. Pointer capture is intentionally not stored here.
pub struct EventHandlerCursorState {
    is_widget_capturing_mouse_events_: Cell<bool>,
    last_scrollbar_under_mouse_: RefCell<Option<Rc<dyn Scrollbar>>>,
    capturing_mouse_events_element_: RefCell<Option<dom::Node>>,
    cursor_accessibility_scale_factor_: Cell<f32>,
    touch_adjustment_unique_event_id_: Cell<u32>,
    touch_adjustment_point_: Cell<gfx::PointF>,
    last_mouse_move_subframe_: RefCell<Option<Weak<()>>>,
}

impl Default for EventHandlerCursorState {
    fn default() -> Self {
        Self {
            is_widget_capturing_mouse_events_: Cell::new(false),
            last_scrollbar_under_mouse_: RefCell::new(None),
            capturing_mouse_events_element_: RefCell::new(None),
            cursor_accessibility_scale_factor_: Cell::new(1.0),
            touch_adjustment_unique_event_id_: Cell::new(0),
            touch_adjustment_point_: Cell::new(gfx::PointF::default()),
            last_mouse_move_subframe_: RefCell::new(None),
        }
    }
}

impl EventHandlerCursorState {
    /// EventHandler::last_mouse_move_event_subframe_ over the embedding's
    /// original LocalFrame identity. The state never retains a Frame tree.
    pub fn LastMouseMoveSubframe(&self) -> Option<Rc<()>> {
        self.last_mouse_move_subframe_.borrow().as_ref()?.upgrade()
    }
    pub fn SetLastMouseMoveSubframe(&self, frame: Option<&Rc<()>>) {
        *self.last_mouse_move_subframe_.borrow_mut() = frame.map(Rc::downgrade);
    }
    // Source: event_handler.cc:2625-2630. The client sends a typed host
    // notification; the same retained bit de-duplicates both assembly paths.
    pub fn CaptureMouseEventsToWidget(&self, capture: bool, set_mouse_capture: impl FnOnce(bool)) {
        if capture == self.is_widget_capturing_mouse_events_.get() {
            return;
        }
        set_mouse_capture(capture);
        self.is_widget_capturing_mouse_events_.set(capture);
    }
    pub fn LastScrollbarUnderMouse(&self) -> Option<Rc<dyn Scrollbar>> {
        self.last_scrollbar_under_mouse_.borrow().clone()
    }
    pub fn ClearLastScrollbarUnderMouse(&self) {
        self.last_scrollbar_under_mouse_.replace(None);
    }
    // Source: event_handler.cc:2565-2578. Both production native pointer
    // boundaries and a full EventHandler update this same retained identity.
    pub fn UpdateLastScrollbarUnderMouse(
        &self,
        scrollbar: Option<Rc<dyn Scrollbar>>,
        set_last: bool,
    ) {
        let last = self.LastScrollbarUnderMouse();
        let same = match (&last, &scrollbar) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some(last) = last {
                last.MouseExited();
            }
            if set_last {
                if let Some(scrollbar) = scrollbar.as_ref() {
                    scrollbar.MouseEntered();
                }
            }
            self.last_scrollbar_under_mouse_
                .replace(if set_last { scrollbar } else { None });
        }
    }
    // Source event_handler.cc:1793-1797; shared with the retained EventHandler.
    pub fn CacheTouchAdjustmentResult(&self, id: u32, point: gfx::PointF) {
        self.touch_adjustment_unique_event_id_.set(id);
        self.touch_adjustment_point_.set(point);
    }
    pub fn TouchAdjustmentUniqueEventId(&self) -> u32 {
        self.touch_adjustment_unique_event_id_.get()
    }
    pub fn TouchAdjustmentPoint(&self) -> gfx::PointF {
        self.touch_adjustment_point_.get()
    }
    pub fn ClearMouseCapture(&self) {
        self.capturing_mouse_events_element_.replace(None);
    }

    pub fn SetMouseCapture(&self, element: Option<dom::Node>) {
        self.capturing_mouse_events_element_.replace(element);
    }

    pub fn HasCapturingMouseEventsElement(&self) -> bool {
        self.capturing_mouse_events_element_.borrow().is_some()
    }

    pub fn CursorAccessibilityScaleFactor(&self) -> f32 {
        self.cursor_accessibility_scale_factor_.get()
    }

    pub fn SetCursorAccessibilityScaleFactor(&self, scale: f32) {
        self.cursor_accessibility_scale_factor_.set(scale);
    }
}

/// Retained EventHandler identity and source fields. A transaction binds live
/// services to this owner; it never constructs another mouse/gesture state.
pub struct EventHandlerState {
    timer_generations_: [Cell<u64>; 3],
    delayed_navigation_task_handle_: RefCell<Option<Rc<dyn std::any::Any>>>,
    cursor_state_: Rc<EventHandlerCursorState>,
    capturing_subframe_element_: RefCell<Option<dom::Node>>,
    last_mouse_move_event_subframe_: RefCell<Option<Rc<()>>>,
    drag_target_: RefCell<Option<dom::Node>>,
    should_only_fire_drag_over_event_: Cell<bool>,
    frame_set_being_resized_: RefCell<Option<dom::Node>>,
    last_show_press_timestamp_: Cell<Option<TimeTicks>>,
    last_deferred_tap_element_: RefCell<Option<dom::Node>>,
    should_use_touch_event_adjusted_point_: Cell<bool>,
    discarded_mouse_down_: Cell<Option<(i32, TimeTicks)>>,
    discarded_tap_: Cell<Option<(i32, TimeTicks)>>,
    /// The local root's touch and pen pointers by the frame their target
    /// belongs to (PointerEventManager's pending_pointer_capture_target_
    /// frames, pointer_event_manager.cc:567-604): each frame's own
    /// PointerEventManager handles its pointers.
    touch_pointer_frames_: RefCell<
        Vec<(
            interaction_input::public::common::input::web_pointer_properties::PointerType,
            PointerId,
            Rc<()>,
        )>,
    >,
    /// The other local frames whose TouchEventManager received touch points
    /// of the current WebTouchEvent (TouchEventManager::FlushEvents of the
    /// local root dispatches every target's touch event).
    touch_flush_frames_: RefCell<Vec<Rc<()>>>,
}
impl EventHandlerState {
    pub fn SetDelayedNavigationTaskHandle(
        &self,
        handle: Rc<
            dyn std::any::Any>,
    ) {
        let previous = self.delayed_navigation_task_handle_.replace(Some(handle));
        drop(previous);
    }
    pub fn NextTimerTask(
        &self,
        frame_identity: Rc<()>,
        kind: EventHandlerTimerKind,
    ) -> EventHandlerTimerTask {
        self.InvalidateTimer(kind);
        EventHandlerTimerTask {
            frame_identity,
            kind,
            generation: self.timer_generations_[kind.Index()].get(),
        }
    }
    pub fn InvalidateTimer(&self, kind: EventHandlerTimerKind) {
        let generation = &self.timer_generations_[kind.Index()];
        generation.set(generation.get().wrapping_add(1));
    }
    pub fn IsCurrentTimerTask(&self, task: &EventHandlerTimerTask) -> bool {
        self.timer_generations_[task.kind.Index()].get() == task.generation
    }

    fn ClearBeforeManagers(&self) {
        self.last_mouse_move_event_subframe_.replace(None);
        self.cursor_state_.last_scrollbar_under_mouse_.replace(None);
        self.frame_set_being_resized_.replace(None);
        self.drag_target_.replace(None);
        self.should_only_fire_drag_over_event_.set(false);
        self.cursor_state_.ClearMouseCapture();
        self.capturing_subframe_element_.replace(None);
    }
    fn ClearAfterManagers(&self) {
        self.last_show_press_timestamp_.set(None);
        self.last_deferred_tap_element_.replace(None);
        self.should_use_touch_event_adjusted_point_.set(false);
        self.cursor_state_.touch_adjustment_unique_event_id_.set(0);
        self.touch_pointer_frames_.borrow_mut().clear();
        self.touch_flush_frames_.borrow_mut().clear();
    }
    /// Document detachment can release source fields without binding detached
    /// DOM/Layout services. The embedding clears managers at their source
    /// lifecycle positions and cancels the original task-runner tokens.
    pub fn ClearRetainedState(&self) {
        for timer in [
            EventHandlerTimerKind::Hover,
            EventHandlerTimerKind::CursorUpdate,
            EventHandlerTimerKind::ActiveInterval,
        ] {
            self.InvalidateTimer(timer);
        }
        self.ClearBeforeManagers();
        self.ClearAfterManagers();
        drop(self.delayed_navigation_task_handle_.take());
    }
    // Source: event_handler.cc:2452-2457. Document's activation notification
    // clears this same retained deferred target, including scoped bindings.
    pub fn NotifyElementActivated(&self, active_interval_timer: &EventHandlerTimer) {
        active_interval_timer.Stop();
        self.last_deferred_tap_element_.replace(None);
    }
    pub fn WithCursorState(cursor_state: Rc<EventHandlerCursorState>) -> Rc<Self> {
        Rc::new(Self {
            timer_generations_: Default::default(),
            delayed_navigation_task_handle_: RefCell::new(None),
            cursor_state_: cursor_state,
            capturing_subframe_element_: RefCell::new(None),
            last_mouse_move_event_subframe_: RefCell::new(None),
            drag_target_: RefCell::new(None),
            should_only_fire_drag_over_event_: Cell::new(false),
            frame_set_being_resized_: RefCell::new(None),
            last_show_press_timestamp_: Cell::new(None),
            last_deferred_tap_element_: RefCell::new(None),
            should_use_touch_event_adjusted_point_: Cell::new(false),
            discarded_mouse_down_: Cell::new(None),
            discarded_tap_: Cell::new(None),
            touch_pointer_frames_: RefCell::new(Vec::new()),
            touch_flush_frames_: RefCell::new(Vec::new()),
        })
    }
}
/// One LocalFrame's EventHandler, constructed once with the frame's
/// EventHandlingUnit entry. Its LocalFrame and dispatcher for the current
/// input are lent by the turn (`EventHandlerTurn::Frame`, `Dispatcher`), keyed
/// by this frame's identity; the retained state, timers, scroll owners and
/// manager members (Blink's Member<MouseEventManager> etc.) are its own, and
/// each manager call takes the turn.
pub struct EventHandler {
    state_: Rc<EventHandlerState>,
    /// LocalFrame identity (Blink's Member<LocalFrame> frame_).
    frame_identity_: Rc<()>,
    selection_controller_: Rc<FrameSelectionController>,
    hover_timer_: Rc<EventHandlerTimer>,
    cursor_update_timer_: Rc<EventHandlerTimer>,
    scroll_manager_: Rc<ScrollManager>,
    mouse_event_manager_: Rc<FrameMouseEventManager>,
    scroll_routing_: Rc<EventHandlerScrollRouting>,
    keyboard_event_manager_: Rc<FrameKeyboardEventManager>,
    pointer_event_manager_: Rc<FramePointerEventManager>,
    gesture_manager_: Rc<FrameGestureManager>,
    gesture_targeting_: Rc<FrameGestureTargeting>,
    active_interval_timer_: Rc<EventHandlerTimer>,
    /// drag_target_ and should_only_fire_drag_over_event_
    /// (event_handler.h:437-440), the drop target's state.
    drag_state_: Rc<super::event_handler_drag::EventHandlerDragState>,
}

/// ◆ EventDispatchUnit: the frame's event dispatcher bound to the current
/// input's turn, as the input managers reach it (Blink's Node::DispatchEvent,
/// Node::DispatchScopedEvent and EventDispatcher::DispatchSimulatedClick over
/// the frame's Document, node.cc / event_dispatcher.cc).
pub trait LocalFrameDOMDispatch {
    /// Node::DispatchEvent at `target` (EventDispatcher::DispatchEvent).
    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        event: EventRef,
    ) -> interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
    /// Node::DispatchScopedEvent at `target` through the frame's queue.
    fn DispatchScopedEvent(&self, target: &EventTargetRef, event: EventRef);
    /// EventDispatcher::DispatchSimulatedClick at `target`.
    fn DispatchSimulatedClick(
        &self,
        target: &EventTargetRef,
        underlying: Option<&EventRef>,
        scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
    ) -> Result<(), interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput>;
    /// The frame's event clock (Event::Create's platform time stamp).
    fn Clock(&self) -> &dyn interaction_event_dispatch::core::dom::events::event::EventClock;
    /// LocalFrame::GetDocument(): the frame's live Document with its Nodes'
    /// EventTargets (Blink's Node is its own EventTarget), which the managers
    /// read directly.
    fn GetDocument(
        &self,
    ) -> Rc<interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets>;
    /// LocalFrame::Selection() (local_frame.h): the frame's FrameSelection,
    /// read with its selection geometry over the same Document.
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection>;
    fn MarkupExporter(&self) -> Option<&dyn interaction_editing::IMarkupExportEngine>;
    /// The active document's focused element, shared by menu placement and
    /// text-control selection restoration.
    fn FocusedNodeId(&self) -> Option<u64>;
    /// The EventTarget a node of the frame's Document is dispatched as
    /// (Blink's Node is its own EventTarget); None for another Document's
    /// node. Seam to the hit-testing `dom::Node` until round B2 makes it
    /// `dom::Node`; then it is `DomEventTargets::Target`.
    fn EventTargetForNode(&self, node: &dom::Node) -> Option<EventTargetRef>;
    /// The frame Document's Node an EventTarget names (EventTarget::ToNode),
    /// rooted in its live LayoutObject when it has one. Seam to the
    /// hit-testing `dom::Node` until round B2; then it is `ToNode`.
    fn NodeForEventTarget(&self, target: &EventTargetRef) -> Option<dom::Node>;
    /// Node::IsElementNode on the live Document.
    fn IsElementNode(&self, node: dom::Node) -> bool;
    /// Node::GetLayoutObject() != nullptr, on the live LayoutObject.
    fn NodeHasLayoutObject(&self, node: dom::Node) -> bool;
    /// Document::HoverElement() (document.h hover_element_).
    fn HoverElement(&self) -> Option<dom::Node>;
    /// Document::GetActiveElement() is not null (document.h active_element_).
    fn HasActiveElement(&self) -> bool;
    /// The Document has a frame (document.h frame_).
    fn HasFrame(&self) -> bool;
    /// The Document's own part of Document::UpdateHoverActiveState
    /// (document.cc:8977-9040): its hover and active chains for `node`, a
    /// node of this Document.
    fn UpdateDocumentHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        node: Option<&dom::Node>,
    );
}

/// The frame's dispatcher bound to the current input: its DOM dispatch and
/// the frame interfaces each EventHandler manager member is constructed over
/// for one call. Lent by [`EventHandlerTurn::Dispatcher`]; never stored past
/// the input.
// Kept: upward facet (managers -> the frame's event dispatcher in the facade). The one facet of its implementing type, over LocalFrameDOMDispatch (two impls).
pub trait LocalFrameEventDispatch<'scope>: LocalFrameDOMDispatch {
    fn DragSourceEngine(&self) -> Option<&dyn interaction_drag_source::IDragSourceEngine>;
    /// SelectionController requests a frame command after mouseup.
    fn ExecutePasteGlobalSelection(&self) -> Result<bool, &'static str>;
    fn ContextMenuSelection(&self) -> Option<interaction_editing::NonLocatedSelection>;
    fn BindPointerSelection(&self) -> Option<super::event_handler_managers::PointerSelectionBinding<'_, 'scope>>;
    fn PointerSelection(&self) -> Option<&dyn super::event_handler_managers::IPointerSelection<'scope>> {
        self.BindPointerSelection().map(|binding| binding.client)
    }
    fn DragEditor(&self) -> Option<interaction_editing::DragEditor<'_>>;
    /// The frame's interfaces KeyboardEventManager is constructed over for
    /// this call (keyboard_event_manager.cc:193-201).
    fn KeyboardFrame(
        &self,
    ) -> Rc<dyn super::event_handler_managers::KeyboardEventManagerFrame<'scope> + '_>;
    /// LocalFrame::View() (local_frame.h): the frame's LocalFrameView, None
    /// while the frame has none.
    fn View(&self) -> Option<Rc<dyn crate::core::frame::local_frame_view::LocalFrameView + '_>>;
    /// LocalFrame::GetPage() (local_frame.h): the frame's Page, its Settings,
    /// ChromeClient, FocusController and VisualViewport facts.
    fn GetPage(&self) -> Rc<dyn crate::core::frame::local_frame_view::LocalFramePage + '_>;
    /// The frame's LocalDOMWindow view geometry MouseEvent reads while it
    /// initializes its coordinates (mouse_event.cc
    /// SetCoordinatesFromWebPointerProperties: the window's frame view zoom,
    /// layout viewport scroll offset and root-frame conversion).
    fn MouseCoordinateContext(
        &self,
    ) -> interaction_event_dispatch::core::events::mouse_event::MouseCoordinateContext;
    /// Records that a source leaf this call needs has no Rechrom owner; the
    /// input fails at its end.
    fn MissingSourceLeaf(&self, leaf: &'static str);
    /// Records that a source leaf of this call failed (its resident
    /// geometry or serialization could not answer); the input fails at its
    /// end.
    fn InputFailed(&self, failure: String);
    /// Borrow focus operations for this turn only, when installed.
    fn InputFocus(&self) -> Option<&dyn super::input_focus::IInputFocus>;
    fn HasMousePage(&self) -> bool;
    /// The frame Document's AnchorElementInteractionTracker::
    /// OnMouseMoveEvent (event_handler.cc:1002-1006).
    fn AnchorTrackerOnMouseMove(&self, event: &WebMouseEvent);
    /// The frame Document's MenuSafeTriangle recheck (event_handler.cc:
    /// 1007-1009).
    fn RecheckMenuSafeTriangle(&self);

    // The drag source and drop target leaves MouseEventManager and the
    // Page's DragController read on the frame (core `mouse_drag_frame`).
    /// LocalFrame::DomWindow() as the ExecutionContext the Page's
    /// DragController observes while it holds this frame's drag state
    /// (drag_controller.cc ExecutionContextLifecycleObserver).
    fn ExecutionContextIdentity(&self) -> usize;
    /// LocalFrame::ContentLayoutObject() is not null.
    fn HasContentLayoutObject(&self) -> bool;
    /// LocalFrame::NotifyUserActivation(kInteraction) (local_frame.cc), as
    /// DragController::PerformDrop notifies it for the drop.
    fn NotifyUserActivation(&self);
    /// LocalFrameClient's drop navigation policy (DragController::
    /// PerformDrop: page_->GetSettings().GetNavigateOnDragDrop()).
    fn AcceptsLoadDrops(&self) -> bool;
    /// The drop's navigation (DragController::PerformDrop's FrameLoadRequest
    /// with the frame's transient user activation).
    fn LoadDroppedURL(&self, url: &str, foreground: bool);
    /// HTMLInputElement::SetCanReceiveDroppedFiles (html_input_element.cc)
    /// of one of the frame Document's file inputs, with the LayoutObject
    /// update it requests.
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool);
    /// HTMLInputElement::ReceiveDroppedFiles, through the frame's installed picker.
    fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        files: &[std::sync::Arc<fileapi::File>],
    ) -> Result<bool, &'static str>;
    /// Node::StopAutoscroll() of the frame Document's node `node`
    /// (HTMLSelectElement's listbox autoscroll; Node's own is empty).
    fn StopNodeAutoscroll(&self, node: u64);

    // PointerEventManager's and TouchEventManager's frame_ leaves (core
    // `pointer_event_manager_frame`), which have no owner in core.
    /// frame_->GetEventHandlerRegistry().HasEventHandlers(class)
    /// (event_handler_registry.cc).
    fn HasEventHandlers(&self, class: super::pointer_event_manager_frame::EventHandlerClass) -> bool;
    /// A blocking touch listener on the frame Document or on `node` or one
    /// of its ancestors (touch_event_manager.cc
    /// UpdateTouchAttributeMapsForPointerDown's blocking-handler check).
    fn HasBlockingTouchHandlerInAncestorPath(&self, node: &EventTargetRef) -> bool;
    /// EventTarget::HasEventListeners(event_type) of one of the frame
    /// Document's targets.
    fn HasEventListeners(&self, target: &EventTargetRef, event_type: &str) -> bool;
    /// The frame Document's boundary-event DOM (BoundaryEventDispatcher's
    /// IsConnected, flat-tree ancestor chain and capturing listener reads).
    fn BoundaryDOM(
        &self,
    ) -> Rc<dyn interaction_event_dispatch::core::input::boundary_event_dispatcher::BoundaryEventDOM + '_>;
    /// MouseEventManager's dispatch of the frame's mouse, click and
    /// compatibility pointer events (mouse_event_manager.cc:197-374), each a
    /// trusted Node::DispatchEvent through the frame's dispatcher.
    fn MouseDispatch(&self) -> Rc<dyn super::pointer_event_manager_frame::MouseFrameDispatch + '_>;
    /// The frame Document's AnchorElementInteractionTracker::
    /// OnPointerEvent (pointer_event_manager.cc:288-292).
    fn AnchorElementInteractionTrackerOnPointerEvent(
        &self,
        target: &EventTargetRef,
        event: &interaction_event_dispatch::core::events::pointer_event::PointerEventRef,
    );
    /// HTMLElement::HandlePopoverLightDismiss (pointer_event_manager.cc:
    /// 294-303).
    fn HandlePopoverLightDismiss(
        &self,
        event: &interaction_event_dispatch::core::events::pointer_event::PointerEventRef,
        target: &EventTargetRef,
    );
    /// HTMLDialogElement::HandleDialogLightDismiss (pointer_event_manager.cc:
    /// 304-307).
    fn HandleDialogLightDismiss(
        &self,
        event: &interaction_event_dispatch::core::events::pointer_event::PointerEventRef,
        target: &EventTargetRef,
    );
    /// HTMLElement::HandlePointerEventsForInterestFor (pointer_event_manager.cc:
    /// 308-311).
    fn HandlePointerEventsForInterestFor(&self, target: &EventTargetRef, event_type: &str);
    /// frame_->GetWidgetForLocalRoot()->RequestUnbufferedInputEvents()
    /// (pointer_event_manager.cc:315-322).
    fn RequestUnbufferedInputEvents(&self);
    /// frame_->GetWidgetForLocalRoot()->ProcessTouchAction(touch_action)
    /// (pointer_event_manager.cc / touch_event_manager.cc).
    fn SetTouchAction(&self, action: super::pointer_event_manager::PointerTouchAction);
    /// frame_->GetWidgetForLocalRoot()->SetPanAction(pan_action)
    /// (pointer_event_manager.cc:1038-1068).
    fn SetPanAction(&self, action: super::pointer_event_manager::PointerPanAction);
}

/// One input's borrows (Blink's call stack below WebFrameWidgetImpl::
/// HandleInputEvent: each frame's listener scope and dispatcher, the input
/// and its resident fragments). Passed to every EventHandler entry point,
/// never stored. It lends each frame's LocalFrame and dispatcher bound to
/// this input, by the frame's identity; the frame's managers are
/// EventHandler's own members and take the turn per call.
// Kept: upward facet (the input turn that lends the frame facets, implemented by the facade's binding).
pub trait EventHandlerTurn<'scope> {
    fn Frame(&self, frame: &Rc<()>) -> Rc<dyn EventHandlerFrame<'scope> + 'scope>;
    /// The frame with this identity bound to this input; None (failing the
    /// input at its end) when it can no longer be bound.
    fn TryFrame(&self, frame: &Rc<()>) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>>;
    /// The frame's one dispatcher (EventDispatchUnit) bound to this input.
    fn Dispatcher(&self, frame: &Rc<()>) -> Rc<dyn LocalFrameEventDispatch<'scope> + 'scope>;
}

impl EventHandler {
    // The frame's LocalFrame and managers for the current input.
    fn Frame<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        turn.Frame(&self.frame_identity_)
    }
    pub fn SelectionController(&self) -> &FrameSelectionController {
        &self.selection_controller_
    }
    pub fn MouseEventManager(&self) -> &FrameMouseEventManager {
        &self.mouse_event_manager_
    }
    fn KeyboardEventManager(&self) -> &FrameKeyboardEventManager {
        &self.keyboard_event_manager_
    }
    /// EventHandler's drop target state (event_handler.h:437-440).
    pub fn DragState(&self) -> &Rc<super::event_handler_drag::EventHandlerDragState> {
        &self.drag_state_
    }
    /// EventHandler::GetScrollManager() (scroll_manager_).
    pub fn GetScrollManager(&self) -> &Rc<ScrollManager> {
        &self.scroll_manager_
    }
    pub fn PointerEventManager(&self) -> &FramePointerEventManager {
        &self.pointer_event_manager_
    }
    pub fn GestureManager(&self) -> &FrameGestureManager {
        &self.gesture_manager_
    }
    pub fn GestureTargeting(&self) -> &FrameGestureTargeting {
        &self.gesture_targeting_
    }
    /// The frame's dispatcher bound to this input.
    pub fn Dispatcher<'scope>(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> Rc<dyn LocalFrameEventDispatch<'scope> + 'scope> {
        turn.Dispatcher(&self.frame_identity_)
    }
    /// The LocalFrame identity this EventHandler belongs to.
    pub fn FrameIdentity(&self) -> &Rc<()> {
        &self.frame_identity_
    }
    /// Whether this EventHandler was constructed over these owners.
    pub fn IsConstructedWith(&self, members: &EventHandlerMembers<'_>) -> bool {
        Rc::ptr_eq(&self.hover_timer_, &members.timers.hover)
            && Rc::ptr_eq(&self.scroll_manager_, &members.scroll_manager)
            && Rc::ptr_eq(&self.scroll_routing_, &members.scroll_routing)
            && Rc::ptr_eq(&self.mouse_event_manager_, &members.managers.mouse_event_manager)
    }
}
impl std::ops::Deref for EventHandler {
    type Target = EventHandlerState;
    fn deref(&self) -> &Self::Target {
        &self.state_
    }
}

// Source: event_handler.cc:868-1356 (MouseEventWithHitTestResults stack value).
// The result is the canonical query result, not a projection of its tree.
#[derive(Clone)]
pub struct MouseEventWithHitTestResults {
    pub event: WebMouseEvent,
    pub location: HitTestLocation,
    pub result: HitTestResult,
}

// Source: event_handler.h:87-99,119-124,255-257,268-276.
// Inline header definitions precede the out-of-line .cc definitions below.
impl<'scope> EventHandler {
    // Source: event_handler.h:87-90.
    pub fn NodeChildrenWillBeRemoved(&self, turn: &dyn EventHandlerTurn<'scope>, container: &dom::Node) {
        self.MouseEventManager()
            .NodeChildrenWillBeRemoved(turn, container);
        self.PointerEventManager()
            .NodeChildrenWillBeRemoved(turn, container);
    }

    // Source: event_handler.h:92-95.
    pub fn NodeWillBeRemoved(&self, turn: &dyn EventHandlerTurn<'scope>, node: &dom::Node) {
        self.MouseEventManager().NodeWillBeRemoved(turn, node);
        self.PointerEventManager().NodeWillBeRemoved(turn, node);
    }

    // Source: event_handler.h:96-99.
    pub fn HandlePseudoElementRemoval(&self, turn: &dyn EventHandlerTurn<'scope>, pseudo: &dom::Node) {
        self.MouseEventManager().HandlePseudoElementRemoval(turn, pseudo);
        self.PointerEventManager()
            .HandlePseudoElementRemoval(turn, pseudo);
    }

    // Source: event_handler.cc:2477-2493. Release hit testing updates the
    // original hover/active owners and routes completion to its target frame.
    pub fn DragSourceEndedAt(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
        operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
    ) {
        let frame = self.Frame(turn);
        let hit = frame.HitTesting();
        let location = hit.ContentPointFromRootFrame(event);
        let result = self.PerformMouseEventHitTest(turn, RequestType::kRelease as u32, &location, event);
        if let Some(frame) = self
            .Frame(turn)
            .SubframeForTargetNode(turn, result.InnerNode().cloned().as_ref())
        {
            frame.Handler().DragSourceEndedAt(turn, event, operation);
            return;
        }
        self.MouseEventManager()
            .DragSourceEndedAt(turn, event, operation);
        self.GestureManager().HandleTouchDragEnd(turn, 
            event,
            operation == interaction_event_dispatch::core::clipboard::data_transfer::DragOperation::None,
        );
    }

    // Source: event_handler.h:119.
    pub fn MousePressed(&self, turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.MouseEventManager().MousePressed(turn)
    }
    // Source: event_handler.cc:468-471. At the local FrameRoot the visual
    // viewport-to-frame conversion is its viewport-to-root conversion.
    pub fn LastKnownMousePositionInRootFrame(&self, turn: &dyn EventHandlerTurn<'scope>) -> gfx::PointF {
        *self
            .Frame(turn)
            .HitTesting()
            .ViewportToFrame(&self.MouseEventManager().LastKnownMousePositionInViewport(turn))
            .TransformedPoint()
    }
    // Source: event_handler.cc:353-369. Node::DefaultEventHandler's middle
    // button press calls this with the node's nearest scrollable LayoutBox;
    // Page's AutoscrollController is reached through the frame.
    pub fn StartMiddleClickAutoscroll(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        layout: Rc<dyn interaction_autoscroll::AutoscrollLayout>,
    ) {
        if !layout.IsBox() {
            return;
        }
        let scrollable = layout
            .FindAutoscrollable(true)
            .expect("source middle-click ancestor is autoscrollable");
        let position = self.LastKnownMousePositionInRootFrame(turn);
        self.Frame(turn).StartMiddleClickAutoscroll(
            scrollable,
            interaction_input::public::common::input::web_pointer_properties::PointF::new(
                position.x(),
                position.y(),
            ),
            self.MouseEventManager().LastKnownMouseScreenPosition(turn),
        );
        self.MouseEventManager().InvalidateClick(turn);
    }

    /// The cursor facade reads EventHandler's original capture slot. Native
    /// mouse capture and pointer capture are distinct source states.
    pub fn HasCapturingMouseEventsElement(&self) -> bool {
        self.cursor_state_.HasCapturingMouseEventsElement()
    }

    // Source: event_handler.h:292-299.
    pub fn CursorAccessibilityScaleFactor(&self) -> f32 {
        self.cursor_state_.CursorAccessibilityScaleFactor()
    }
    pub fn SetCursorAccessibilityScaleFactor(&self, scale: f32) {
        self.cursor_state_.SetCursorAccessibilityScaleFactor(scale);
    }
    pub fn CursorState(&self) -> &Rc<EventHandlerCursorState> {
        &self.cursor_state_
    }

    // Source: event_handler.h:120-122.
    pub fn IsMousePositionUnknown(&self, turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.MouseEventManager().IsMousePositionUnknown(turn)
    }

    // Source: event_handler.h:124.
    // Source event_handler.cc:1778-1780; event_handler.h:235.
    pub fn SetMouseDownMayStartAutoscroll(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.MouseEventManager().SetMouseDownMayStartAutoscroll(turn);
    }
    pub fn InResizeMode(&self) -> bool {
        self.scroll_manager_.InResizeMode()
    }
    pub fn ClearMouseEventManager(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.MouseEventManager().Clear(turn);
    }

    // Source: event_handler.h:255-257.
    pub fn GetSelectionController(&self) -> &Rc<FrameSelectionController> {
        &self.selection_controller_
    }

    // Source: event_handler.h:272.
    pub fn GetGestureManager(&self) -> &Rc<FrameGestureManager> {
        &self.gesture_manager_
    }

    // Source: event_handler.h:274-276.
    pub fn GetKeyboardEventManager(&self) -> &Rc<FrameKeyboardEventManager> {
        &self.keyboard_event_manager_
    }
}

impl<'scope> EventHandler {
    // Source: event_handler.cc:269-302. Binds the frame's members to its
    // retained EventHandler identity; `state` and `members.timers` are the
    // frame's own, constructed once by the EventHandlingUnit.
    pub fn WithState(members: EventHandlerMembers<'_>, state: Rc<EventHandlerState>) -> Self {
        let EventHandlerMembers {
            frame_identity,
            timers,
            scroll_manager,
            scroll_routing,
            managers,
        } = members;
        Self {
            state_: state,
            frame_identity_: frame_identity,
            selection_controller_: managers.selection_controller.clone(),
            hover_timer_: timers.hover.clone(),
            cursor_update_timer_: timers.cursor_update.clone(),
            scroll_manager_: scroll_manager,
            mouse_event_manager_: managers.mouse_event_manager.clone(),
            scroll_routing_: scroll_routing,
            keyboard_event_manager_: managers.keyboard_event_manager.clone(),
            pointer_event_manager_: managers.pointer_event_manager.clone(),
            gesture_manager_: managers.gesture_manager.clone(),
            gesture_targeting_: managers.gesture_targeting.clone(),
            active_interval_timer_: timers.active_interval.clone(),
            drag_state_: managers.drag_state.clone(),
        }
    }

    // Source: event_handler.cc:327-347.
    // Source event_handler.cc:1555-1561; replacing/dropping TaskHandle cancels
    // the same scheduled task. Native widget double-click cancellation uses it.
    pub fn SetDelayedNavigationTaskHandle(
        &self,
        handle: Rc<
            dyn std::any::Any>,
    ) {
        self.state_.SetDelayedNavigationTaskHandle(handle);
    }
    pub fn CancelDelayedNavigationTask(&self) {
        let previous = self.delayed_navigation_task_handle_.take();
        drop(previous);
    }
    pub fn Clear(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.hover_timer_.Stop();
        self.cursor_update_timer_.Stop();
        self.active_interval_timer_.Stop();
        self.state_.ClearBeforeManagers();
        self.PointerEventManager().Clear(turn);
        self.scroll_manager_.Clear();
        self.GestureManager().Clear(turn);
        self.MouseEventManager().Clear(turn);
        self.scroll_routing_.ClearMouseWheelEventManager();
        self.state_.ClearAfterManagers();
    }

    /// Deliver a one-shot task only to its original retained frame and current
    /// timer generation. Stale deliveries after restart/detach are discarded.
    pub fn RunTimerTask(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        task: &EventHandlerTimerTask,
        hover: &dyn interaction_hover::IHoverEngine,
    ) -> bool {
        if !Rc::ptr_eq(&self.frame_identity_, &task.frame_identity)
            || !self.state_.IsCurrentTimerTask(task)
        {
            return false;
        }
        self.state_.InvalidateTimer(task.kind);
        match task.kind {
            EventHandlerTimerKind::Hover => hover.HoverTimerFired(&HoverTimerFrame {
                handler: self,
                turn,
            }),
            EventHandlerTimerKind::CursorUpdate => self.Frame(turn).CursorUpdateTimerFired(),
            EventHandlerTimerKind::ActiveInterval => self.ActiveIntervalTimerFired(turn),
        }
        true
    }

    // Source: event_handler.cc:349-351.
    pub fn UpdateSelectionForMouseDrag(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.MouseEventManager().UpdateSelectionForMouseDrag(turn);
    }

    // Source: event_handler.cc:371-399.
    pub fn PerformHitTest(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        location: &HitTestLocation,
        result: &mut HitTestResult,
        no_lifecycle_update: bool,
    ) {
        let frame = self.Frame(turn);
        let hit = frame.HitTesting();
        if !hit.HasContentLayoutObject()
            || !hit.HasView()
            || !hit.DidFirstLayout()
            || !hit.LifecycleUpdatesActive()
        {
            return;
        }
        hit.HitTest(location, result, no_lifecycle_update);
        let hit_type = result.GetHitTestRequest().GetType();
        if hit_type & RequestType::kReadOnly as u32 == 0 {
            self.UpdateDocumentHoverActiveState(
                turn,
                hit_type & RequestType::kActive as u32 != 0,
                hit_type & RequestType::kMove as u32 == 0,
                result.InnerPossiblyPseudoElement(),
            );
        }
    }

    // Source: document.cc:5407-5443 (Document::PerformMouseEventHitTest) over
    // this frame's Document.
    pub fn PerformMouseEventHitTest(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        hit_type: u32,
        location: &HitTestLocation,
        _event: &WebMouseEvent,
    ) -> HitTestResult {
        let frame = self.Frame(turn);
        let hit = frame.HitTesting();
        if !hit.HasContentLayoutObject() || !hit.HasView() || !hit.DidFirstLayout() {
            return NewHitTestResult(
                hit_type,
                &HitTestLocation::FromPointF(gfx::PointF::default()),
            );
        }
        let mut result = NewHitTestResult(hit_type, location);
        hit.HitTest(location, &mut result, false);
        if hit_type & RequestType::kReadOnly as u32 == 0 {
            self.UpdateDocumentHoverActiveState(
                turn,
                hit_type & RequestType::kActive as u32 != 0,
                hit_type & RequestType::kMove as u32 == 0,
                result.InnerPossiblyPseudoElement(),
            );
        }
        result
    }

    // Source: document.cc:8957-8975 (Document::UpdateHoverActiveState) over
    // this frame's Document: notify the frame's EventHandler first, then
    // update each foreign target document before following its LocalOwner.
    pub fn UpdateDocumentHoverActiveState(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        active: bool,
        update_active_chain: bool,
        mut node: Option<dom::Node>,
    ) {
        let dispatch = turn.Dispatcher(&self.frame_identity_);
        if active && dispatch.HasFrame() {
            self.NotifyElementActivated();
        }
        let frame = self.Frame(turn);
        while let Some(target_node) = node.as_ref() {
            let node_frame = frame
                .NodeFrame(turn, target_node)
                .expect("hover target belongs to a live local frame");
            if Rc::ptr_eq(&node_frame.Identity(), &self.frame_identity_) {
                break;
            }
            node_frame.Handler().UpdateDocumentHoverActiveState(
                turn,
                active,
                update_active_chain,
                node.clone(),
            );
            node = node_frame.OwnerElement(turn);
        }
        dispatch.UpdateDocumentHoverActiveState(active, update_active_chain, node.as_ref());
    }

    // Source: event_handler.cc:401-451. The stop node/callback overload is not
    // selected yet: the caller here requests the source default null values.
    pub fn HitTestResultAtLocation(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        location: &HitTestLocation,
        hit_type: u32,
        no_lifecycle_update: bool,
    ) -> HitTestResult {
        if self.Frame(turn).HasPage() {
            let root = self.Frame(turn).LocalFrameRoot(turn);
            if !Rc::ptr_eq(&self.frame_identity_, &root.Identity())
                && self.Frame(turn).HitTesting().HasView()
                && root.HitTesting().HasView()
            {
                if location.IsRectBasedTest() {
                    debug_assert!(location.IsRectilinear());
                }
                let adjusted = self.Frame(turn).HitTesting().ConvertLocationToRoot(
                    location,
                    hit_type & RequestType::kHitTestVisualOverflow as u32 != 0,
                );
                let adjusted = root.HitTesting().ConvertLocationFromRoot(&adjusted);
                return root.Handler().HitTestResultAtLocation(turn, 
                    &adjusted,
                    hit_type,
                    no_lifecycle_update,
                );
            }
        }
        let hit_type = hit_type | RequestType::kAllowChildFrameContent as u32;
        let mut result = NewHitTestResult(hit_type, location);
        self.PerformHitTest(turn, location, &mut result, no_lifecycle_update);
        result
    }

    // Source: event_handler.cc:856-858. The local root's TouchEventManager::
    // FlushEvents dispatches the touch event of every target; the touch
    // points this local root routed to another local frame's manager
    // (HandlePointerEvent) are flushed by that frame's manager.
    pub fn DispatchBufferedTouchEvents(&self, turn: &dyn EventHandlerTurn<'scope>) -> WebInputEventResult {
        let mut result = self.PointerEventManager().FlushEvents(turn);
        let frames = std::mem::take(&mut *self.touch_flush_frames_.borrow_mut());
        for identity in frames {
            if let Some(frame) = turn.TryFrame(&identity) {
                result = interaction_event_dispatch::core::input::event_handling_util::MergeEventResult(
                    result,
                    frame.Handler().PointerEventManager().FlushEvents(turn),
                );
            }
        }
        result
    }

    // context_menu_controller.cc:231-241,463-506. The initial hit only
    // dispatches contextmenu. Listeners may move content or replace the frame.
    // No event borrow may span the new hit or a nested selectstart.
    pub fn UpdateSelectionForContextMenuEvent(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &EventRef,
    ) {
        let Some(frame) = turn.TryFrame(&self.frame_identity_) else { return };
        if !frame.HitTesting().HasView() {
            return;
        }
        let (event, point) = {
            let owner = event.borrow();
            let Some(mouse) = owner.AsMouseEvent() else { return };
            (
                interaction_editing::SelectionContextMenuEvent {
                    click_count: mouse.ClickCount(),
                    from_touch: mouse.FromTouch(),
                    menu_source: mouse.GetMenuSourceType(),
                },
                foundation::PhysicalOffset::FromPointFRound(mouse.AbsoluteLocation()),
            )
        };
        let flags = RequestType::kReadOnly as u32
            | RequestType::kActive as u32
            | RequestType::kListBased as u32
            | RequestType::kPenetratingList as u32;
        let hit = self.HitTestResultAtLocation(
            turn,
            &HitTestLocation::FromPhysicalOffset(point),
            flags,
            false,
        );
        let Some(target) = hit.InnerNodeOrImageMapImage()
            .and_then(|node| frame.NodeFrame(turn, &node))
        else {
            return;
        };
        let position = (point.left.Floor() as f64, point.top.Floor() as f64);
        target.Handler().SelectionController()
            .UpdateSelectionForContextMenuEvent(turn, event, &hit, position);
    }

    // Source: event_handler.h:207-214; event_handler.cc:2184-2223.
    pub fn SendContextMenuEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
        override_target_element: Option<dom::Node>,
    ) -> WebInputEventResult {
        SendLocatedContextMenu(&LocatedContextMenu { handler: self, turn }, event, override_target_element)
    }

    // Source: web_frame_widget_impl.cc:1229-1249 (WebFrameWidgetImpl::
    // MouseContextMenu's target frame): HitTestResultForRootFramePos hit
    // tests from the local root through EventHandler::HitTestResultAtLocation,
    // which always allows child frame content (event_handler.cc:444-447); the
    // hit node's document's frame sends the contextmenu through its own
    // EventHandler, else FocusController::FocusedOrMainFrame (this input's
    // frame here).
    pub fn SendContextMenuEventToTargetFrame(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
    ) -> WebInputEventResult {
        let frame = self.Frame(turn);
        let location = frame.HitTesting().ContentPointFromRootFrame(event);
        let result = self.HitTestResultAtLocation(
            turn,
            &location,
            RequestType::kReadOnly as u32 | RequestType::kActive as u32,
            false,
        );
        if let Some(target) = result
            .InnerNodeOrImageMapImage()
            .and_then(|node| frame.NodeFrame(turn, &node))
        {
            return target.Handler().SendContextMenuEvent(turn, event, None);
        }
        self.SendContextMenuEvent(turn, event, None)
    }

    // Source: event_handler.cc:860-866.
    pub fn HandlePointerEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebPointerEvent,
        coalesced: &[WebPointerEvent],
        predicted: &[WebPointerEvent],
    ) -> WebInputEventResult {
        if event.GetType() == Type::kPointerCausedUaAction {
            // PointerEventManager::HandlePointerInterruption cancels every
            // non-hovering pointer the local root's manager holds, those of
            // child-frame targets included.
            for frame in self.TouchPointerFrames() {
                if let Some(frame) = turn.TryFrame(&frame) {
                    frame.Handler().PointerEventManager().HandlePointerEvent(
                        turn, event, coalesced, predicted,
                    );
                }
            }
            self.touch_pointer_frames_.borrow_mut().clear();
        } else if let Some(frame) = self.TouchPointerTargetFrame(turn, event) {
            {
                let mut flush = self.touch_flush_frames_.borrow_mut();
                if !flush.iter().any(|pending| Rc::ptr_eq(pending, &frame.Identity())) {
                    flush.push(frame.Identity());
                }
            }
            return frame
                .Handler()
                .PointerEventManager()
                .HandlePointerEvent(turn, event, coalesced, predicted);
        }
        self.PointerEventManager()
            .HandlePointerEvent(turn, event, coalesced, predicted)
    }

    /// The other local frames holding a touch or pen pointer this local
    /// root routed to them.
    fn TouchPointerFrames(&self) -> Vec<Rc<()>> {
        let mut frames: Vec<Rc<()>> = Vec::new();
        for (_, _, frame) in self.touch_pointer_frames_.borrow().iter() {
            if !Rc::ptr_eq(frame, &self.frame_identity_)
                && !frames.iter().any(|known| Rc::ptr_eq(known, frame))
            {
                frames.push(frame.clone());
            }
        }
        frames
    }

    /// PointerEventManager::ComputePointerEventTarget's target frame for a
    /// touch or pen pointer of the local root (pointer_event_manager.cc:
    /// 567-604): a pointerdown, or a pointer without a pending capture,
    /// hit-tests through EventHandler::HitTestResultAtLocation, which
    /// descends into child frame content (event_handler.cc:444-447), and
    /// the target's frame is target->GetDocument().GetFrame(); a captured
    /// pointer stays with its capture target's frame. Blink's local root
    /// manager then dispatches into that frame's Document directly; here
    /// each frame's PointerEventManager and TouchEventManager dispatch only
    /// into their own Document, so the pointer is handled by the target
    /// frame's EventHandler, as PointerEventManager::HandlePointerEvent hands
    /// a pointer-locked element's event to its frame (cc:731-741). Returns
    /// None when this frame's own manager handles the event.
    fn TouchPointerTargetFrame(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &WebPointerEvent,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        use interaction_input::public::common::input::web_pointer_properties::PointerType;
        let pointer_type = event.pointer_properties.pointer_type;
        if !matches!(
            pointer_type,
            PointerType::kTouch | PointerType::kPen | PointerType::kEraser
        ) || !matches!(
            event.GetType(),
            Type::kPointerDown | Type::kPointerMove | Type::kPointerUp | Type::kPointerCancel
        ) {
            return None;
        }
        let frame = self.Frame(turn);
        if !frame.IsLocalRoot() {
            return None;
        }
        let id = event.pointer_properties.id;
        let ends = matches!(event.GetType(), Type::kPointerUp | Type::kPointerCancel)
            && !event.hovering;
        let captured = if event.GetType() == Type::kPointerDown {
            None
        } else {
            self.touch_pointer_frames_
                .borrow()
                .iter()
                .find(|(kind, pointer, _)| *kind == pointer_type && *pointer == id)
                .map(|(_, _, frame)| frame.clone())
        };
        let target = match captured {
            Some(identity) => {
                if Rc::ptr_eq(&identity, &self.frame_identity_) {
                    Some(frame.clone())
                } else {
                    turn.TryFrame(&identity)
                }
            }
            None => {
                // cc:579-593 (the local root's hit test of its frame).
                let point = *event.WebPointerEventInRootFrame().pointer_properties.PositionInWidget();
                let location = frame.HitTesting().ConvertLocationFromRoot(
                    &HitTestLocation::FromPhysicalOffset(
                        foundation::PhysicalOffset::FromPointFRound(&gfx::PointF::new(
                            point.x(),
                            point.y(),
                        )),
                    ),
                );
                let result = self.HitTestResultAtLocation(
                    turn,
                    &location,
                    RequestType::kTouchEvent as u32
                        | RequestType::kReadOnly as u32
                        | RequestType::kActive as u32,
                    false,
                );
                result
                    .InnerElement()
                    .map(|element| element.AsNode())
                    .and_then(|node| frame.NodeFrame(turn, &node))
            }
        };
        // The pointer's frame: its implicit touch capture (SendTouchPointerEvent,
        // cc:659-670) keeps a down's frame until its up or cancel.
        {
            let mut frames = self.touch_pointer_frames_.borrow_mut();
            if ends {
                frames.retain(|(kind, pointer, _)| !(*kind == pointer_type && *pointer == id));
            } else if event.GetType() == Type::kPointerDown && !event.hovering {
                frames.retain(|(kind, pointer, _)| !(*kind == pointer_type && *pointer == id));
                let identity = target
                    .as_ref()
                    .map_or_else(|| self.frame_identity_.clone(), |target| target.Identity());
                frames.push((pointer_type, id, identity));
            }
        }
        target.filter(|target| !Rc::ptr_eq(&target.Identity(), &self.frame_identity_))
    }

    // Source: event_handler.cc:868-1033.
    pub fn HandleMousePressEvent(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) -> WebInputEventResult {
        if event.pointer_properties.button == Button::kNoButton {
            return WebInputEventResult::kHandledSuppressed;
        }
        self.cursor_state_.ClearMouseCapture();
        self.MouseEventManager()
            .HandleMousePressEventUpdateStates(turn, event);
        if !self.Frame(turn).HitTesting().HasView() {
            return WebInputEventResult::kNotHandled;
        }
        let document_point = self.Frame(turn).HitTesting().DocumentPointForMousePress(event);
        let mut mev = self.GetMouseEventTarget(turn, RequestType::kActive as u32, event);
        let Some(node) = mev.result.InnerNode().cloned() else {
            if self.PassMousePressEventToScrollbar(turn, &mev) {
                return WebInputEventResult::kHandledSystem;
            }
            self.MouseEventManager().InvalidateClick(turn);
            return WebInputEventResult::kNotHandled;
        };
        self.MouseEventManager()
            .SetMousePressNode(turn, node);
        self.Frame(turn)
            .SetSequentialFocusNavigationStartingPoint(node);
        if let Some(subframe) = self.Frame(turn).TargetSubframe(turn, &mev.result).0 {
            let result = self.PassMousePressEventToSubframe(turn, &mev, &subframe);
            if self.MouseEventManager().MousePressed(turn) {
                self.cursor_state_
                    .SetMouseCapture(mev.result.InnerElement().map(|element| element.AsNode()));
                self.capturing_subframe_element_
                    .replace(mev.result.InnerElement().map(|element| element.AsNode()));
            }
            self.MouseEventManager().InvalidateClick(turn);
            return result;
        }
        // Source: event_handler.cc:913-920. TODO(instrumentation): count
        // kInputEventToRecentlyMovedIframeMistakenlyDiscarded for the retained
        // discarded target/time pair at the source 5-second interval.
        if self.Frame(turn).ShouldDiscardEventTargetingFrame(&mev.event) {
            self.discarded_mouse_down_
                .set(Some((DomNodeId(&node), event.TimeStamp())));
            return WebInputEventResult::kHandledSuppressed;
        }
        self.discarded_mouse_down_.set(None);
        self.Frame(turn).NotifyUserActivation();
        if self.Frame(turn).MiddleClickAutoscrollEnabled() {
            let in_progress = self.scroll_manager_.MiddleClickAutoscrollInProgress();
            self.scroll_manager_.StopMiddleClickAutoscroll();
            if in_progress {
                self.MouseEventManager().InvalidateClick(turn);
                return WebInputEventResult::kHandledSuppressed;
            }
        }
        self.MouseEventManager().SetClickCount(turn, event.click_count);
        self.MouseEventManager()
            .SetMouseDownElement(turn, mev.result.InnerPossiblyPseudoElement());
        if !event.FromTouch() {
            self.Frame(turn).SetCaretBlinkingSuspended(true);
        }
        if event.pointer_properties.button == Button::kLeft && mev.result.InnerNode().cloned().is_some() {
            let mut result = mev.result.clone();
            result.SetToShadowHostIfInUAShadowRoot();
            if let Some(node) = result.InnerNode().cloned() {
                self.Frame(turn).WillDispatchPointerDown(node);
            }
        }
        let mut result = self.DispatchMousePointerEvent(turn, 
            Type::kPointerDown,
            mev.result.InnerPossiblyPseudoElement(),
            &mev.event,
            &[],
            &[],
            false,
        );
        if matches!(
            result,
            WebInputEventResult::kNotHandled | WebInputEventResult::kHandledSuppressed
        ) && self.Frame(turn).HitTesting().HasView()
            && self.TrySetResizeScrollableArea(turn, &mev.result, event)
        {
            return WebInputEventResult::kHandledSystem;
        }
        self.SelectionController().InitializeSelectionState(turn);
        let hit = self
            .Frame(turn)
            .HitTesting()
            .HitTestResultInFrame(RequestType::kReadOnly as u32, &document_point);
        let capabilities = self.Frame(turn).FiresTouchEvents(event.FromTouch());
        if result == WebInputEventResult::kNotHandled {
            result = self
                .MouseEventManager()
                .HandleMouseFocus(turn, &hit, &capabilities);
        }
        if (result == WebInputEventResult::kNotHandled || mev.result.GetScrollbar().is_some())
            && self.Frame(turn).IsAttached()
            && !self.Frame(turn).IsOutermostMainFrame()
        {
            self.CaptureMouseEventsToWidget(turn, true);
        }
        if self.PassMousePressEventToScrollbar(turn, &mev) {
            result = WebInputEventResult::kHandledSystem;
        }
        if result == WebInputEventResult::kNotHandled {
            if ShouldRefetchEventTarget(&mev.result) {
                mev.result = self.PerformMouseEventHitTest(turn, 
                    RequestType::kReadOnly as u32 | RequestType::kActive as u32,
                    &document_point,
                    event,
                );
                mev.location = document_point;
            }
            result = self.MouseEventManager().HandleMousePressEvent(turn, &mev);
        }
        if event.pointer_properties.button == Button::kLeft && mev.result.InnerNode().cloned().is_some() {
            debug_assert_eq!(event.GetType(), Type::kMouseDown);
            let mut hit = mev.result.clone();
            hit.SetToShadowHostIfInUAShadowRoot();
            if let Some(node) = hit.InnerNode().cloned() {
                self.Frame(turn).DidDispatchMouseDown(node);
            }
        }
        result
    }

    // Source: event_handler.cc:992-1000: a press over the enclosing layer's
    // resizer starts a resize.
    fn TrySetResizeScrollableArea(&self, turn: &dyn EventHandlerTurn<'scope>, result: &HitTestResult, event: &WebMouseEvent) -> bool {
        let Some(node) = result.InnerNode() else {
            return false;
        };
        let frame = self.Frame(turn);
        let hit = frame.HitTesting();
        let Some(area) = hit.EnclosingLayerResizer(node) else {
            return false;
        };
        let position = event.PositionInRootFrame();
        let position = hit.ConvertFromRootFrame(gfx::Point::new(
            position.x().floor() as i32,
            position.y().floor() as i32,
        ));
        // event_handler.cc:996-997: kResizerForPointer for a mouse press.
        if !area.IsAbsolutePointInResizeControl(
            gfx::PointF::new(position.x() as f32, position.y() as f32),
            layout::values::ResizerHitTestType::kResizerForPointer,
        ) {
            return false;
        }
        let area: ResizeScrollableAreaRef = Rc::new(ResizeArea(area));
        self.scroll_manager_.SetResizeScrollableArea(area, position);
        true
    }

    // Source: event_handler.cc:1035-1060.
    pub fn HandleMouseMoveEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
    ) -> WebInputEventResult {
        debug_assert_eq!(event.GetType(), Type::kMouseMove);
        let location = HitTestLocation::new();
        let mut hovered = (
            location,
            NewHitTestResult(
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
                &location,
            ),
        );
        let result =
            self.HandleMouseMoveOrLeaveEvent(turn, event, coalesced, predicted, Some(&mut hovered));
        if !self.Frame(turn).HasPage() {
            return result;
        }
        let (location, mut hit) = hovered;
        if !HasTitleAndNotSVGUseElement(&hit) {
            hit.SetToShadowHostIfInUAShadowRoot();
        }
        self.Frame(turn).MouseDidMoveOverElement(&location, &hit);
        result
    }

    // Source: event_handler.cc:1062-1073.
    pub fn HandleMouseLeaveEvent(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) {
        debug_assert_eq!(event.GetType(), Type::kMouseLeave);
        if self.Frame(turn).HasPage() {
            self.Frame(turn).ClearToolTip();
        }
        self.HandleMouseMoveOrLeaveEvent(turn, event, &[], &[], None);
        self.PointerEventManager().RemoveLastMousePosition(turn);
    }

    // Source: event_handler.cc:1075-1263.
    pub fn HandleMouseMoveOrLeaveEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
        mut hovered: Option<&mut (HitTestLocation, HitTestResult)>,
    ) -> WebInputEventResult {
        debug_assert!(self.Frame(turn).HitTesting().HasView());
        debug_assert!(matches!(
            event.GetType(),
            Type::kMouseMove | Type::kMouseLeave
        ));
        self.MouseEventManager().SetLastKnownMousePosition(turn, event);
        self.hover_timer_.Stop();
        self.cursor_update_timer_.Stop();
        self.MouseEventManager().HandleSvgPanIfNeeded(turn, false);
        if event.GetType() == Type::kMouseMove {
            turn.Dispatcher(&self.frame_identity_).AnchorTrackerOnMouseMove(event);
            turn.Dispatcher(&self.frame_identity_).RecheckMenuSafeTriangle();
        }
        ResetMouseMoveWithNoButton(
            &self.cursor_state_,
            event,
            || self.MouseEventManager().ClearDragHeuristicState(turn),
            || self.ReleaseMouseCaptureFromLocalRoot(turn),
        );
        if self.Frame(turn).MiddleClickAutoscrollEnabled() && self.Frame(turn).HasPage() {
            self.Frame(turn).HandleMouseMoveForMiddleClickAutoscroll(event);
        }
        let frame_set = self.frame_set_being_resized_.borrow().clone();
        if let Some(frame_set) = frame_set {
            return self.DispatchMousePointerEvent(turn, 
                Type::kPointerMove,
                Some(frame_set),
                event,
                coalesced,
                predicted,
                false,
            );
        }
        if HandleLastScrollbarMouseMove(
            &self.cursor_state_,
            event,
            self.MouseEventManager().MousePressed(turn),
        ) {
            return WebInputEventResult::kHandledSystem;
        }
        let mut hit_type = RequestType::kMove as u32;
        if self.MouseEventManager().MousePressed(turn) {
            hit_type |= RequestType::kActive as u32;
        }
        if self.PointerEventManager().IsAnyTouchActive(turn) && event.GetType() == Type::kMouseMove {
            hit_type |= RequestType::kActive as u32 | RequestType::kReadOnly as u32;
        }
        let mev = if event.GetType() == Type::kMouseLeave {
            self.UpdateDocumentHoverActiveState(turn, 
                hit_type & RequestType::kActive as u32 != 0,
                false,
                None,
            );
            let location = HitTestLocation::new();
            let result = NewHitTestResult(hit_type, &location);
            MouseEventWithHitTestResults {
                event: event.clone(),
                location,
                result,
            }
        } else {
            self.GetMouseEventTarget(turn, hit_type, event)
        };
        if let Some(hovered) = hovered.as_deref_mut() {
            *hovered = (mev.location, mev.result.clone());
        }
        let mut scrollbar = None;
        if self.scroll_manager_.InResizeMode() {
            self.scroll_manager_.Resize(&mev.event);
        } else {
            scrollbar = self.Frame(turn).HitTesting().Scrollbar(&mev.result);
            self.UpdateLastScrollbarUnderMouse(scrollbar.clone(),
                !self.MouseEventManager().MousePressed(turn),
            );
        }
        let mut result = WebInputEventResult::kNotHandled;
        let (current_subframe, remote) = self.Frame(turn).TargetSubframe(turn, &mev.result);
        let last_subframe = self
            .last_mouse_move_event_subframe_
            .borrow()
            .as_ref()
            .and_then(|identity| turn.TryFrame(identity));
        if let Some(last) = last_subframe {
            if last.IsDescendantOf(&self.Frame(turn))
                && !same_frame(Some(&last), current_subframe.as_ref())
            {
                let mut leave = mev.event.clone();
                leave.SetType(Type::kMouseLeave);
                last.Handler().HandleMouseLeaveEvent(turn, &leave);
                last.Handler()
                    .MouseEventManager()
                    .SetLastMousePositionAsUnknown(turn);
            }
        }
        if let Some(subframe) = current_subframe.as_ref() {
            self.PointerEventManager()
                .SendMouseAndPointerBoundaryEvents(turn, 
                    self.EffectiveMouseEventTargetElement(turn, mev.result.InnerPossiblyPseudoElement()),
                    &mev.event,
                );
            if subframe.HitTesting().HasView() {
                result = self
                    .PassMouseMoveEventToSubframe(turn, &mev, coalesced, predicted, subframe, hovered);
            }
        } else {
            if let Some(scrollbar) = scrollbar {
                if !self.MouseEventManager().MousePressed(turn) {
                    scrollbar.MouseMoved(&mev.event);
                }
            }
            self.PointerEventManager()
                .SendEffectivePanActionAtPointer(turn, &mev.event, mev.result.InnerNode().cloned());
            if !remote && self.Frame(turn).HitTesting().HasView() {
                self.Frame(turn).SelectAndSetCursor(&mev.location, &mev.result);
            }
        }
        self.last_mouse_move_event_subframe_
            .replace(current_subframe.as_ref().map(|frame| frame.Identity()));
        if result != WebInputEventResult::kNotHandled {
            return result;
        }
        result = self.DispatchMousePointerEvent(turn, 
            Type::kPointerMove,
            mev.result.InnerPossiblyPseudoElement(),
            &mev.event,
            coalesced,
            predicted,
            false,
        );
        if matches!(
            result,
            WebInputEventResult::kNotHandled | WebInputEventResult::kHandledApplication
        ) {
            result = self.MouseEventManager().HandleMouseDraggedEvent(turn, &mev);
        }
        result
    }

    // Source: event_handler.cc:1265-1356.
    pub fn HandleMouseReleaseEvent(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebMouseEvent) -> WebInputEventResult {
        if event.pointer_properties.button == Button::kNoButton {
            return WebInputEventResult::kHandledSuppressed;
        }
        if !event.FromTouch() {
            self.Frame(turn).SetCaretBlinkingSuspended(false);
        }
        if self.Frame(turn).MiddleClickAutoscrollEnabled() && self.Frame(turn).HasPage() {
            self.Frame(turn).HandleMouseReleaseForMiddleClickAutoscroll(
                event.pointer_properties.button == Button::kMiddle,
            );
        }
        self.MouseEventManager().ReleaseMousePress(turn);
        self.MouseEventManager().SetLastKnownMousePosition(turn, event);
        self.MouseEventManager().HandleSvgPanIfNeeded(turn, true);
        let frame_set = self.frame_set_being_resized_.borrow().clone();
        if let Some(frame_set) = frame_set {
            let result = self
                .MouseEventManager()
                .SetElementUnderMouseAndDispatchMouseUp(turn, 
                    self.EffectiveMouseEventTargetElement(turn, Some(frame_set)),
                    event,
                );
            if MouseEvent::WebInputEventModifiersToButtons(event.GetModifiers() as u32) == 0 {
                self.ReleaseMouseCaptureFromLocalRoot(turn);
            }
            return result;
        }
        if HandleLastScrollbarMouseUp(
            self.cursor_state_.as_ref(),
            event,
            || self.MouseEventManager().InvalidateClick(turn),
            || self.ReleaseMouseCaptureFromLocalRoot(turn),
        ) {
            return self.DispatchMousePointerEvent(turn, 
                Type::kPointerUp,
                self.MouseEventManager().GetElementUnderMouse(turn),
                event,
                &[],
                &[],
                false,
            );
        }
        debug_assert!(!event.FromTouch());
        let mev = self.GetMouseEventTarget(turn, RequestType::kRelease as u32, event);
        let subframe = self.Frame(turn).TargetSubframe(turn, &mev.result).0;
        self.cursor_state_.ClearMouseCapture();
        if let Some(subframe) = subframe {
            return self.PassMouseReleaseEventToSubframe(turn, &mev, &subframe);
        }
        let mut result = if self.Frame(turn).ShouldDiscardEventTargetingFrame(&mev.event) {
            WebInputEventResult::kHandledSuppressed
        } else {
            self.DispatchMousePointerEvent(turn, 
                Type::kPointerUp,
                mev.result.InnerPossiblyPseudoElement(),
                &mev.event,
                &[],
                &[],
                self.SelectionController().HasExtendedSelection(turn)
                    && self
                        .SelectionController()
                        .IsSelectionOverLink(turn, &mev.result, &mev.event),
            )
        };
        self.scroll_manager_.ClearResizeScrollableArea(false);
        if result == WebInputEventResult::kNotHandled {
            result = self.MouseEventManager().HandleMouseReleaseEvent(turn, &mev);
        }
        self.MouseEventManager()
            .HandleMouseReleaseEventUpdateStates(turn);
        if MouseEvent::WebInputEventModifiersToButtons(event.GetModifiers() as u32) == 0 {
            self.ReleaseMouseCaptureFromLocalRoot(turn);
        }
        result
    }

    // Source: event_handler.cc:1525-1527.
    pub fn RecomputeMouseHoverStateIfNeeded(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        hover: &dyn interaction_hover::IHoverEngine,
    ) {
        self.MouseEventManager().RecomputeMouseHoverStateIfNeeded(turn, hover);
    }

    // Source: event_handler.cc:1529-1531.
    pub fn MarkHoverStateDirty(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.MouseEventManager().MarkHoverStateDirty(turn);
    }

    // Source: event_handler.cc:1533-1539.
    pub fn EffectiveMouseEventTargetElement(&self, turn: &dyn EventHandlerTurn<'scope>, target: Option<dom::Node>) -> Option<dom::Node> {
        self.PointerEventManager()
            .GetMouseCaptureTarget(turn)
            .or(target)
    }

    // Source: event_handler.cc:1541-1545.
    pub fn OnScrollbarDestroyed(&self, scrollbar: &Rc<dyn Scrollbar>) {
        let last = self
            .cursor_state_
            .last_scrollbar_under_mouse_
            .borrow()
            .clone();
        if last
            .as_ref()
            .is_some_and(|last| Rc::ptr_eq(last, scrollbar))
        {
            self.cursor_state_.last_scrollbar_under_mouse_.replace(None);
        }
    }

    // Source: event_handler.cc:1547-1549.
    pub fn GetElementUnderMouse(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<dom::Node> {
        self.MouseEventManager().GetElementUnderMouse(turn)
    }

    // Source: event_handler.cc:1551-1553.
    pub fn CurrentTouchDownElement(&self, turn: &dyn EventHandlerTurn<'scope>) -> Option<dom::Node> {
        self.PointerEventManager().CurrentTouchDownElement(turn)
    }

    // Source: event_handler.cc:1563-1567.
    pub fn IsPointerIdActiveOnFrame(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        id: PointerId,
        frame: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
    ) -> bool {
        debug_assert!(
            self.Frame(turn).IsLocalRoot() || Rc::ptr_eq(&self.frame_identity_, &frame.Identity())
        );
        self.PointerEventManager()
            .IsPointerIdActiveOnFrame(turn, id, frame)
    }

    // Source: event_handler.cc:1569-1574.
    fn RootFrameTrackedActivePointerInCurrentFrame(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId) -> bool {
        !self.Frame(turn).IsLocalRoot()
            && self
                .Frame(turn)
                .LocalFrameRoot(turn)
                .Handler()
                .IsPointerIdActiveOnFrame(turn, id, &self.Frame(turn))
    }

    // Source: event_handler.cc:1576-1580.
    pub fn AppendTouchIdForCanceledPointerDown(&self, turn: &dyn EventHandlerTurn<'scope>, unique_touch_event_id: u32) {
        self.PointerEventManager()
            .AppendTouchIdForCanceledPointerDown(turn, unique_touch_event_id);
    }

    // Source: event_handler.cc:1582-1585.
    pub fn IsPointerEventActive(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId) -> bool {
        self.PointerEventManager().IsActive(turn, id)
            || self.RootFrameTrackedActivePointerInCurrentFrame(turn, id)
    }

    // Source: event_handler.cc:1587-1597.
    pub fn DetermineActivePointerTrackerFrame(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        id: PointerId,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        if self.IsPointerIdActiveOnFrame(turn, id, &self.Frame(turn)) {
            return Some(Rc::clone(&self.Frame(turn)));
        }
        if self.RootFrameTrackedActivePointerInCurrentFrame(turn, id) {
            return Some(self.Frame(turn).LocalFrameRoot(turn));
        }
        None
    }

    // Source: event_handler.cc:1599-1612.
    pub fn SetPointerCapture(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &dom::Node) {
        let captured = self
            .DetermineActivePointerTrackerFrame(turn, id)
            .is_some_and(|frame| {
                frame
                    .Handler()
                    .PointerEventManager()
                    .SetPointerCapture(turn, id, target)
            });
        // Source: core/events/pointer_event_factory.cc:235 (kMouseId).
        if captured && id == 1 {
            self.CaptureMouseEventsToWidget(turn, true);
        }
    }

    // Source: event_handler.cc:1614-1626.
    pub fn ReleasePointerCapture(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &dom::Node) {
        let released = self
            .DetermineActivePointerTrackerFrame(turn, id)
            .is_some_and(|frame| {
                frame
                    .Handler()
                    .PointerEventManager()
                    .ReleasePointerCapture(turn, id, target)
            });
        // Source: core/events/pointer_event_factory.cc:235 (kMouseId).
        if released && id == 1 {
            self.CaptureMouseEventsToWidget(turn, false);
        }
    }

    // Source: event_handler.cc:1628-1630.
    pub fn ReleaseMousePointerCapture(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.ReleaseMouseCaptureFromLocalRoot(turn);
    }

    // Source: event_handler.cc:1632-1640.
    pub fn HasPointerCapture(&self, turn: &dyn EventHandlerTurn<'scope>, id: PointerId, target: &dom::Node) -> bool {
        self.DetermineActivePointerTrackerFrame(turn, id)
            .is_some_and(|frame| {
                frame
                    .Handler()
                    .PointerEventManager()
                    .HasPointerCapture(turn, id, target)
            })
    }

    // Source: event_handler.cc:1642-1648.
    pub fn ElementRemoved(&self, turn: &dyn EventHandlerTurn<'scope>, target: &dom::Node) {
        if !StatePreservingAtomicMoveInProgress(&self.Frame(turn).Document(), *target) {
            self.PointerEventManager().ElementRemoved(turn, target);
        }
        let target = self
            .Frame(turn)
            .EventTarget(target)
            .expect("wheel removal retains canonical target identity");
        self.scroll_routing_.WheelElementRemoved(Some(&target));
    }

    // Source: event_handler.cc:1650-1652.
    pub fn ResetMousePositionForPointerUnlock(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.PointerEventManager().RemoveLastMousePosition(turn);
    }

    // Source: event_handler.cc:1658-1668.
    pub fn DispatchMousePointerEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event_type: Type,
        target: Option<dom::Node>,
        event: &WebMouseEvent,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
        skip_click_dispatch: bool,
    ) -> WebInputEventResult {
        self.PointerEventManager().SendMousePointerEvent(turn, 
            self.EffectiveMouseEventTargetElement(turn, target),
            event_type,
            event,
            coalesced,
            predicted,
            skip_click_dispatch,
        )
    }

    // Source: event_handler.cc:1678-1687.
    pub fn HandleTargetedMouseEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        target: dom::Node,
        event: &WebMouseEvent,
        event_type: &str,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
    ) -> WebInputEventResult {
        self.MouseEventManager().SetClickCount(turn, event.click_count);
        self.PointerEventManager()
            .DirectDispatchMousePointerEvent(turn, target, event, event_type, coalesced, predicted)
    }

    // Source: event_handler.cc:1751-1775. Targeting and cross-frame routing
    // remain the caller's preceding source stage; this entry retains the
    // original GestureManager and discard state for the selected frame.
    pub fn HandleGestureEventInFrame(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &super::gesture_manager::GestureEventWithHitTestResults<HitTestResult>,
    ) -> WebInputEventResult {
        let is_tap = event.event.GetType() == Type::kGestureTap;
        // TODO(instrumentation): count the same recently-moved iframe feature
        // as the mouse branch for the retained discarded target/time pair.
        if self
            .Frame(turn)
            .ShouldDiscardGestureEventTargetingFrame(&event.event)
        {
            if is_tap {
                self.discarded_tap_.set(Some((
                    DomNodeId(
                        event
                            .result
                            .InnerNode()
                            .expect("targeted tap has an inner node"),
                    ),
                    event.event.TimeStamp(),
                )));
            }
            return WebInputEventResult::kHandledSuppressed;
        }
        if is_tap {
            self.discarded_tap_.set(None);
        }
        self.GestureManager().HandleGestureEventInFrame(turn, event)
    }

    // Source: event_handler.cc:2384-2389.
    pub fn ScheduleHoverStateUpdate(&self) {
        // Document detach can run outside an input turn. Consult the same
        // retained manager that receives the widget's mouse events.
        if !self.hover_timer_.IsActive() && !self.MouseEventManager().State().IsMousePositionUnknown() {
            self.hover_timer_.StartOneShotMilliseconds(0);
        }
    }

    // Source: event_handler.cc:2391-2399; event_handler.cc:257 (20ms).
    pub fn ScheduleCursorUpdate(&self, turn: &dyn EventHandlerTurn<'scope>) {
        debug_assert!(self.Frame(turn).IsLocalRoot());
        if !self.cursor_update_timer_.IsActive() {
            self.cursor_update_timer_.StartOneShotMilliseconds(20);
        }
    }

    // Source: event_handler.cc:2401-2403.
    pub fn CursorUpdatePending(&self) -> bool {
        self.cursor_update_timer_.IsActive()
    }

    // Source: event_handler.cc:2405-2407.
    pub fn IsHandlingKeyEvent(&self, turn: &dyn EventHandlerTurn<'scope>) -> bool {
        self.KeyboardEventManager().IsHandlingKeyEvent(turn)
    }

    // Source: event_handler.cc:2409-2412.
    pub fn SetResizingFrameSet(&self, turn: &dyn EventHandlerTurn<'scope>, frame_set: Option<dom::Node>) {
        self.CaptureMouseEventsToWidget(turn, true);
        self.frame_set_being_resized_.replace(frame_set);
    }

    // Source: event_handler.cc:2438-2450.
    pub fn ActiveIntervalTimerFired(&self, turn: &dyn EventHandlerTurn<'scope>) {
        let target = self.last_deferred_tap_element_.borrow().clone();
        if let Some(target) = target {
            self.UpdateDocumentHoverActiveState(turn, false, true, Some(target));
        }
        self.last_deferred_tap_element_.replace(None);
    }

    // Source: event_handler.cc:2452-2457.
    pub fn NotifyElementActivated(&self) {
        self.state_
            .NotifyElementActivated(self.active_interval_timer_.as_ref());
    }

    // Source: event_handler.cc:2459-2461.
    pub fn HandleAccessKey(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebKeyboardEvent) -> bool {
        self.KeyboardEventManager().HandleAccessKey(turn, event)
    }

    // Source: event_handler.cc:2463-2466.
    pub fn KeyEvent(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebKeyboardEvent) -> WebInputEventResult {
        self.KeyboardEventManager().KeyEvent(turn, event)
    }

    // Source: event_handler.cc:2468-2471.
    pub fn DefaultKeyboardEventHandler(&self, turn: &dyn EventHandlerTurn<'scope>, event: &KeyboardEventRef) {
        self.KeyboardEventManager()
            .DefaultKeyboardEventHandler(turn, event, self.MouseEventManager().MousePressNode(turn));
    }

    // Source: event_handler.cc:2473-2475.
    pub fn DefaultTabEventHandler(&self, turn: &dyn EventHandlerTurn<'scope>, event: &KeyboardEventRef) -> bool {
        self.KeyboardEventManager().DefaultTabEventHandler(turn, event)
    }

    // Source: event_handler.cc:2504-2530.
    pub fn HandleTextInputEvent<T: EventHandlerTextInput>(
        &self,
        text: &[u16],
        underlying_event: Option<EventRef>,
        input_type: T::InputType,
        text_input: &T,
    ) -> bool {
        HandleTextInputEvent(text, underlying_event, input_type, text_input)
    }

    // Source: event_handler.cc:2532-2535.
    pub fn DefaultTextInputEventHandler<T: EventHandlerTextInput>(
        &self,
        event: &EventRef,
        text_input: &T,
    ) {
        DefaultTextInputEventHandler(event, text_input)
    }

    // Source: event_handler.cc:2537-2539.
    pub fn CapsLockStateMayHaveChanged(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.KeyboardEventManager().CapsLockStateMayHaveChanged(turn);
    }

    // Source: event_handler.cc:2541-2563.
    pub fn PassMousePressEventToScrollbar(&self, turn: &dyn EventHandlerTurn<'scope>, event: &MouseEventWithHitTestResults) -> bool {
        PassMousePressToScrollbar(
            &self.cursor_state_,
            self.Frame(turn).HitTesting().Scrollbar(&event.result),
            &event.event,
            |capture| self.CaptureMouseEventsToWidget(turn, capture),
        )
    }

    // Source: event_handler.cc:2565-2578.
    pub fn UpdateLastScrollbarUnderMouse(
        &self,
        scrollbar: Option<Rc<dyn Scrollbar>>,
        set_last: bool,
    ) {
        self.cursor_state_
            .UpdateLastScrollbarUnderMouse(scrollbar, set_last);
    }

    // Source: event_handler.cc:2580-2589.
    pub fn PassMousePressEventToSubframe(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
        subframe: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
    ) -> WebInputEventResult {
        self.SelectionController()
            .PassMousePressEventToSubframe(turn, event);
        let result = subframe.Handler().HandleMousePressEvent(turn, &event.event);
        if result != WebInputEventResult::kNotHandled {
            result
        } else {
            WebInputEventResult::kHandledSystem
        }
    }

    // Source: event_handler.cc:2591-2607.
    pub fn PassMouseMoveEventToSubframe(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
        subframe: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
        hovered: Option<&mut (HitTestLocation, HitTestResult)>,
    ) -> WebInputEventResult {
        if self.MouseEventManager().MouseDownMayStartDrag(turn) {
            return WebInputEventResult::kNotHandled;
        }
        let result = subframe.Handler().HandleMouseMoveOrLeaveEvent(turn, 
            &event.event,
            coalesced,
            predicted,
            hovered,
        );
        if result != WebInputEventResult::kNotHandled {
            result
        } else {
            WebInputEventResult::kHandledSystem
        }
    }

    // Source: event_handler.cc:2609-2613.
    pub fn PassMouseReleaseEventToSubframe(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
        subframe: &Rc<dyn EventHandlerFrame<'scope> + 'scope>,
    ) -> WebInputEventResult {
        subframe.Handler().HandleMouseReleaseEvent(turn, &event.event)
    }

    // Source: event_handler.cc:2615-2631.
    pub fn CaptureMouseEventsToWidget(&self, turn: &dyn EventHandlerTurn<'scope>, capture: bool) {
        if !self.Frame(turn).IsLocalRoot() {
            self.Frame(turn)
                .LocalFrameRoot(turn)
                .Handler()
                .CaptureMouseEventsToWidget(turn, capture);
            return;
        }
        if !self.Frame(turn).HasClient() {
            return;
        }
        self.cursor_state_
            .CaptureMouseEventsToWidget(capture, |capture| self.Frame(turn).SetMouseCapture(capture));
    }

    // Source: event_handler.cc:2633-2674.
    pub fn GetMouseEventTarget(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        hit_type: u32,
        event: &WebMouseEvent,
    ) -> MouseEventWithHitTestResults {
        let frame = self.Frame(turn);
        let hit = frame.HitTesting();
        let location = hit.ContentPointFromRootFrame(event);
        if event.GetType() != Type::kMouseDown {
            let capturing = *self.capturing_subframe_element_.borrow();
            let over_subframe = frame
                .SubframeForTargetNode(turn, capturing.as_ref())
                .is_some();
            let capture_target = if over_subframe {
                capturing
            } else {
                self.PointerEventManager().GetMouseCaptureTarget(turn)
            };
            if let Some((node, local)) = capture_target
                .and_then(|target| hit.CapturedHit(target, *location.Point()))
            {
                let target = node.node;
                let mut result = NewHitTestResult(hit_type, &location);
                result.SetIsOverEmbeddedContentView(over_subframe);
                result.SetNodeAndPosition(Some(node), local);
                let last_scrollbar = self.cursor_state_.LastScrollbarUnderMouse();
                result.SetScrollbar(
                    last_scrollbar.and_then(|scrollbar| hit.HitTestScrollbar(&scrollbar)),
                );
                result.SetURLElement(EnclosingLinkEventParentOrSelf(&self.Frame(turn).Document(), target));
                if hit_type & RequestType::kReadOnly as u32 == 0 {
                    self.UpdateDocumentHoverActiveState(turn, 
                        hit_type & RequestType::kActive as u32 != 0,
                        hit_type & RequestType::kMove as u32 == 0,
                        result.InnerPossiblyPseudoElement(),
                    );
                }
                return MouseEventWithHitTestResults {
                    event: event.clone(),
                    location,
                    result,
                };
            }
        }
        let result = self.PerformMouseEventHitTest(turn, hit_type, &location, event);
        MouseEventWithHitTestResults {
            event: event.clone(),
            location,
            result,
        }
    }

    // Source: event_handler.cc:2676-2682.
    pub fn ReleaseMouseCaptureFromLocalRoot(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.CaptureMouseEventsToWidget(turn, false);
        self.Frame(turn)
            .LocalFrameRoot(turn)
            .Handler()
            .ReleaseMouseCaptureFromCurrentFrame(turn);
    }

    // Source: event_handler.cc:2684-2690.
    pub fn ReleaseMouseCaptureFromCurrentFrame(&self, turn: &dyn EventHandlerTurn<'scope>) {
        let capturing = self.capturing_subframe_element_.borrow().clone();
        if let Some(subframe) = self.Frame(turn).SubframeForTargetNode(turn, capturing.as_ref()) {
            subframe.Handler().ReleaseMouseCaptureFromCurrentFrame(turn);
        }
        self.PointerEventManager().ReleaseMousePointerCapture(turn);
        self.capturing_subframe_element_.replace(None);
    }

    // Source: event_handler.cc:2692-2698.
    pub fn ResetLastMousePositionForWebTest(&self, turn: &dyn EventHandlerTurn<'scope>) {
        self.MouseEventManager().SetLastMousePositionAsUnknown(turn);
    }
}

fn same_frame<'scope>(
    a: Option<&Rc<dyn EventHandlerFrame<'scope> + 'scope>>,
    b: Option<&Rc<dyn EventHandlerFrame<'scope> + 'scope>>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(&a.Identity(), &b.Identity()),
        (None, None) => true,
        _ => false,
    }
}

/// EventHandler with the current input, as the located context-menu source.
pub struct LocatedContextMenu<'a, 'scope> {
    handler: &'a EventHandler,
    turn: &'a dyn EventHandlerTurn<'scope>,
}
impl<'scope> LocatedContextMenu<'_, 'scope> {
    fn HasView(&self) -> bool {
        self.handler.Frame(self.turn).HitTesting().HasView()
    }
    fn ReleaseMousePress(&self) {
        self.handler.MouseEventManager().ReleaseMousePress(self.turn);
    }
    fn LastScrollbarMouseUp(&self, event: &WebMouseEvent) {
        if let Some(scrollbar) = self.handler.cursor_state_.LastScrollbarUnderMouse() {
            scrollbar.MouseUp(event);
        }
    }
    fn HitTestContextMenu(&self, event: &WebMouseEvent) -> HitTestResult {
        let location = self.handler.Frame(self.turn).HitTesting().DocumentPointForMousePress(event);
        self.handler.PerformMouseEventHitTest(self.turn, 
            RequestType::kActive as u32,
            &location,
            event,
        )
    }
    fn UpdateStyleAndLayoutForContextMenu(&self) {
        self.handler.Frame(self.turn).UpdateStyleAndLayoutForContextMenu();
    }
    fn InnerPossiblyPseudoElement(&self, hit: &HitTestResult) -> Option<dom::Node> {
        hit.InnerPossiblyPseudoElement()
    }
    fn DispatchContextMenuEvent(
        &self,
        target: Option<dom::Node>,
        event: &WebMouseEvent,
    ) -> WebInputEventResult {
        self.handler.MouseEventManager()
            .DispatchContextMenuEvent(self.turn, target, event)
    }
}

pub mod gesture;

pub mod nonlocated_context_menu;
