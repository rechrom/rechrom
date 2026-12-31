//! Page contract adapter for the canonical Chromium EventDispatcher.
//! Propagation, retargeting, activation order and cleanup stay in dispatch.

pub(crate) use crate::editing_unit::editor_commands::{
    editor_target_ranges,
};
pub(crate) use crate::{
    event_dispatch_unit::dom_event::{DomEventPaths, DomEventTargets, HostTargetId},
};
use crate::input_event::{
    CompositionEvent as HostCompositionEvent, FocusEvent, FocusEventType, TextInputEvent,
};
pub(crate) use crate::{
    editing_owners::PageEditingOwners,
    event::{
        EventListenerDispatcher, EventListenerInterestRef,
    },
    input_type::InputTypeContext,
    ownership::{InteractionDOMMutationEmitter, InteractionDocument},
};

impl interaction_focus::core::page::focus_controller::FocusEventDispatch
    for EventDispatcher<'_, '_>
{
    // Source element.cc DispatchFocusEvent / DispatchBlurEvent (FocusEvent,
    // Bubbles::kNo, EventDispatcher::DispatchEvent) and DispatchFocusInEvent /
    // DispatchFocusOutEvent (FocusEvent, Bubbles::kYes, DispatchScopedEvent),
    // each with the Document's window as view, detail 0 and the other
    // element as related target.
    // TODO: FocusParams::source_capabilities is not carried by this entry.
    fn DispatchElementFocusEvent(
        &self,
        target: u64,
        event_type: &'static str,
        related_target: Option<u64>,
        focus_type: interaction_default::public::mojom::input::focus_type::FocusType,
    ) {
        // HTMLInputElement::DispatchFocusInEvent (html_input_element.cc:
        // 402-415): the input's view takes DOMFocusIn before it is dispatched.
        if event_type == "DOMFocusIn" {
            if let Some(actions) = &self.units.components.default_actions {
                let ctx = crate::engine::components::NodeActionContext::new(self);
                actions.DispatchInputFocusIn(&ctx, target, related_target, focus_type);
            }
        }
        use interaction_event_dispatch::core::{
            dom::events::event::Bubbles, events::focus_event::FocusEvent as NativeFocusEvent,
        };
        let scoped = !matches!(event_type, "focus" | "blur");
        let mut event = NativeFocusEvent::new(
            event_type,
            if scoped { Bubbles::kYes } else { Bubbles::kNo },
            Some(self.targets.WindowView()),
            0,
            related_target.and_then(|id| self.targets.ResolveTarget(id)),
            None,
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        let event = EventRef::new(event);
        if scoped {
            ports::DispatchScoped(self, event, target);
        } else if let Some(target) = self.targets.ResolveTarget(target) {
            // The focus unit names the element by id (seam until round B2).
            ports::DispatchCanonical(self, event, &target);
        }
    }

    fn DispatchElementFocusEventInDocument(
        &self,
        document: u128,
        target: u64,
        event_type: &'static str,
        related_target: Option<u64>,
        focus_type: interaction_default::public::mojom::input::focus_type::FocusType,
    ) {
        let current_document = self.document.borrow().GetDocument().RootHandle().Identity();
        if document == current_document {
            self.DispatchElementFocusEvent(target, event_type, related_target, focus_type);
            return;
        }
        let destination = self.units.focus.DocumentEvents(document);
        if let Some(destination) = destination {
            let listeners = self.turn.listeners.borrow().clone();
            destination.DispatchElementFocusEvent(
                target,
                event_type,
                related_target,
                focus_type,
                listeners,
            );
        }
    }
    fn DispatchWindowFocusEventInDocument(&self, document: u128, event_type: &'static str) {
        let current_document = self.document.borrow().GetDocument().RootHandle().Identity();
        if document == current_document {
            self.DispatchWindowFocusEvent(event_type);
            return;
        }
        let destination = self.units.focus.DocumentEvents(document);
        if let Some(destination) = destination {
            let listeners = self.turn.listeners.borrow().clone();
            destination.DispatchWindowFocusEvent(event_type, listeners);
        }
    }
    fn WillChangeInputMethodFocus(&self, document: u128) {
        if self.document.borrow().GetDocument().RootHandle().Identity() != document {
            if let Some(destination) = self.units.focus.DocumentEvents(document) {
                let listeners = self.turn.listeners.borrow().clone();
                let engine = destination.engine.WithOptionalScopedListeners(listeners);
                let _emit_state = engine.ExitGuard();
                engine
                    .Dispatcher(&destination.document, None)
                    .WillChangeInputMethodFocus(document);
            }
            return;
        }
        if let Some(editor) = &self.units.components.editing {
            editor.WillChangeInputMethodFocus(&crate::engine::components::DispatchContext(self));
        }
    }
    fn StopNodeAutoscroll(&self, node: u64) {
        if let Some(actions) = &self.units.components.default_actions {
            actions.StopSelectAutoscroll(&crate::engine::components::DispatchContext(self), node);
        }
    }
    fn DispatchFormControlChangeEvent(&self, target: u64) {
        if let Some(actions) = &self.units.components.default_actions {
            actions.ControlChange(&crate::engine::components::DispatchContext(self), target);
        }
    }
    // Source focus_controller.cc FocusHasChanged / DispatchEventsOnWindowAndFocusedElement:
    // the window gets DispatchEvent(*Event::Create(kFocus or kBlur)).
    fn DispatchWindowFocusEvent(&self, event_type: &'static str) {
        let mut event = interaction_event_dispatch::core::dom::events::event::Event::CreateWithType(
            event_type,
            self.units.event_dispatch.clock.as_ref(),
        );
        event.SetTrusted(true);
        ports::DispatchCanonical(self, EventRef::new(event), &self.targets.DomWindow());
    }
    // The keyboard event's LocalFrame leaves FocusgroupController reads
    // (keyboard_event_manager.cc DefaultKeyboardEventHandler →
    // focusgroup_controller.cc HandleArrowKeyboardEvent).
    fn CaretBrowsingEnabled(&self) -> bool {
        self.units.components.handling.as_ref().is_some_and(|handler| {
            handler.CaretBrowsingEnabled(&crate::engine::components::DispatchContext(self))
        })
    }
    fn HasActiveEditContext(&self) -> bool {
        self.units.components.editing.as_ref().is_some_and(|editing| {
            editing.HasActiveEditContext(&crate::engine::components::DispatchContext(self))
        })
    }
    fn FocusKeyboardTarget(
        &self,
        target: &interaction_event_dispatch::core::dom::events::event::EventTargetRef,
        params: &interaction_focus::core::dom::focus_params::FocusParams,
    ) {
        EventDispatcher::FocusKeyboardTarget(self, target, params)
    }
}
pub(crate) use dom::UserInteractionState;
pub(crate) use interaction_event_dispatch::core::dom::events::scoped_event_queue::{
    EventQueueScope, ScopedEventQueueBinding, ScopedEventQueueOwner,
};
pub(crate) use interaction_event_dispatch::core::{
    dom::events::{
        event::{EventInterface, EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
        event_dispatcher::EventDispatcher as NativeEventDispatcher,
    },
    events::{
        composition_event::CompositionEvent,
        input_event::{
            EventIsComposing, InputEvent as NativeInputEvent, InputType as NativeInputType,
        },
        mouse_event::{MouseCoordinateContext, MouseViewGeometry},
        pointer_event::PointerEventRef,
        text_event::{TextEvent, TextEventInputType},
        ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
        wheel_event::WheelEventWindow,
    },
    input::boundary_event_dispatcher::{
        BoundaryAncestorChainSnapshot, BoundaryAncestorChainSnapshotRef, BoundaryEventDOM,
    },
};
pub(crate) use interaction_input::public::common::input::{
    web_mouse_event::WebMouseEvent, web_mouse_wheel_event::WebMouseWheelEvent,
    web_pointer_properties::PointF,
};
pub(crate) use interaction_scrolling::core::input::mouse_wheel_event_manager::{
    MouseWheelEventManager, WheelHitTestResult, WheelTargetQuery,
};
pub(crate) use layout::values::SelectionState;
pub(crate) use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The frame's LocalFrameView reads and its upward doors
/// (`interaction_event_handling`).
pub use interaction_event_handling::event_handling_unit::mouse_frame_geometry::{
    MouseFrame, MouseFrameGeometryRef,
};

struct PageMouseViewGeometry {
    window: AbstractViewRef,
    window_document: Rc<crate::event_dispatch_unit::dom_event::WindowDocumentOwner>,
    frame: MouseFrameGeometryRef,
}


impl PageMouseViewGeometry {
    fn IsWindow(&self, view: &AbstractViewRef) -> bool {
        Rc::ptr_eq(&self.window, view)
    }
}

impl MouseViewGeometry for PageMouseViewGeometry {
    fn IsLocalDOMWindow(&self, view: &AbstractViewRef) -> bool {
        self.IsWindow(view)
    }

    fn HasFrameView(&self, view: &AbstractViewRef) -> bool {
        self.IsWindow(view) && self.window_document.IsAttached() && self.frame.HasFrameView()
    }

    fn LayoutZoomFactor(&self, view: &AbstractViewRef) -> Option<f32> {
        self.IsWindow(view)
            .then(|| self.frame.LayoutZoomFactor())
            .flatten()
    }

    fn LayoutViewportScrollOffset(&self, view: &AbstractViewRef) -> Option<(i32, i32)> {
        self.IsWindow(view)
            .then(|| self.frame.LayoutViewportScrollOffset())
            .flatten()
    }

    fn ConvertFromRootFrame(&self, view: &AbstractViewRef, point: PointF) -> Option<PointF> {
        self.IsWindow(view)
            .then(|| self.frame.ConvertFromRootFrame(point))
            .flatten()
    }

    fn MouseRelativePosition(
        &self, target: &EventTargetRef, absolute: PointF, page: PointF,
    ) -> Option<(Option<PointF>, PointF)> {
        if !self.window_document.IsAttached() {
            return None;
        }
        self.frame.MouseRelativePosition(HostTargetId(target)?, absolute, page)
    }

    fn PointerLockPosition(&self, view: &AbstractViewRef) -> Option<(PointF, PointF)> {
        self.IsWindow(view)
            .then(|| self.frame.PointerLockPosition())
            .flatten()
    }
}

/// The frame's Document and LayoutView as MouseWheelEventManager reads them
/// for one wheel event. The manager retains only its canonical EventTarget
/// between phases; hit-test geometry never escapes this synchronous
/// transaction.
struct PageWheelDocumentQuery<'scope, 'listener, 'frame> {
    dispatcher: &'scope EventDispatcher<'listener, 'frame>,
    error: Cell<Option<crate::hit_testing_unit::pointer_hit_test::PointerGeometryError>>,
}

/// One routing request of a frame's MouseWheelEventManager to the child
/// LocalFrame a wheel target owns (mouse_wheel_event_manager.cc:81-85,
/// 167-171): handle the event there, or clear its wheel target.
pub(crate) enum SubframeWheelRequest<'a> {
    HandleWheelEvent(&'a WebMouseWheelEvent),
    ClearWheelTarget,
}
/// EventHandlingUtil::SubframeForTargetNode of a frame's wheel target and the
/// request on that subframe's EventHandler; None when the target owns no
/// local child frame.
pub(crate) type SubframeWheelRouting<'a> = dyn Fn(
        &EventTargetRef,
        SubframeWheelRequest<'_>,
    ) -> Option<
        interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult,
    > + 'a;

