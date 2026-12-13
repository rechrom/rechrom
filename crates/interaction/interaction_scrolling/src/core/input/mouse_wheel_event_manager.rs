// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/mouse_wheel_event_manager.h:1-55
// Source: third_party/blink/renderer/core/input/mouse_wheel_event_manager.cc:1-254
// Rust modules replace includes/namespaces/GC annotations. Shared handles keep
// the same frame, target, scroll manager and scrollable identities.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use foundation::{ PhysicalOffset};
use interaction_event_dispatch::core::dom::events::event::{EventRef, EventTargetRef};
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::dom::events::node_event_targets::{
    DomEventTargets, InteractionDocument,
};
use interaction_event_dispatch::core::events::wheel_event::{WheelEvent, WheelEventWindow};
use interaction_event_dispatch::core::input::event_handling_util::ToWebInputEventResult;
pub use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_hit_testing::core::layout::hit_test_request::HitTestRequest;
use interaction_input::public::common::input::web_mouse_wheel_event::{
    EventAction, WebMouseWheelEvent,
};

use crate::core::frame::local_frame_scroll::{
    FrameWheelScrollableArea, FrameWheelScrollableTraversal, LocalRootWheelFrame,
};

// Source: mouse_wheel_event_manager.cc:145-157
pub struct WheelHitTestResult {
    pub inner_node: Option<EventTargetRef>,
    pub over_scrollbar: bool,
}

// The production Page lends its resident fragment cursor only for the current
// synchronous input transaction. Keep the source target-selection algorithm in
// this manager while borrowing its Document/View/Node owners call-scoped; the
// manager retains only the selected EventTarget identity across wheel phases.
// Kept: Blink EventHandler::HitTestResultAtLocation of MouseWheelEventManager (mouse_wheel_event_manager.cc), impl in interaction (event_dispatch_unit dispatcher).
pub trait WheelTargetQuery {
    /// Document::GetLayoutView() != nullptr (mouse_wheel_event_manager.cc:44).
    fn HasLayoutView(&self) -> bool;
    /// Document's Layout hit test (mouse_wheel_event_manager.cc:140-143).
    /// Returns the two facts read by this source without publishing a second
    /// Layout tree.
    fn HitTest(
        &self,
        location: &HitTestLocation,
        request: &HitTestRequest<'_, (), ()>,
    ) -> WheelHitTestResult;
    /// LocalFrameView::ConvertFromRootFrame (mouse_wheel_event_manager.cc:137-138).
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> PhysicalOffset;
    /// The frame's live DOM owner and its one EventTarget registry: the
    /// manager reads node type, flat-tree parent and documentElement from them
    /// as Blink reads its Node members (mouse_wheel_event_manager.cc:145-157).
    fn DOM(&self) -> &InteractionDocument;
    fn Targets(&self) -> &DomEventTargets;
    /// Node::GetLayoutObject() != nullptr (mouse_wheel_event_manager.cc:149):
    /// a Layout fact, answered from the lent resident layout.
    fn HasLayoutObject(&self, node: &EventTargetRef) -> bool;
    fn TargetWindow(&self, target: &EventTargetRef) -> WheelEventWindow;
    fn IsVerticalScrollEnforced(&self, target: &EventTargetRef) -> bool;
    fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef) -> DispatchEventResult;
    /// event_handling_util::SubframeForTargetNode(wheel_target_) then
    /// subframe->GetEventHandler().HandleWheelEvent(event)
    /// (mouse_wheel_event_manager.cc:81-85): the child LocalFrame's own
    /// EventHandler (and its MouseWheelEventManager) handles the event. None
    /// when `target` is not the owner of a local child frame.
    fn HandleSubframeWheelEvent(
        &self,
        target: &EventTargetRef,
        event: &WebMouseWheelEvent,
    ) -> Option<WebInputEventResult>;
    /// subframe->GetEventHandler().GetMouseWheelEventManager()
    /// .UpdateWheelTarget(nullptr) (mouse_wheel_event_manager.cc:167-171);
    /// false when `target` is not the owner of a local child frame.
    fn ClearSubframeWheelTarget(&self, target: &EventTargetRef) -> bool;
}

// Source: mouse_wheel_event_manager.cc:190-193,238-240
// Feature values are resolved by the embedding before this source owner runs.
#[derive(Clone, Copy, Debug)]
pub struct MouseWheelFeatures {
    pub fade_in_scrollbar_when_mouse_wheel_may_begin: bool,
    pub defer_fade_out_scrollbar_until_mouse_wheel_ended: bool,
}