impl PageWheelDocumentQuery<'_, '_, '_> {
    fn FrameGeometry(&self) -> Option<MouseFrameGeometryRef> {
        self.dispatcher.units.event_handling.mouse_frame_geometry.borrow().clone()
    }
}

// The Document half of the wheel transaction (mouse_wheel_event_manager.cc:
// 44,98,102-103,140-143).
impl PageWheelDocumentQuery<'_, '_, '_> {
    fn HasLayoutView(&self) -> bool {
        self.FrameGeometry()
            .is_some_and(|geometry| geometry.HasFrameView())
    }

    fn Window(&self) -> WheelEventWindow {
        WheelEventWindow {
            view: self.dispatcher.targets.WindowView(),
            device_pixel_ratio: self
                .FrameGeometry()
                .and_then(|geometry| geometry.DevicePixelRatio())
                .unwrap_or(1.0),
            coordinates: self.dispatcher.MouseCoordinateContext(),
            intervention: None,
        }
    }

    fn IsVerticalScrollEnforced(&self) -> bool {
        // Rechrom has no Document vertical-scroll enforcement owner. This is
        // the source field's default value, not an adapter policy branch.
        false
    }

    /// doc->GetLayoutView()->HitTest(location, result)
    /// (mouse_wheel_event_manager.cc:139-143): LayoutView::HitTest of this
    /// frame's own Document (its PrePaintClean lifecycle, then the
    /// translated PaintLayer hit test, layout_view.cc:131-231), at the point
    /// FindTargetNode converted into this frame (LocalFrameView::
    /// ConvertFromRootFrame). The same entry serves the local root and a
    /// child frame the wheel was routed to; the request has no
    /// kAllowChildFrameContent, so the hit stays in this frame's Document.
    fn HitTest(
        &self,
        location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        request: &interaction_hit_testing::core::layout::hit_test_request::HitTestRequest<'_, (), ()>,
    ) -> WheelHitTestResult {
        use crate::hit_testing_unit::pointer_hit_test::PointerGeometryError;
        let none = WheelHitTestResult {
            inner_node: None,
            over_scrollbar: false,
        };
        let Some(geometry) = self.dispatcher.units.PointerGeometry() else {
            return none;
        };
        let hit = match geometry.HitTestInLocalFrame(location.clone(), request.GetType()) {
            Ok(hit) => hit,
            // A frame without its LayoutView or first layout hits nothing.
            Err(PointerGeometryError::NoLayout | PointerGeometryError::Detached) => return none,
            Err(error) => {
                self.error.set(Some(error));
                return none;
            }
        };
        // HitTestResult::InnerNode, a Node of this Document (the scrollbar
        // step of LayoutView::HitTestNoLifecycleUpdate already named the
        // scrollbar's owner).
        let inner_node = hit.result.InnerNode().and_then(|node| {
            let same_document = {
                let owner = self.dispatcher.document.borrow();
                node.ArenaId() == owner.GetDocument().ArenaId()
            };
            if same_document {
                self.dispatcher.targets.LiveTarget(*node)
            } else {
                None
            }
        });
        WheelHitTestResult {
            inner_node,
            over_scrollbar: hit.result.GetScrollbar().is_some(),
        }
    }
}

struct PageWheelFrameView {
    frame: Option<MouseFrameGeometryRef>,
}

// LocalFrameView::ConvertFromRootFrame (mouse_wheel_event_manager.cc:137-138).
impl PageWheelFrameView {
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> foundation::PhysicalOffset {
        let point = PointF::new(point.x() as f32, point.y() as f32);
        let converted = self
            .frame
            .as_ref()
            .and_then(|frame| frame.ConvertFromRootFrame(point))
            .unwrap_or(point);
        foundation::PhysicalOffset::new(
            foundation::LayoutUnit::from_f64(f64::from(converted.x())),
            foundation::LayoutUnit::from_f64(f64::from(converted.y())),
        )
    }
}

struct PageWheelTargetQuery<'scope, 'listener, 'frame> {
    document: PageWheelDocumentQuery<'scope, 'listener, 'frame>,
    view: PageWheelFrameView,
    subframes: &'scope SubframeWheelRouting<'scope>,
    result: Cell<Option<DispatchEventResult>>,
}

impl WheelTargetQuery for PageWheelTargetQuery<'_, '_, '_> {
    fn HasLayoutView(&self) -> bool {
        self.document.HasLayoutView()
    }

    fn HitTest(
        &self,
        location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        request: &interaction_hit_testing::core::layout::hit_test_request::HitTestRequest<'_, (), ()>,
    ) -> WheelHitTestResult {
        self.document.HitTest(location, request)
    }

    fn ConvertFromRootFrame(&self, point: gfx::Point) -> foundation::PhysicalOffset {
        self.view.ConvertFromRootFrame(point)
    }

    fn DOM(&self) -> &InteractionDocument {
        &self.document.dispatcher.document
    }

    fn Targets(&self) -> &DomEventTargets {
        &self.document.dispatcher.targets
    }

    fn HasLayoutObject(&self, node: &EventTargetRef) -> bool {
        // The frame geometry still names LayoutObjects by node id.
        let Some(node_id) = HostTargetId(node) else {
            return false;
        };
        self.view
            .frame
            .as_ref()
            .is_some_and(|geometry| geometry.HasLayoutObject(node_id))
    }

    fn TargetWindow(&self, _target: &EventTargetRef) -> WheelEventWindow {
        self.document.Window()
    }

    fn IsVerticalScrollEnforced(&self, _target: &EventTargetRef) -> bool {
        self.document.IsVerticalScrollEnforced()
    }

    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        event: &EventRef,
    ) -> NativeDispatchEventResult {
        if HostTargetId(target).is_none() {
            return NativeDispatchEventResult::kNotCanceled;
        }
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        let (native, result) =
            ports::DispatchCanonicalWithResult(self.document.dispatcher, event.clone(), target);
        self.result.set(Some(result));
        native
    }

    fn HandleSubframeWheelEvent(
        &self,
        target: &EventTargetRef,
        event: &WebMouseWheelEvent,
    ) -> Option<interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult>
    {
        (self.subframes)(target, SubframeWheelRequest::HandleWheelEvent(event))
    }

    fn ClearSubframeWheelTarget(&self, target: &EventTargetRef) -> bool {
        (self.subframes)(target, SubframeWheelRequest::ClearWheelTarget).is_some()
    }
}

pub(crate) struct MouseRemovalRelations<'a> {
    pub(crate) document: &'a dom::Document,
    pub(crate) targets: &'a DomEventTargets,
}

impl MouseRemovalRelations<'_> {
    // EventTarget::ToNode in this Document (no DOM reborrow: the Document
    // may be borrowed by its pre-unlink callback).
    fn Index(&self, target: &EventTargetRef) -> Option<usize> {
        target.ToNode()?.Index(self.document)
    }

    fn Target(&self, index: usize) -> Option<EventTargetRef> {
        Some(self.targets.Target(self.document.NodeHandle(index)))
    }
}