pub struct MouseWheelEventManagerContext {
    // Source: mouse_wheel_event_manager.cc:202. The frame's
    // ScrollableAreaTraversal cursor (scrollable_area.cc:1526-1551); no
    // layer/fragment or scrollable list is materialized here.
    pub scrollables: Rc<FrameWheelScrollableTraversal>,
    pub features: MouseWheelFeatures,
}

impl MouseWheelEventManagerContext {
    pub fn new(scrollables: Rc<FrameWheelScrollableTraversal>, features: MouseWheelFeatures) -> Self {
        Self {
            scrollables,
            features,
        }
    }
}

// Source: mouse_wheel_event_manager.h:23-50
// M is the same ScrollManager owner supplied by the facade. This source only
// retains/traces that member; it never calls an operation on it.
pub struct MouseWheelEventManager<M: ?Sized> {
    frame_: LocalRootWheelFrame,
    wheel_target_: RefCell<Option<EventTargetRef>>,
    _scroll_manager: Rc<M>,
    fade_out_deferred_scrollables_: RefCell<HashMap<usize, Weak<FrameWheelScrollableArea>>>,
    context_: MouseWheelEventManagerContext,
}

impl<M: ?Sized> MouseWheelEventManager<M> {
    // Source: mouse_wheel_event_manager.h:26-29;
    // mouse_wheel_event_manager.cc:26-35
    // Rc/Weak destruction supplies the traced Member/WeakMember ownership.
    // The absent Clone implementation preserves the deleted source copying.
    pub fn new(
        frame: LocalRootWheelFrame,
        scroll_manager: Rc<M>,
        context: MouseWheelEventManagerContext,
    ) -> Self {
        Self {
            frame_: frame,
            wheel_target_: RefCell::new(None),
            _scroll_manager: scroll_manager,
            fade_out_deferred_scrollables_: RefCell::new(HashMap::new()),
            context_: context,
        }
    }

    // Source: mouse_wheel_event_manager.cc:37-39
    pub fn HasWheelTarget(&self) -> bool {
        self.wheel_target_.borrow().is_some()
    }
    pub fn Clear(&self) {
        self.UpdateWheelTarget(None);
    }

    /// The Page lends its Document, view and resident fragments for the
    /// synchronous transaction (`target_query`); the manager retains only the
    /// selected EventTarget across wheel phases.
    // Source: mouse_wheel_event_manager.cc:41-125
    pub fn HandleWheelEvent(
        &self,
        event: &WebMouseWheelEvent,
        target_query: &dyn WheelTargetQuery,
    ) -> WebInputEventResult {
        if !target_query.HasLayoutView() {
            return WebInputEventResult::kNotHandled;
        }
        let ended_mask = WebMouseWheelEvent::kPhaseEnded.0 | WebMouseWheelEvent::kPhaseCancelled.0;
        if event.phase.0 & ended_mask != 0 || event.momentum_phase.0 & ended_mask != 0 {
            self.UpdateWheelTargetIn(None, Some(target_query));
            return WebInputEventResult::kNotHandled;
        }

        if let Some(locked) = self.frame_.PointerLockedElement() {
            self.UpdateWheelTargetIn(Some(locked), Some(target_query));
        } else {
            let has_phase_info = event.phase != WebMouseWheelEvent::kPhaseNone
                || event.momentum_phase != WebMouseWheelEvent::kPhaseNone;
            let started_mask =
                WebMouseWheelEvent::kPhaseBegan.0 | WebMouseWheelEvent::kPhaseMayBegin.0;
            let needs_target = event.phase.0 & started_mask != 0
                || self.wheel_target_.borrow().is_none()
                || !has_phase_info;
            if needs_target {
                self.UpdateWheelTargetIn(self.FindTargetNode(event, target_query), Some(target_query));
            }
        }

        // Source: mouse_wheel_event_manager.cc:81-85. A target owning a
        // child LocalFrame routes the event to that frame's EventHandler,
        // which hit tests its own Document.
        let target = self.wheel_target_.borrow().clone();
        if let Some(target) = target {
            if let Some(result) = target_query.HandleSubframeWheelEvent(&target, event) {
                return result;
            }
        }

        if event.phase == WebMouseWheelEvent::kPhaseMayBegin {
            self.FadeInChainedScrollbarsAndDeferFadeOut();
            return WebInputEventResult::kNotHandled;
        }
        self.FadeOutScrollbarsIfNeeded();

        // Read the current target after fade-out, just as the source member is
        // read here. No RefCell borrow crosses the synchronous DOM dispatch.
        let target = self.wheel_target_.borrow().clone();
        if let Some(target) = target {
            let dom_event = Rc::new(RefCell::new(WheelEvent::CreateFromNative(
                event,
                &target_query.TargetWindow(&target),
            )));
            let dispatch_event = EventRef::FromShared(Rc::clone(&dom_event));
            // This fact must survive removal of the target by its listener.
            let should_enforce_vertical_scroll = target_query.IsVerticalScrollEnforced(&target);
            let result = target_query.DispatchEvent(&target, &dispatch_event);
            if result != DispatchEventResult::kNotCanceled {
                self.UpdateWheelTarget(None);
                let is_vertical =
                    dom_event.borrow().NativeEvent().event_action == EventAction::kScrollVertical;
                return if should_enforce_vertical_scroll && is_vertical {
                    WebInputEventResult::kNotHandled
                } else {
                    ToWebInputEventResult(result)
                };
            }
        }
        WebInputEventResult::kNotHandled
    }