impl crate::core::input::mouse_event_manager::MouseRemovalNodeRelations
    for MouseRemovalRelations<'_>
{
    fn ParentNode(&self, node: &EventTargetRef) -> Option<EventTargetRef> {
        self.Target(self.document.Node(self.Index(node)?).Parent()?)
    }

    fn ParentOrShadowHostElement(&self, node: &EventTargetRef) -> Option<EventTargetRef> {
        self.Target(self.document.ParentOrShadowHostElement(self.Index(node)?)?)
    }

    fn IsElement(&self, node: &EventTargetRef) -> bool {
        self.Index(node).is_some_and(|index| {
            self.document.Node(index).Type() == dom::persistent_document::DOMNodeType::kElement
        })
    }

    fn IsPseudoElement(&self, node: &EventTargetRef) -> bool {
        self.Index(node)
            .is_some_and(|index| self.document.PseudoElementFacts(index).is_some())
    }

    fn IsShadowIncludingInclusiveAncestorOf(
        &self,
        ancestor: &EventTargetRef,
        node: &EventTargetRef,
    ) -> bool {
        let (Some(ancestor), Some(node)) = (self.Index(ancestor), self.Index(node)) else {
            return false;
        };
        self.document
            .IsShadowIncludingInclusiveAncestor(ancestor, node)
    }
}

/// ◇ SynchronousMutationObserver of one frame's Document
/// (core/dom/synchronous_mutation_observer.h): the Document's removal
/// notifications fan out to the frame's units in Chromium's order. The frame
/// owns the observer (`FrameEventDispatch::node_removal_observer`); the
/// observer reaches the frame's units weakly, so neither keeps the other
/// alive.
struct FrameDocumentObserver {
    targets: Rc<DomEventTargets>,
    units: std::rc::Weak<crate::frame::FrameUnits>,
}


pub(crate) struct PageBoundaryDOM<'a> {
    pub(crate) document: &'a InteractionDocument,
    pub(crate) targets: &'a DomEventTargets,
    pub(crate) listener_interest: &'a Rc<RefCell<Option<EventListenerInterestRef>>>,
}

impl PageBoundaryDOM<'_> {
    fn Interest(
        &self,
        target: &EventTargetRef,
    ) -> Option<(
        EventListenerInterestRef,
        dom::Node,
        u64,
    )> {
        let interest = self.listener_interest.borrow().as_ref()?.clone();
        let (document, target) = ListenerKey(self.targets, target)?;
        Some((interest, document, target))
    }
}

/// The WebAPI listener key of a Node or Window target: its Document node and
/// host id (the u64 seam until WebAPI listeners are keyed by `dom::Node`).
pub(crate) fn ListenerKey(
    targets: &DomEventTargets,
    target: &EventTargetRef,
) -> Option<(dom::Node, u64)> {
    let id = HostTargetId(target)?;
    let document = match target.ToNode() {
        Some(node) => targets.ReadDocument(|document| {
            (document.ArenaId() == node.ArenaId()).then(|| document.RootHandle())
        })?,
        None => targets.WindowDocumentNode(target)?,
    };
    Some((document, id))
}

impl BoundaryEventDOM for PageBoundaryDOM<'_> {
    fn IsInDocument(&self, target: &EventTargetRef) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let relations = MouseRemovalRelations {
            document,
            targets: self.targets,
        };
        relations
            .Index(target)
            .is_some_and(|index| document.IsConnectedToDocument(index))
    }

    fn FlatTreeAncestorChain(&self, target: &EventTargetRef) -> BoundaryAncestorChainSnapshotRef {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let relations = MouseRemovalRelations {
            document,
            targets: self.targets,
        };
        let mut ancestors = Vec::new();
        let mut current = relations.Index(target);
        while let Some(index) = current {
            if let Some(target) = relations.Target(index) {
                ancestors.push(target);
            }
            current = document.FlatTreeParent(index);
        }
        Rc::new(BoundaryAncestorChainSnapshot::new(ancestors))
    }

    fn HasCapturingEventListeners(&self, target: &EventTargetRef, event_type: &str) -> bool {
        self.Interest(target)
            .is_some_and(|(interest, document, target)| {
                interest.HasCapturingEventListeners(document, target, event_type)
            })
    }
}

pub(crate) struct PageMouseBoundaryDispatch<'a, 'listener, 'frame> {
    pub(crate) dispatcher: &'a EventDispatcher<'listener, 'frame>,
    pub(crate) coordinates: MouseCoordinateContext,
    pub(crate) result: Cell<Option<DispatchEventResult>>,
}

impl crate::core::input::mouse_event_manager::MouseFrameDispatch
    for PageMouseBoundaryDispatch<'_, '_, '_>
{
    fn DocumentWindow(&self, node: &EventTargetRef) -> Option<AbstractViewRef> {
        // node->GetDocument().domWindow(): only the current Document has
        // this Window.
        let owner = self.dispatcher.document.borrow().GetDocument().ArenaId();
        (self.dispatcher.targets.DocumentArenaId(node) == Some(owner))
            .then(|| self.dispatcher.targets.WindowView())
    }

    fn CoordinateContext(&self) -> MouseCoordinateContext {
        self.coordinates.clone()
    }

    fn SourceCapabilities(
        &self,
        _: &AbstractViewRef,
        from_touch: bool,
    ) -> InputDeviceCapabilitiesRef {
        self.dispatcher.targets.InputDeviceCapabilities(from_touch)
    }

    fn HasEventListeners(&self, target: &EventTargetRef, event_type: &str) -> bool {
        self.dispatcher.HasEventListeners(target, event_type)
    }

    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        event: &EventRef,
    ) -> NativeDispatchEventResult {
        if HostTargetId(target).is_none() {
            return NativeDispatchEventResult::kNotCanceled;
        }
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        let (native, result) =
            ports::DispatchCanonicalWithResult(self.dispatcher, event.clone(), target);
        self.result.set(Some(result));
        native
    }

    fn IsConnected(&self, node: &EventTargetRef) -> bool {
        let owner = self.dispatcher.document.borrow();
        let document = owner.GetDocument();
        let relations = MouseRemovalRelations {
            document,
            targets: &self.dispatcher.targets,
        };
        relations
            .Index(node)
            .is_some_and(|index| document.IsConnectedToDocument(index))
    }

    fn SameDocument(&self, a: &EventTargetRef, b: &EventTargetRef) -> bool {
        // a->GetDocument() == b->GetDocument().
        self.dispatcher.targets.DocumentArenaId(a) == self.dispatcher.targets.DocumentArenaId(b)
    }

    fn CommonAncestorForClick(
        &self,
        a: &EventTargetRef,
        b: &EventTargetRef,
    ) -> Option<EventTargetRef> {
        let owner = self.dispatcher.document.borrow();
        let document = owner.GetDocument();
        let relations = MouseRemovalRelations {
            document,
            targets: &self.dispatcher.targets,
        };
        let mut ancestors = std::collections::HashSet::new();
        let mut current = Some(relations.Index(a)?);
        while let Some(index) = current {
            ancestors.insert(index);
            current = document.FlatTreeParent(index);
        }
        let mut current = Some(relations.Index(b)?);
        while let Some(index) = current {
            if ancestors.contains(&index) {
                return relations.Target(index);
            }
            current = document.FlatTreeParent(index);
        }
        None
    }

    fn LightDismissFromClickEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::LightDismissFromClickEnabled()
    }

    fn HandlePopoverLightDismissForClick(&self, _: &EventTargetRef, _: &EventTargetRef) {
        debug_assert!(!self.LightDismissFromClickEnabled());
    }

    fn HandleDialogLightDismissForClick(
        &self,
        _: &interaction_event_dispatch::core::events::pointer_event_factory::PointerTargetRef,
        _: &interaction_event_dispatch::core::events::pointer_event_factory::PointerTargetRef,
    ) {
        debug_assert!(!self.LightDismissFromClickEnabled());
    }

    fn View(&self) -> Option<AbstractViewRef> {
        Some(self.dispatcher.targets.WindowView())
    }

    fn IsInDocument(&self, target: &EventTargetRef) -> bool {
        let owner = self.dispatcher.document.borrow();
        let document = owner.GetDocument();
        let relations = MouseRemovalRelations {
            document,
            targets: &self.dispatcher.targets,
        };
        relations
            .Index(target)
            .is_some_and(|index| document.IsConnectedToDocument(index))
    }

    fn OwnerDocument(&self, target: &EventTargetRef) -> EventTargetRef {
        self.dispatcher
            .targets
            .OwnerDocumentTarget(target)
            .expect("pointer target belongs to the current canonical Document")
    }

    fn HasPointerEventListeners(&self, target: &EventTargetRef, event_type: &str) -> bool {
        self.dispatcher.HasEventListeners(target, event_type)
    }

    fn DispatchPointerEvent(
        &self,
        target: &EventTargetRef,
        event: &PointerEventRef,
    ) -> interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult {
        use interaction_event_dispatch::core::input::event_handling_util::ToWebInputEventResult;
        let event_ref = EventRef::FromShared(event.clone());
        event_ref.borrow_mut().BaseEventMut().SetTrusted(true);
        ToWebInputEventResult(
            crate::core::input::mouse_event_manager::MouseFrameDispatch::DispatchEvent(
                self, target, &event_ref,
            ),
        )
    }

    fn DispatchMouseEvent(
        &self,
        mouse: &Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
        target: &EventTargetRef,
        event_type: &str,
        event: &WebMouseEvent,
        last_position: PointF,
    ) -> interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult {
        crate::core::input::mouse_event_manager::MouseEventManager::WithState(mouse.clone())
            .DispatchMouseEventWithDispatch(
                self,
                Some(target),
                event_type,
                event,
                Some(last_position),
                None,
                false,
            )
            .1
    }

    fn SetElementUnderMouse(
        &self,
        mouse: &Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
        target: Option<&EventTargetRef>,
        event: &WebMouseEvent,
    ) {
        let boundary_dom = PageBoundaryDOM {
            document: &self.dispatcher.document,
            targets: &self.dispatcher.targets,
            listener_interest: &self.dispatcher.units.event_dispatch.listener_interest,
        };
        crate::core::input::mouse_event_manager::MouseEventManager::WithState(mouse.clone())
            .SetElementUnderMouseWithDispatch(
                &boundary_dom,
                self,
                &|target| {
                    crate::core::input::mouse_event_manager::MouseFrameDispatch::IsInDocument(
                        self, target,
                    )
                },
                foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled(),
                target,
                event,
            );
    }

    fn DispatchMouseClickIfNeeded(
        &self,
        mouse: &Rc<crate::core::input::mouse_event_manager::MouseEventManagerState>,
        target: Option<&EventTargetRef>,
        captured_target: Option<&EventTargetRef>,
        event: &WebMouseEvent,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        pointer_type: &str,
        down_target: Option<&interaction_event_dispatch::core::events::pointer_event_factory::PointerTargetRef>,
        up_target: Option<&interaction_event_dispatch::core::events::pointer_event_factory::PointerTargetRef>,
    ) {
        // PointerEventManager returns the merged pointerup/mouseup disposition;
        // click is synchronously dispatched afterwards but does not replace it.
        let release_result = self.result.get();
        crate::core::input::mouse_event_manager::MouseEventManager::WithState(mouse.clone())
            .DispatchMouseClickIfNeededWithDispatch(
                self,
                target,
                captured_target,
                event,
                pointer_id,
                pointer_type,
                down_target,
                up_target,
            );
        self.result.set(release_result);
    }
}