    // Source: mouse_wheel_event_manager.cc:127-131
    pub fn ElementRemoved(&self, target: &EventTargetRef) {
        let is_target = self
            .wheel_target_
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, target));
        if is_target {
            self.UpdateWheelTarget(None);
        }
    }

    // Source: mouse_wheel_event_manager.cc:133-160
    fn FindTargetNode(
        &self,
        event: &WebMouseWheelEvent,
        target_query: &dyn WheelTargetQuery,
    ) -> Option<EventTargetRef> {
        debug_assert!(target_query.HasLayoutView());
        let root = event.PositionInRootFrame();
        let floored = gfx::Point::new(root.x().floor() as i32, root.y().floor() as i32);
        let point = target_query.ConvertFromRootFrame(floored);
        let request =
            HitTestRequest::<(), ()>::new(HitTestRequest::<(), ()>::kReadOnly, None);
        let location = HitTestLocation::FromPhysicalOffset(point);
        let result = target_query.HitTest(&location, &request);
        let mut node = result.inner_node;
        if node
            .as_ref()
            .is_some_and(|node| IsTextNode(target_query, node))
        {
            node = node
                .as_ref()
                .and_then(|node| FlatTreeParent(target_query, node));
            while let Some(current) = node.clone() {
                if target_query.HasLayoutObject(&current) {
                    break;
                }
                node = FlatTreeParent(target_query, &current);
            }
        }
        if node.is_none() && result.over_scrollbar {
            node = DocumentElement(target_query);
        }
        node
    }

    // Source: mouse_wheel_event_manager.cc:162-187
    fn UpdateWheelTarget(&self, target: Option<EventTargetRef>) {
        self.UpdateWheelTargetIn(target, None);
    }

    /// UpdateWheelTarget with the frame's lent Document and frame tree
    /// (`target_query`), which reaches the old target's child LocalFrame.
    /// Without it (Clear, ElementRemoved) only this frame's state changes.
    fn UpdateWheelTargetIn(
        &self,
        target: Option<EventTargetRef>,
        target_query: Option<&dyn WheelTargetQuery>,
    ) {
        let old_target = self.wheel_target_.borrow().clone();
        let unchanged = match (&old_target, &target) {
            (None, None) => true,
            (Some(old), Some(new)) => Rc::ptr_eq(old, new),
            _ => false,
        };
        if unchanged {
            return;
        }
        // Source: mouse_wheel_event_manager.cc:167-176: clear the subframe's
        // wheel target first; otherwise begin the deferred fade-out of this
        // leaf of the wheel target chain.
        // TODO(rechrom): mouse_wheel_event_manager.cc:180-185 (clearing the
        // parent LocalFrame's target when this one is cleared) needs the
        // parent's manager, which a child's input does not lend.
        let cleared_subframe = match (old_target.as_ref(), target_query) {
            (Some(old), Some(query)) => query.ClearSubframeWheelTarget(old),
            _ => false,
        };
        if !cleared_subframe {
            self.FadeOutScrollbarsIfNeeded();
        }
        *self.wheel_target_.borrow_mut() = target;
    }

    // Source: mouse_wheel_event_manager.cc:189-243
    fn FadeInChainedScrollbarsAndDeferFadeOut(&self) {
        if !self
            .context_
            .features
            .fade_in_scrollbar_when_mouse_wheel_may_begin
        {
            return;
        }
        const kLeft: u8 = 1 << 0;
        const kRight: u8 = 1 << 1;
        const kUp: u8 = 1 << 2;
        const kDown: u8 = 1 << 3;
        const kAllDirections: u8 = kLeft | kRight | kUp | kDown;
        let mut consumed = 0;
        let target = self.wheel_target_.borrow().clone();
        for scrollable in self.context_.scrollables.ScrollableAreas(target.as_ref()) {
            if consumed == kAllDirections {
                break;
            }
            let offset = scrollable.ScrollOffset();
            let minimum = scrollable.MinimumScrollOffset();
            let maximum = scrollable.MaximumScrollOffset();
            let mut horizontal = false;
            let mut vertical = false;
            if consumed & kLeft == 0 && offset.0 > minimum.0 {
                horizontal = true;
                consumed |= kLeft;
            }
            if consumed & kRight == 0 && offset.0 < maximum.0 {
                horizontal = true;
                consumed |= kRight;
            }
            if consumed & kUp == 0 && offset.1 > minimum.1 {
                vertical = true;
                consumed |= kUp;
            }
            if consumed & kDown == 0 && offset.1 < maximum.1 {
                vertical = true;
                consumed |= kDown;
            }
            if !horizontal && !vertical {
                continue;
            }
            if scrollable.FadeInScrollbarIfExists(horizontal, vertical)
                && self
                    .context_
                    .features
                    .defer_fade_out_scrollbar_until_mouse_wheel_ended
            {
                let identity = Rc::as_ptr(&scrollable) as *const () as usize;
                self.fade_out_deferred_scrollables_
                    .borrow_mut()
                    .insert(identity, Rc::downgrade(&scrollable));
            }
        }
    }

    // Source: mouse_wheel_event_manager.cc:245-252
    fn FadeOutScrollbarsIfNeeded(&self) {
        // Copy only weak set entries so a scrollbar effect never holds an
        // interaction-state borrow. Scrollable owners/trees are not copied.
        let pending: Vec<_> = self
            .fade_out_deferred_scrollables_
            .borrow()
            .values()
            .cloned()
            .collect();
        for scrollable in pending {
            if let Some(scrollable) = scrollable.upgrade() {
                scrollable.FadeOutScrollbarIfNeeded();
            }
        }
        self.fade_out_deferred_scrollables_.borrow_mut().clear();
    }
}

// The target's node in the frame's live DOM: a target of another document
// (or the Window) has none.
fn NodeIndex(document: &dom::Document, node: &EventTargetRef) -> Option<usize> {
    // EventTarget::ToNode, then the node in this Document's arena.
    node.ToNode()?.Index(document)
}

// Source: mouse_wheel_event_manager.cc:145 (Node::IsTextNode).
fn IsTextNode(target_query: &dyn WheelTargetQuery, node: &EventTargetRef) -> bool {
    let owner = target_query.DOM().borrow();
    let document = owner.GetDocument();
    NodeIndex(document, node).is_some_and(|index| {
        document.Node(index).Type() == dom::persistent_document::DOMNodeType::kText
    })
}

// Source: mouse_wheel_event_manager.cc:146,151 (FlatTreeTraversal::Parent).
// The DOM borrow ends before the caller asks Layout about the parent.
fn FlatTreeParent(
    target_query: &dyn WheelTargetQuery,
    node: &EventTargetRef,
) -> Option<EventTargetRef> {
    let owner = target_query.DOM().borrow();
    let document = owner.GetDocument();
    let targets = target_query.Targets();
    let parent = document.FlatTreeParent(NodeIndex(document, node)?)?;
    Some(targets.Target(document.NodeHandle(parent)))
}

// Source: mouse_wheel_event_manager.cc:156-157 (Document::documentElement).
fn DocumentElement(target_query: &dyn WheelTargetQuery) -> Option<EventTargetRef> {
    let owner = target_query.DOM().borrow();
    let document = owner.GetDocument();
    let element = document.DocumentElement()?;
    Some(target_query.Targets().Target(document.NodeHandle(element)))
}