impl FrameDocumentObserver {
    fn Observed<'a>(&'a self, document: &'a dom::Document, units: &'a crate::frame::FrameUnits)
        -> crate::engine::components::ObservedDocument<'a> {
        crate::engine::components::ObservedDocument { document, units, targets: &self.targets }
    }
}

impl dom::node_removal_observer::DocumentNodeRemovalObserver for FrameDocumentObserver {
    // Document::DidSplitTextNode / DidMergeTextNodes: SelectionEditor's
    // DidSplitTextNode / DidMergeTextNodes (selection_editor.cc).
    fn DidSplitTextNode(&self, document: &dom::Document, old: usize) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(selection) = &units.components.selection {
            selection.DidSplitTextNode(&self.Observed(document, &units), old);
        }
    }
    fn DidMergeTextNodes(
        &self,
        document: &dom::Document,
        merged: usize,
        removed: usize,
        removed_index: usize,
        old_length: usize,
    ) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(selection) = &units.components.selection {
            selection.DidMergeTextNodes(&self.Observed(document, &units), merged, removed, removed_index, old_length);
        }
    }
    // Document::NotifyUpdateCharacterData: SelectionEditor::
    // DidUpdateCharacterData (selection_editor.cc) keeps the frame's DOM
    // selection inside the replaced text.
    fn DidUpdateCharacterData(
        &self,
        document: &dom::Document,
        node: usize,
        offset: usize,
        old_length: usize,
        new_length: usize,
    ) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(selection) = &units.components.selection {
            selection.DidUpdateCharacterData(&self.Observed(document, &units), node, offset, old_length, new_length);
        }
    }
    // Document::NodeWillBeRemoved, document.cc:6431-6478. The DOM calls this
    // after Range's fixup (document.cc:6455-6457) for the connected subtree
    // root; the frame's part runs in the source's order:
    // frame->Selection().NodeWillBeRemoved (document.cc:6461), then
    // frame->GetEventHandler().NodeWillBeRemoved (document.cc:6462-6464,
    // event_handler.h:92-95: MouseEventManager, then PointerEventManager),
    // then page->GetDragCaret().NodeWillBeRemoved (document.cc:6467-6471).
    fn NodeWillBeRemoved(&self, document: &dom::Document, node: usize) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let ctx = self.Observed(document, &units);
        if let Some(selection) = &units.components.selection {
            selection.NodeWillBeRemoved(&ctx, node);
        }
        if let Some(handling) = &units.components.handling {
            handling.NodeWillBeRemoved(&ctx, node);
        }
        if document.IsActive() {
            if let Some(editing) = &units.components.editing {
                editing.DragCaretNodeWillBeRemoved(&ctx, node);
            }
        }
    }

    // Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822), from
    // ContainerNode::RemoveChild / RemoveChildren before WillRemoveChild,
    // with no DOM borrow held: ◆ FocusUnit clears the focus the removal
    // takes with it, dispatching blur and focusout synchronously.
    fn RemoveFocusedElementOfSubtree(&self, node_id: u64, among_children_only: bool) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(focus) = &units.components.focus {
            let frame = crate::frame::Interaction::ForFrameUnits(units.clone());
            focus.RemoveSubtree(&frame, &self.targets.DocumentOwner(), node_id, among_children_only);
        }
    }

    // Element::RemovedFrom → EventHandler::ElementRemoved
    // (event_handler.cc:1642-1648), for every removed element of the subtree:
    // PointerEventManager first (the DOM does not call this during a
    // state-preserving atomic move), then the ◆ ScrollingUnit's
    // MouseWheelEventManager drops a wheel latch on the element.
    fn ElementRemoved(&self, document: &dom::Document, node: usize) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let ctx = self.Observed(document, &units);
        if let Some(handling) = &units.components.handling {
            handling.ElementRemoved(&ctx, node);
        }
        if let Some(scroll) = &units.components.scrolling {
            scroll.ElementRemoved(&ctx, node);
        }
    }
}

pub(crate) mod ports;
// cpp: interaction/event_dispatcher.h:16-21
#[derive(Clone, Copy, Default, Debug)]
pub struct DispatchEventResult {
    pub target_node_id: Option<u64>,
    pub default_prevented: bool,
    pub propagation_stopped: bool,
    pub default_handled: bool,
}
/// The canonical dispatch identities and path factory for one retained DOM
/// owner. Interaction retains its lazy slot across ordinary event transactions.
/// The source queue retains pending Events only for its active queue scopes;
/// no copied path snapshot or listener invocation is stored here.
pub struct PageDispatchState {
    pub(crate) document: InteractionDocument,
    pub(crate) root: dom::Node,
    pub(crate) targets: Rc<DomEventTargets>,
    pub(crate) paths: DomEventPaths,
    pub(crate) scoped_queue: Rc<ScopedEventQueueOwner>,
}
impl PageDispatchState {
    pub(crate) fn ForDocument(
        slot: &RefCell<Option<Rc<Self>>>,
        document: InteractionDocument,
        listener_interest: Rc<RefCell<Option<EventListenerInterestRef>>>,
    ) -> Rc<Self> {
        let root = document.borrow().GetDocument().RootHandle();
        if let Some(state) = slot.borrow().as_ref() {
            if Rc::ptr_eq(&state.document, &document) && state.root == root {
                return state.clone();
            }
        }
        let targets = DomEventTargets::new(document.clone());
        let paths = DomEventPaths::new(
            targets.clone(),
            Rc::new(move |target, event_type| {
                listener_interest
                    .borrow()
                    .as_ref()
                    .is_some_and(|interest| interest.HasEventListeners(root, target, event_type))
            }),
        );
        let state = Rc::new(Self {
            document,
            root,
            targets,
            paths,
            scoped_queue: ScopedEventQueueOwner::new(),
        });
        *slot.borrow_mut() = Some(state.clone());
        state
    }

    pub(crate) fn MatchesDocument(&self, document: &InteractionDocument) -> bool {
        Rc::ptr_eq(&self.document, document)
            && self.root == document.borrow().GetDocument().RootHandle()
    }

    pub(crate) fn ResolveTarget(&self, node_id: u64) -> Option<EventTargetRef> {
        self.targets.ResolveTarget(node_id)
    }

    pub(crate) fn Targets(&self) -> Rc<DomEventTargets> {
        self.targets.clone()
    }

    /// The frame's ◇ SynchronousMutationObserver for this Document.
    pub(crate) fn DocumentObserver(
        &self,
        units: Rc<crate::frame::FrameUnits>,
    ) -> Rc<dyn dom::node_removal_observer::DocumentNodeRemovalObserver> {
        Rc::new(FrameDocumentObserver {
            targets: self.targets.clone(),
            units: Rc::downgrade(&units),
        })
    }
}
/// ◆ EventDispatchUnit: the frame's event dispatcher for its current
/// Document, constructed once per Document and kept by the frame's
/// `FrameEventDispatch` (`event_dispatch_unit.rs`). It holds only durable
/// owners: the Document, its dispatch state (EventTargets, event paths and the
/// scoped event queue), the DOM mutation emitter, the Document's focus
/// owner and the frame's FrameSelection. Nothing of one input lives here;
/// a dispatch takes the input's [`DispatchTurn`].
pub struct FrameEventDispatcher {
    pub(crate) state: Rc<PageDispatchState>,
    pub(crate) document: InteractionDocument,
    pub(crate) emit: InteractionDOMMutationEmitter,
    pub(crate) targets: Rc<DomEventTargets>,
    pub(crate) paths: DomEventPaths,
    pub(crate) scoped_queue: Rc<ScopedEventQueueOwner>,
    /// ◆ FocusUnit: the Document's one focus owner (`DocumentFocus`), kept
    /// under its former name: the Document's live Layout, lifecycle and
    /// FrameSelection are read through it at every focus-dependent step.
    pub(crate) focus_services: Option<Rc<interaction_focus::core::dom::document_focus::DocumentFocus>>,
    /// ◆ EditingUnit: the frame's FrameSelection for the current Document.
    pub(crate) frame_selection: Option<Rc<crate::editing_unit::frame_selection::PageFrameSelection>>,
}

impl FrameEventDispatcher {
    /// The frame's dispatcher kept in `slot` when it still belongs to the same
    /// Document state, focus owner and FrameSelection; else a new one
    /// replacing it (a new Document was bound).
    pub(crate) fn ForDocument(
        slot: &RefCell<Option<Rc<Self>>>,
        state: Rc<PageDispatchState>,
        output: &crate::interaction_contract::InteractionOutputEmitter,
        focus_services: Option<Rc<interaction_focus::core::dom::document_focus::DocumentFocus>>,
        frame_selection: Option<Rc<crate::editing_unit::frame_selection::PageFrameSelection>>,
    ) -> Rc<Self> {
        fn same_owner<T>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        if let Some(dispatcher) = slot.borrow().as_ref() {
            if Rc::ptr_eq(&dispatcher.state, &state)
                && same_owner(&dispatcher.focus_services, &focus_services)
                && same_owner(&dispatcher.frame_selection, &frame_selection)
            {
                return dispatcher.clone();
            }
        }
        let output = output.clone();
        let emit: InteractionDOMMutationEmitter = Rc::new(move |mutation| {
            output(crate::InteractionOutput::DocumentMutation(mutation.clone()))
        });
        let dispatcher = Rc::new(Self {
            document: state.document.clone(),
            targets: state.targets.clone(),
            paths: state.paths.clone(),
            scoped_queue: state.scoped_queue.clone(),
            state,
            emit,
            focus_services,
            frame_selection,
        });
        *slot.borrow_mut() = Some(dispatcher.clone());
        dispatcher
    }
}

/// The form-submission continuation of one turn (it captures the turn's
/// interaction stage).
pub(crate) type SubmitFormContinuation<'listener> = Rc<
    dyn Fn(
            Result<
                Option<crate::input_type::PrepareFormEntryListResult>,
                crate::input_type::FormDataAdmission,
            >,
        ) + 'listener,
>;

/// The per-input part of event dispatch: what one input (or one script or
/// embedding call) lends the frame's [`FrameEventDispatcher`] for its
/// duration. Constructed at the start of the call and dropped at its end;
/// never kept by a unit.
///
/// Node::DefaultEventHandler reaches the frame's EventHandler directly
/// (node.cc:3406-3437: frame->GetEventHandler().DefaultKeyboardEventHandler,
/// StartMiddleClickAutoscroll); EventHandler's entry points take the input's
/// [`EventHandlerTurn`](crate::core::input::event_handler::EventHandlerTurn),
/// which an input turn lends here (a script or embedding turn has none).
pub struct DispatchTurn<'listener, 'frame> {
    pub(crate) script_invocation:
        Option<&'listener dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation>,
    pub(crate) listeners: Rc<RefCell<Option<EventListenerDispatcher<'listener>>>>,
    pub(crate) submit_form: Option<SubmitFormContinuation<'listener>>,
    pub(crate) editing_geometry: Option<interaction_editing::core::editing::editing_position_context::PreparedEditingGeometry<'frame>>,
    pub(crate) editing_geometry_revision: Option<u64>,
    /// The input's accumulated DOM dispatch result (EventHandler entry points).
    pub(crate) input_dispatch_result: RefCell<Option<Rc<Cell<DispatchEventResult>>>>,
    /// The input's EventHandler turn, when this turn runs an input.
    pub(crate) event_handler_turn: RefCell<
        Option<std::rc::Weak<dyn crate::core::input::event_handler::EventHandlerTurn<'frame> + 'frame>>,
    >,
    pub(crate) editing_command_event: RefCell<Option<EventRef>>,
    /// The in-flight dispatch stack: one entry per EventDispatcher::Dispatch
    /// running in this turn (a nested dispatch pushes above its caller and
    /// pops before control returns to it).
    pub(crate) in_flight: RefCell<Vec<ports::InFlightDispatch<'frame>>>,
    /// The listener scope outlives the turn's frame borrows.
    pub(crate) _scopes: std::marker::PhantomData<&'frame &'listener ()>,
}

impl<'listener, 'frame> DispatchTurn<'listener, 'frame> {
    pub(crate) fn new(
        script_invocation: Option<
            &'listener dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
        >,
        listeners: Rc<RefCell<Option<EventListenerDispatcher<'listener>>>>,
        submit_form: Option<SubmitFormContinuation<'listener>>,
        editing_geometry: Option<interaction_editing::core::editing::editing_position_context::PreparedEditingGeometry<'frame>>,
        editing_geometry_revision: Option<u64>,
    ) -> Self {
        Self {
            script_invocation,
            listeners,
            submit_form,
            editing_geometry,
            editing_geometry_revision,
            input_dispatch_result: RefCell::new(None),
            event_handler_turn: RefCell::new(None),
            editing_command_event: RefCell::new(None),
            in_flight: RefCell::new(Vec::new()),
            _scopes: std::marker::PhantomData,
        }
    }
}

/// The frame's dispatcher lent to one turn: the durable
/// [`FrameEventDispatcher`] (reached through `Deref`), the frame's units and
/// the turn's [`DispatchTurn`]. Clones share all three; it is never kept past
/// the turn.
// cpp: interaction/event_dispatcher.h:26-40
// cpp: interaction/event_dispatcher.cc:10-20
#[derive(Clone)]
pub struct EventDispatcher<'listener, 'frame> {
    /// The frame's persistent interaction state (`frame::FrameUnits`).
    pub(crate) units: Rc<crate::frame::FrameUnits>,
    pub(crate) frame: Rc<FrameEventDispatcher>,
    pub(crate) turn: Rc<DispatchTurn<'listener, 'frame>>,
}

impl std::ops::Deref for EventDispatcher<'_, '_> {
    type Target = FrameEventDispatcher;
    fn deref(&self) -> &FrameEventDispatcher {
        &self.frame
    }
}
/// Editor::Command execution failures (`interaction_editing`).
pub use interaction_editing::core::editing::editing_event_dispatch::EditorCommandError;
impl<'listener, 'frame> EventDispatcher<'listener, 'frame> {
    pub(crate) fn HandlePopupInput(
        &self,
        input: crate::engine::components::PopupInput<'_>,
    ) -> Result<(), crate::embedder::popup::PointerDomError> {
        if let Some(actions) = &self.units.components.default_actions {
            actions.HandlePopupInput(&crate::engine::components::DispatchContext(self), input)?;
        }
        Ok(())
    }

    /// LocalFrame::SetHadUserInteraction. History activation reaches the
    /// Page even when the Document has no popup or CloseWatcher stack.
    pub(crate) fn NotifyWidgetUserInteraction(&self) {
        use crate::interaction_contract::{InteractionEffect, InteractionOutput};
        let now = self.EventClock().Now();
        if let Some(actions) = &self.units.components.default_actions {
            actions.DidActivate(&crate::engine::components::DispatchContext(self), now);
        }
        self.InteractionOutput()(InteractionOutput::Effect(
            InteractionEffect::NotifyHistoryUserActivation(now),
        ));
    }

    fn HostInputElement(&self, target: Option<u64>) -> Option<u64> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let mut node = target.and_then(|id| document.FindNodeById(id));
        while let Some(index) = node {
            let current = document.Node(index);
            if current.Type() == dom::persistent_document::DOMNodeType::kElement {
                return Some(current.Id());
            }
            node = current.Parent();
        }
        None
    }

    /// Host focus enters the same retained FocusController and canonical event
    /// dispatcher as pointer/keyboard focus. This is the sole native binding
    /// port for host focus input.
    pub(crate) fn DispatchHostFocus(&self, event: &FocusEvent) -> DispatchEventResult {
        let Some(target) = self.HostInputElement(
            (event.target_node_id != 0)
                .then_some(event.target_node_id)
                .or(self.units.state.borrow().focused_element.map(dom::Element::Id)),
        ) else {
            return DispatchEventResult::default();
        };
        // ◆ FocusUnit: the Document's focus owner, with this turn's
        // dispatcher for the focus events.
        let Some(focus) = &self.focus_services else {
            return DispatchEventResult::default();
        };
        match event.r#type {
            FocusEventType::kFocus => focus.Focus(target, true, self),
            FocusEventType::kSelectFocus => {
                // TextControlElement::select: focus with kNone and restore the
                // range just set (RestoreCachedSelection). The kRestore focus
                // with preventScroll restores the same cached range without
                // the reveal and scroll-into-view kNone skips.
                use interaction_focus::core::dom::focus_params::FocusParams;
                use interaction_focus::core::html::focus_options::FocusOptions;
                let params = FocusParams {
                    r#type: interaction_focus::public::mojom::input::focus_type::FocusType::kForward,
                    options: std::rc::Rc::new(FocusOptions {
                        prevent_scroll: true,
                        focus_visible: None,
                    }),
                    ..FocusParams::default()
                };
                focus.FocusWithParams(target, &params, self);
            }
            FocusEventType::kBlur => focus.Blur(target, self),
        }
        DispatchEventResult {
            target_node_id: Some(target),
            ..Default::default()
        }
    }

    /// Native IME input is owned by the retained InputMethodController state
    /// already installed on this dispatcher. The result is projected once at
    /// the Page boundary; there is no second facade editing transaction.
    pub(crate) fn DispatchHostComposition(
        &self,
        event: &HostCompositionEvent,
    ) -> DispatchEventResult {
        let prepare = |_: u32| {
            if let Some(geometry) = self.turn.editing_geometry {
                geometry.AssertPrepared();
            }
        };
        let result = crate::editing_unit::input_method_controller::DispatchPageCompositionEvent(
            self.document.clone(),
            self,
            self.units.Editor().clone(),
            self.units.editing.selections.clone(),
            self.units.state.clone(),
            self.emit.clone(),
            self.InputMethodState()
                .clone()
                .expect("native dispatcher has InputMethodController state"),
            self.frame_selection.clone(),
            event,
            &crate::editing_unit::input_method_controller::PageCompositionGeometry(&prepare),
        );
        if event.ime_sequence != 0 {
            self.units.editing.ime_sequence.set(event.ime_sequence);
        }
        DispatchEventResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            ..Default::default()
        }
    }

    pub(crate) fn DispatchHostTextInput(&self, event: &TextInputEvent) -> DispatchEventResult {
        let prepare = |_: u32| {
            if let Some(geometry) = self.turn.editing_geometry {
                geometry.AssertPrepared();
            }
        };
        let result = crate::editing_unit::input_method_controller::DispatchPageTextInputEvent(
            self.document.clone(),
            self,
            self.units.Editor().clone(),
            self.units.editing.selections.clone(),
            self.units.state.clone(),
            self.emit.clone(),
            self.InputMethodState()
                .clone()
                .expect("native dispatcher has InputMethodController state"),
            self.frame_selection.clone(),
            event,
            &crate::editing_unit::input_method_controller::PageCompositionGeometry(&prepare),
        );
        if event.ime_sequence != 0 {
            self.units.editing.ime_sequence.set(event.ime_sequence);
        }
        DispatchEventResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            ..Default::default()
        }
    }

    pub(crate) fn BindInputDispatchResult(&self, result: Rc<Cell<DispatchEventResult>>) {
        *self.turn.input_dispatch_result.borrow_mut() = Some(result);
    }
    pub(crate) fn FrameSelection(&self) -> &Rc<crate::editing_unit::frame_selection::PageFrameSelection> {
        self.frame_selection.as_ref().expect("native editing requires a bound selection")
    }
    /// The canonical descriptor selects source execution; native selectors
    /// never create a second name-to-operation table in the dispatcher.
    pub(crate) fn EditingSelectionState(&self) -> Rc<SelectionState> {
        self.units.editing.selections.clone()
    }
    pub(crate) fn EditingOwners(&self) -> Rc<PageEditingOwners> {
        self.units.Editor().clone()
    }
    pub(crate) fn EditorCommandMutationEmitter(&self) -> InteractionDOMMutationEmitter {
        self.emit.clone()
    }
    pub(crate) fn EditorCommandEventQueueScope<'scope>(&self) -> EventQueueScope<'scope>
    where
        'listener: 'scope,
        'frame: 'scope,
    {
        self.ScopedQueueBinding().Scope()
    }
    /// This turn's dispatcher as the frame's editing services, the receiver
    /// of `interaction_editing`'s Editor::Command execution.
    pub(crate) fn Editing(&self) -> &dyn interaction_editing::core::editing::editing_event_dispatch::EditingEventDispatch {
        self
    }
    // Editor::Command entry points (`interaction_editing`
    // commands::local_editor_commands, editor_command.cc).
    pub(crate) fn ExecuteEditorCommand(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
    ) -> Result<bool, EditorCommandError> {
        self.Editing().ExecuteEditorCommand(command)
    }
    pub(crate) fn ExecuteEditorCommandWithValue(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        self.Editing().ExecuteEditorCommandWithValue(command, value)
    }
    pub(crate) fn ExecuteEditorCommandFromSource(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
        value: &str,
        source: interaction_editing::core::editing::commands::editor_command_table::EditorCommandSource,
    ) -> Result<bool, EditorCommandError> {
        self.Editing()
            .ExecuteEditorCommandFromSource(command, value, source)
    }
    pub(crate) fn EditorCommandSupported(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
        source: interaction_editing::core::editing::commands::editor_command_table::EditorCommandSource,
    ) -> bool {
        self.Editing().EditorCommandSupported(command, source)
    }
    pub(crate) fn EditorCommandEnabled(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
        source: interaction_editing::core::editing::commands::editor_command_table::EditorCommandSource,
    ) -> Result<bool, EditorCommandError> {
        self.Editing().EditorCommandEnabled(command, source)
    }
    pub(crate) fn EditorCommandState(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
        source: interaction_editing::core::editing::commands::editor_command_table::EditorCommandSource,
    ) -> Result<
        interaction_editing::core::editing::commands::editor_command_table::EditingTriState,
        EditorCommandError,
    > {
        self.Editing().EditorCommandState(command, source)
    }
    pub(crate) fn EditorCommandValue(
        &self,
        command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
        source: interaction_editing::core::editing::commands::editor_command_table::EditorCommandSource,
    ) -> Result<String, EditorCommandError> {
        self.Editing().EditorCommandValue(command, source)
    }
    pub(crate) fn TidyUpHtmlStructure(&self) -> Result<(), EditorCommandError> {
        self.Editing().TidyUpHtmlStructure()
    }
    // Source: editor_key_bindings.cc:51-62; editing_utilities.cc:1006-1016.
    pub(crate) fn EditingKeyboardWritingMode(
        &self,
    ) -> Result<foundation::WritingMode, &'static str> {
        use crate::editing_unit::frame_selection::{CompositionTextQuery, CompositionTextResult};
        let Some(selection) = &self.frame_selection else {
            return Ok(foundation::WritingMode::kHorizontalTb);
        };
        let node = selection
            .Current()
            .and_then(|selection| selection.focus.node_id)
            .or(self.units.state.borrow().focused_element.map(dom::Element::Id));
        let Some(node) = node else {
            return Ok(foundation::WritingMode::kHorizontalTb);
        };
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let Some(index) = document.FindNodeById(node) else {
                return Ok(foundation::WritingMode::kHorizontalTb);
            };
            if document.Node(index).Type() == dom::persistent_document::DOMNodeType::kElement {
                return Ok(document
                    .ResolvedStyleFor(index)
                    .and_then(|style| style.ComputedStyle())
                    .map_or(foundation::WritingMode::kHorizontalTb, |style| {
                        style.GetWritingMode()
                    }));
            }
        }
        // Text/Document nodes use their own native LayoutObject style. An
        // ancestor's CSSOM style is not a replacement for that source owner.
        match selection.CompositionText(CompositionTextQuery::NodeWritingMode(node))
        {
            Some(CompositionTextResult::NodeWritingMode(mode)) => {
                Ok(mode.unwrap_or(foundation::WritingMode::kHorizontalTb))
            }
            _ => Err("Editor keyboard resident writing-mode geometry"),
        }
    }
    pub(crate) fn EventClock(
        &self,
    ) -> &dyn interaction_event_dispatch::core::dom::events::event::EventClock {
        self.units.event_dispatch.clock.as_ref()
    }
    pub(crate) fn MouseCoordinateContext(&self) -> MouseCoordinateContext {
        let window = self.targets.WindowView();
        MouseCoordinateContext {
            views: self.units.event_handling.mouse_frame_geometry.borrow().as_ref().map(|frame| {
                Rc::new(PageMouseViewGeometry {
                    window,
                    window_document: self.targets.WindowDocument(),
                    frame: frame.clone(),
                }) as Rc<dyn MouseViewGeometry>
            }),
        }
    }

    /// The frame's dispatcher `frame` lent to `turn`.
    pub(crate) fn ForTurn(
        units: Rc<crate::frame::FrameUnits>,
        frame: Rc<FrameEventDispatcher>,
        turn: Rc<DispatchTurn<'listener, 'frame>>,
    ) -> Self {
        Self { units, frame, turn }
    }

    // The frame's durable owners, read from their units at the point of use
    // (each unit rebinds its slot when a Document is bound).
    pub(crate) fn InputMethodState(
        &self,
    ) -> Option<Rc<interaction_editing::core::editing::ime::input_method_controller::InputMethodControllerState>>
    {
        Some(self.units.editing.InputMethodState())
    }
    pub(crate) fn InputFrame(&self) -> Option<Rc<crate::event_handling_unit::source_input_managers::PointerFrameInputState>> {
        Some(self.units.event_handling.source_input.pointer_frame.clone())
    }
    pub(crate) fn EditorScroll(&self) -> Option<Rc<crate::scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners>> {
        self.units.scrolling.native_scroll.borrow().clone()
    }
    pub(crate) fn EventTiming(
        &self,
    ) -> Option<Rc<interaction_default::core::timing::window_performance::WindowPerformance>> {
        self.units.event_dispatch.event_timing.borrow().clone()
    }
    pub(crate) fn InteractionOutput(&self) -> &crate::interaction_contract::InteractionOutputEmitter {
        &self.units.emit
    }
    /// Lends the input's EventHandler turn to this dispatch turn, so
    /// Node::DefaultEventHandler reaches the frame's EventHandler directly.
    pub(crate) fn SetEventHandlerTurn(
        &self,
        turn: std::rc::Weak<dyn crate::core::input::event_handler::EventHandlerTurn<'frame> + 'frame>,
    ) {
        *self.turn.event_handler_turn.borrow_mut() = Some(turn);
    }
    /// LocalFrame::GetEventHandler() with the input's turn, when this turn
    /// runs an input (node.cc:3406-3437 `if (LocalFrame* frame = ...)`).
    pub(crate) fn EventHandlerForTurn(
        &self,
    ) -> Option<(
        Rc<crate::core::input::event_handler::EventHandler>,
        Rc<dyn crate::core::input::event_handler::EventHandlerTurn<'frame> + 'frame>,
    )> {
        let turn = self.turn.event_handler_turn.borrow().as_ref()?.upgrade()?;
        let handler = self.units.event_handling.CurrentEventHandler()?;
        Some((handler, turn))
    }

    pub(crate) fn ReplaceEditingCommandEvent(&self, event: Option<EventRef>) -> Option<EventRef> {
        self.turn.editing_command_event.replace(event)
    }

    /// Source EventTarget::GetAttributeEventListener read against the original
    /// retained listener map, used by ReplacementFragment's preparation gate.
    pub(crate) fn HasAttributeEventListener(&self, node: u64, event_type: &str) -> bool {
        let document = self.document.borrow().GetDocument().RootHandle();
        self.units.event_dispatch.listener_interest
            .borrow()
            .as_ref()
            .is_some_and(|interest| interest.HasAttributeEventListener(document, node, event_type))
    }

    pub(crate) fn KeyboardTargets(&self) -> Rc<DomEventTargets> {
        self.targets.clone()
    }

    pub(crate) fn KeyboardState(&self) -> Rc<RefCell<UserInteractionState>> {
        self.units.state.clone()
    }

    pub(crate) fn DispatchCanonicalKeyboardEvent(
        &self,
        target: &EventTargetRef,
        event: EventRef,
    ) -> (NativeDispatchEventResult, DispatchEventResult) {
        // KeyboardEventManager reaches this edge through Node::DispatchEvent.
        // EventTarget::DispatchEvent marks a browser-created event trusted
        // before listener dispatch; default actions are intentionally skipped
        // for an untrusted event. Keep that source lifecycle at the package
        // boundary instead of relying on each keyboard constructor to repeat
        // it.
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.DispatchCanonicalEventTarget(target, event)
    }

    /// Dispatches an already created Blink Event at `target`.
    /// `target` is a node id (0 is the Window): the u64 seam.
    pub(crate) fn DispatchNative(&self, target: u64, event: EventRef) -> NativeDispatchEventResult {
        match self.targets.ResolveTarget(target) {
            Some(target) => ports::DispatchCanonical(self, event, &target),
            None => NativeDispatchEventResult::kNotCanceled,
        }
    }

    pub(crate) fn DispatchCanonicalEventTarget(
        &self,
        target: &EventTargetRef,
        event: EventRef,
    ) -> (NativeDispatchEventResult, DispatchEventResult) {
        if HostTargetId(target).is_none() {
            return (
                NativeDispatchEventResult::kNotCanceled,
                DispatchEventResult::default(),
            );
        }
        ports::DispatchCanonicalWithResult(self, event, target)
    }

    pub(crate) fn FocusKeyboardTarget(
        &self,
        target: &EventTargetRef,
        params: &interaction_focus::core::dom::focus_params::FocusParams,
    ) {
        let Some(id) = HostTargetId(target) else {
            return;
        };
        if let Some(focus) = &self.focus_services {
            focus.FocusWithParams(id, params, self);
        }
    }

    /// Accessibility and other source callers enter the same native simulated
    /// click sequence. Missing native coordinate capabilities are reported to
    /// the caller; an element without a LayoutBox still dispatches normally.
    pub fn DispatchSimulatedClick(
        &self,
        target: u64,
        scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
    ) -> Result<
        (),
        interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput,
    > {
        ports::DispatchSimulatedWithoutUnderlying(self, target, scope)
    }

    pub(crate) fn DispatchAccessKeyAction(
        &self,
        target: &EventTargetRef,
        scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
    ) -> Result<
        (),
        interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput,
    > {
        match HostTargetId(target) {
            Some(id) => self.DispatchSimulatedClick(id, scope),
            None => Ok(()),
        }
    }

    pub(crate) fn KeyboardHadEventChanged(&self, target: &EventTargetRef) {
        let Some(node) = target.ToNode() else {
            return;
        };
        if !self
            .units.event_handling.mouse_frame_geometry
            .borrow()
            .as_ref()
            .is_some_and(|geometry| geometry.HasLayoutObject(node.Id()))
        {
            return;
        }
        let Some(element) = node.AsElement(self.document.borrow().GetDocument()) else {
            return;
        };
        self.units.state.borrow_mut().focus_visible_element = Some(element);
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .StyleStateMut()
            .impact
            .Merge(dom::style_state::StyleUpdateImpact {
                paint: true,
                ..Default::default()
            });
    }

    pub(crate) fn KeyboardFrameHasComposition(&self) -> Option<bool> {
        let focused = self.units.state.borrow().focused_element?.Id();
        Some(self.units.Editor().HasComposition(focused))
    }

    pub(crate) fn CompositionDispatchEvent(
        &self,
        target: &EventTargetRef,
        event_type: &'static str,
        data: &[u16],
        scoped: bool,
    ) {
        let mut event = CompositionEvent::newUTF16(
            event_type,
            Some(self.targets.WindowView()),
            Rc::from(data),
            &self.targets,
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        let event = EventRef::new(event);
        if scoped {
            let queue = self.ScopedQueueBinding();
            NativeEventDispatcher::DispatchScopedEventWithQueue(
                target,
                event,
                &self.paths,
                queue.as_ref(),
            );
        } else {
            self.DispatchCanonicalEventTarget(target, event);
        }
    }

    pub(crate) fn CompositionBeforeInput(
        &self,
        target: &EventTargetRef,
        input_type: NativeInputType,
        data: &[u16],
        composing: bool,
    ) -> NativeDispatchEventResult {
        let mut event = NativeInputEvent::CreateBeforeInputUTF16(
            input_type,
            Rc::from(data),
            if composing {
                EventIsComposing::kIsComposing
            } else {
                EventIsComposing::kNotComposing
            },
            None,
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        self.DispatchCanonicalEventTarget(target, EventRef::new(event))
            .0
    }

    // Source editing_utilities.cc:1750-1779.
    pub(crate) fn KeyboardBeforeInputInsertText(
        &self,
        target: Option<&EventTargetRef>,
        data: &[u16],
    ) -> Result<NativeDispatchEventResult, EditorCommandError> {
        let Some(target) = target else {
            return Ok(NativeDispatchEventResult::kNotCanceled);
        };
        let ranges = self.Editing().TextInputTargetRanges(target)?;
        let mut event = NativeInputEvent::CreateBeforeInputUTF16(
            NativeInputType::kInsertText,
            Rc::from(data),
            EventIsComposing::kNotComposing,
            ranges.as_deref(),
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        Ok(self
            .DispatchCanonicalEventTarget(target, EventRef::new(event))
            .0)
    }

    pub(crate) fn CompositionEventQueueScope<'scope>(&self) -> EventQueueScope<'scope>
    where
        'listener: 'scope,
        'frame: 'scope,
    {
        self.ScopedQueueBinding().Scope()
    }

    pub(crate) fn CompositionEventsAreScoped(&self) -> bool {
        self.scoped_queue.ShouldQueueEvents()
    }

    pub(crate) fn CompositionDispatchInputWithTransfer(
        &self,
        target: u64,
        data: Option<&[u16]>,
        input_type: NativeInputType,
        composing: bool,
        transfer: Option<Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>>,
    ) -> DispatchEventResult {
        // input_event.cc:191-203 CreateInput keeps a null `data` String null.
        let mut event = if let Some(transfer) = transfer {
            NativeInputEvent::CreateInputWithDataTransfer(
                input_type,
                Some(transfer),
                EventIsComposing::kNotComposing,
                None,
                self.units.event_dispatch.clock.as_ref(),
            )
        } else {
            NativeInputEvent::CreateInputDataUTF16(
                input_type,
                data.map(Rc::from),
                if composing {
                    EventIsComposing::kIsComposing
                } else {
                    EventIsComposing::kNotComposing
                },
                None,
                self.units.event_dispatch.clock.as_ref(),
            )
        };
        event.BaseEventMut().SetTrusted(true);
        let Some(target_node) = self.targets.ResolveTarget(target) else {
            return DispatchEventResult::default();
        };
        let queue = self.ScopedQueueBinding();
        NativeEventDispatcher::DispatchScopedEventWithQueue(
            &target_node,
            EventRef::new(event),
            &self.paths,
            queue.as_ref(),
        );
        DispatchEventResult {
            target_node_id: Some(target),
            ..Default::default()
        }
    }

    pub(crate) fn CompositionDispatchTextInput(
        &self,
        target: &EventTargetRef,
        data: &[u16],
        composing: bool,
    ) -> NativeDispatchEventResult {
        let mut event = TextEvent::new(
            Some(self.targets.WindowView()),
            data,
            if composing {
                TextEventInputType::Composition
            } else {
                TextEventInputType::Keyboard
            },
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        self.DispatchCanonicalEventTarget(target, EventRef::new(event))
            .0
    }
    // Source: typing_command.cc:100-113. This event's default is owned by
    // the initiating TypingCommand; Editor leaves IncrementalInsertion alone.
    pub(crate) fn TypingDispatchIncrementalTextInput(
        &self,
        target: &EventTargetRef,
        data: &[u16],
    ) -> NativeDispatchEventResult {
        let mut event = TextEvent::new(
            Some(self.targets.WindowView()),
            data,
            TextEventInputType::IncrementalInsertion,
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        self.DispatchCanonicalEventTarget(target, EventRef::new(event))
            .0
    }

    pub(crate) fn EditorCommandDispatchTextInput(
        &self,
        data: &[u16],
        line_break: bool,
    ) -> Option<NativeDispatchEventResult> {
        let underlying = self.turn.editing_command_event.borrow().clone();
        let target = if let Some(event) = underlying.as_ref() {
            event.borrow().BaseEvent().RawTarget()
        } else {
            self.targets
                .EventTargetNodeForDocument(self.units.state.borrow().focused_element)
        }?;
        let mut event = TextEvent::new(
            Some(self.targets.WindowView()),
            data,
            if line_break {
                TextEventInputType::LineBreak
            } else {
                TextEventInputType::Keyboard
            },
            self.units.event_dispatch.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        event.BaseEventMut().SetUnderlyingEvent(underlying);
        Some(
            self.DispatchCanonicalEventTarget(&target, EventRef::new(event))
                .0,
        )
    }

    /// The DefaultActionsUnit's borrow of this frame's dispatcher for the
    /// current turn: the live DOM owner, the unit state, the turn's script
    /// invocation and form continuation, and this dispatcher as its host.
    pub(crate) fn Context(&self) -> InputTypeContext<'frame> {
        InputTypeContext {
            anchor_navigation: self
                .InputFrame()
                .as_ref()
                .and_then(|frame| frame.anchor_navigation.borrow().clone()),
            frame_host: self.units.frame_host.borrow().as_ref().map(|binding| {
                interaction_editing::core::editing::frame_selection_view::FrameHostRef {
                    frame: binding.frame,
                    host: binding.host.clone(),
                }
            }),
            event_targets: self.targets.clone(),
            script_invocation: self.turn.script_invocation,
            selection_controller_state: self.units.event_handling.source_input.SelectionController().clone(),
            clock: self.units.event_dispatch.clock.clone(),
            output: self.units.output.borrow().clone(),
            default_action_state: self.units.default_actions.default_action_state.clone(),
            submit_form: self.turn.submit_form.clone(),
            document: self.document.clone(),
            emit_mutation: self.emit.clone(),
            interaction_state: self.units.state.clone(),
            host: Rc::new(self.clone()),
        }
    }

    /// The frame's Document focus owner (FocusUnit) lent to this turn's
    /// focus event dispatcher, for the default actions' focus edges.
    pub(crate) fn DefaultActionsFocus(&self) -> Option<interaction_focus::core::dom::document_focus::DocumentFocusTurn<'frame>> {
        Some(self.focus_services.as_ref()?.ForTurn(Rc::new(self.clone())))
    }

    pub(crate) fn HasEventListeners(&self, target: &EventTargetRef, event_type: &str) -> bool {
        let Some((document, target)) = ListenerKey(&self.targets, target) else {
            return false;
        };
        self.units.event_dispatch.listener_interest
            .borrow()
            .as_ref()
            .is_some_and(|interest| interest.HasEventListeners(document, target, event_type))
    }
    pub(crate) fn FormStateEventQueueScope<'scope>(
        &self,
    ) -> interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'scope>
    where
        'listener: 'scope,
        'frame: 'scope,
    {
        self.ScopedQueueBinding().Scope()
    }
    fn ScopedQueueBinding<'scope>(&self) -> Rc<ScopedEventQueueBinding<'scope>>
    where
        'listener: 'scope,
        'frame: 'scope,
    {
        let dispatcher = self.clone();
        ScopedEventQueueBinding::new(
            self.scoped_queue.clone(),
            Rc::new(move |event| {
                ports::DispatchQueued(&dispatcher, event);
            }),
        )
    }
    pub fn PrepareFormEntryList(
        &self,
        form: u64,
        submitter: Option<u64>,
        encoding: &str,
    ) -> Result<
        Option<crate::input_type::PrepareFormEntryListResult>,
        crate::input_type::FormDataAdmission,
    > {
        crate::input_type::PrepareFormEntryList(&self.Context(), form, submitter, encoding)
    }
    pub fn ResumeFormEntryList(
        &self,
        token: crate::input_type::FormSubmissionToken,
    ) -> Result<
        Option<crate::input_type::PrepareFormEntryListResult>,
        crate::input_type::FormDataAdmission,
    > {
        crate::input_type::ResumeFormEntryList(&self.Context(), token)
    }
    pub fn FinishEntryList(
        &self,
        pending: crate::input_type::PendingFormEntryList,
    ) -> Result<
        Rc<interaction_event_dispatch::core::fileapi::form_data::FormData>,
        crate::input_type::FormDataAdmission,
    > {
        crate::input_type::FinishEntryList(&self.Context(), pending)
    }
    pub fn ConstructFormEntryList(
        &self,
        form: u64,
        encoding: &str,
    ) -> Result<
        Option<Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>>,
        crate::input_type::FormDataAdmission,
    > {
        crate::input_type::ConstructFormEntryList(&self.Context(), form, encoding)
    }
    pub fn SubmitForm(
        &self,
        form: u64,
        submitter: Option<u64>,
        dispatch_event: bool,
    ) -> Result<(), crate::input_type::RequestSubmitError> {
        if dispatch_event {
            crate::input_type::RequestSubmit(&self.Context(), form, submitter)
        } else {
            crate::input_type::SubmitForm(&self.Context(), form, submitter, false);
            Ok(())
        }
    }
    pub(crate) fn DispatchNativeWheelEventWithResult<M: ?Sized>(
        &self,
        manager: &MouseWheelEventManager<M>,
        event: &WebMouseWheelEvent,
        subframes: &SubframeWheelRouting<'_>,
    ) -> Result<
        (
            DispatchEventResult,
            interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult,
        ),
        crate::hit_testing_unit::pointer_hit_test::PointerGeometryError,
    > {
        let frame_geometry = self.units.event_handling.mouse_frame_geometry.borrow().clone();
        let query = PageWheelTargetQuery {
            document: PageWheelDocumentQuery {
                dispatcher: self,
                error: Cell::new(None),
            },
            view: PageWheelFrameView {
                frame: frame_geometry,
            },
            subframes,
            result: Cell::new(None),
        };
        let input_result = manager.HandleWheelEvent(event, &query);
        if let Some(error) = query.document.error.get() {
            return Err(error);
        }
        Ok((query.result.get().unwrap_or_default(), input_result))
    }
}

/// The frame's DOM dispatch as core/input names it (`LocalFrameDOMDispatch`).
impl crate::core::input::event_handler::LocalFrameDOMDispatch for EventDispatcher<'_, '_> {
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> NativeDispatchEventResult {
        self.DispatchCanonicalEventTarget(target, event).0
    }
    fn DispatchScopedEvent(&self, target: &EventTargetRef, event: EventRef) {
        interaction_event_dispatch::core::dom::node::Node::DispatchScopedEvent(
            target,
            event,
            &self.paths,
            self,
        );
    }
    fn DispatchSimulatedClick(
        &self,
        target: &EventTargetRef,
        underlying: Option<&EventRef>,
        scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
    ) -> Result<(), interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput>
    {
        let Some(id) = HostTargetId(target) else {
            return Ok(());
        };
        match underlying {
            Some(underlying) => ports::DispatchSimulated(self, id, underlying),
            None => ports::DispatchSimulatedWithoutUnderlying(self, id, scope),
        }
    }
    fn Clock(&self) -> &dyn interaction_event_dispatch::core::dom::events::event::EventClock {
        self.units.event_dispatch.clock.as_ref()
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        self.targets.clone()
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        self.FrameSelection().clone()
    }
    fn FocusedNodeId(&self) -> Option<u64> {
        self.units.state.borrow().focused_element.map(dom::Element::Id)
    }
    fn EventTargetForNode(
        &self,
        node: &dom::Node,
    ) -> Option<EventTargetRef> {
        if node.ArenaId() != self.targets.DocumentOwner().borrow().GetDocument().ArenaId() {
            return None;
        }
        self.targets.LiveTarget(*node)
    }
    fn NodeForEventTarget(
        &self,
        target: &EventTargetRef,
    ) -> Option<dom::Node> {
        // EventTarget::ToNode.
        target.ToNode()
    }
    fn IsElementNode(&self, node: dom::Node) -> bool {
        node.IsElementNode(self.targets.DocumentOwner().borrow().GetDocument())
    }
    fn NodeHasLayoutObject(&self, node: dom::Node) -> bool {
        let geometry = self.units.PointerGeometry();
        // No resident layout yet: the node has no LayoutObject.
        geometry
            .and_then(|geometry| geometry.EventHandlerHitTestNode(node.Id()).ok().flatten())
            .is_some_and(|hit| hit.layout_object.is_some())
    }
    fn HoverElement(&self) -> Option<dom::Node> {
        let element = self.units.state.borrow().hover_element?;
        let owner = self.targets.DocumentOwner();
        let live = element.Index(owner.borrow().GetDocument()).is_some();
        live.then_some(element.AsNode())
    }
    fn HasActiveElement(&self) -> bool {
        self.units.state.borrow().active_element.is_some()
    }
    fn HasFrame(&self) -> bool {
        self.document.borrow().GetDocument().IsActive()
    }
    fn UpdateDocumentHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        node: Option<&dom::Node>,
    ) {
        let node = node.map(|node| {
            let target = crate::core::input::event_handler::LocalFrameDOMDispatch::EventTargetForNode(
                self, node,
            )
            .expect("hover target belongs to the frame's Document");
            target.ToNode().expect("hover target retains its canonical node identity")
        });
        let update = self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .UpdateHoverActiveState(active, update_active_chain, node);
        let mut state = self.units.state.borrow_mut();
        state.hover_element = update.hover_element;
        state.active_element = update.active_element;
    }
}
