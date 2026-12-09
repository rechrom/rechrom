// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/frame/event_handler_registry.h:25-137
// Source: third_party/blink/renderer/core/frame/event_handler_registry.cc:25-310,377-405

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use interaction_event_dispatch::core::dom::events::add_event_listener_options_resolved::AddEventListenerOptions;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;

pub use interaction_scrolling::cc::input::event_listener_properties::{
    EventListenerClass, EventListenerProperties,
};

// The frame's EventHandlerRegistry is EventHandlerRegistryTargets below: the
// counted target sets of event_handler_registry.h:136. Its ChromeClient and
// LayoutObject notifications (event_handler_registry.cc:223-310) reach their
// owners through the blocking-wheel invalidation the embedding installs; the
// Page projects the other listener properties from these sets.

// Source: event_handler_registry.h:41-44
// Preserve the numeric identities in the complete upstream class enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum EventHandlerClass {
    kScrollEvent = 0,
    kWheelEventBlocking = 1,
    kWheelEventPassive = 2,
    kTouchAction = 3,
    kTouchStartOrMoveEventBlocking = 4,
    kTouchStartOrMoveEventBlockingLowLatency = 5,
    kTouchStartOrMoveEventPassive = 6,
    kTouchEndOrCancelEventBlocking = 7,
    kTouchEndOrCancelEventPassive = 8,
    kPointerEvent = 9,
    kPointerRawUpdateEvent = 10,
}

impl EventHandlerClass {
    fn index(self) -> usize {
        self as usize
    }
}

// Source: event_handler_registry.h:90-96
// kRemoveAll is EventHandlerRegistryTargets::RemoveTarget, which clears the
// target from every class at once (event_handler_registry.cc:205-221).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangeOperation {
    kAdd,
    kRemove,
}

// Source: event_handler_registry.h:25-26
// HashCountedSet::size counts distinct targets, while the value retains each
// target's listener count. Weak owners match UntracedMember lifetime. The DOM
// adapter must unregister an owner before releasing its final target handle.
#[derive(Default)]
pub struct EventTargetSet {
    entries: HashMap<
        usize,
        (
            Weak<dyn interaction_event_dispatch::core::dom::events::event::EventTarget>,
            usize,
        ),
    >,
}

/// The source registry's counted target sets, independent of its downstream
/// rendering notifications. Bindings and the frame use this one membership
/// implementation; queries never reconstruct it from DOM listeners.
#[derive(Default)]
pub struct EventHandlerRegistryTargets {
    classes_: [RefCell<EventTargetSet>; 11],
    blocking_wheel_invalidation: RefCell<Option<Rc<dyn Fn(Option<u64>)>>>,
    /// Each bound target's node identity (0 for the Window), the identity
    /// PrePaint matches against its objects' nodes
    /// (pre_paint_tree_walk.cc:215-252 HasBlockingWheelEventHandlerHelper
    /// reads EventHandlerTargets(kWheelEventBlocking)->Contains(node)).
    target_nodes: RefCell<HashMap<usize, u64>>,
    /// The kWheelEventBlocking targets as node identities for one Document
    /// (its own node folded into 0, the LayoutView), retained between
    /// listener changes: Blink keeps the target set and recomputes nothing
    /// per frame (event_handler_registry.cc:128-170).
    blocking_wheel_targets: RefCell<Option<(u64, Arc<[u64]>)>>,
}

impl EventHandlerRegistryTargets {
    /// EventHandlerRegistry::NotifyHandlersChanged's LayoutObject and
    /// ChromeClient notifications for the blocking wheel class
    /// (event_handler_registry.cc:223-310), installed by the frame that owns
    /// this registry.
    pub fn SetBlockingWheelInvalidation(&self, emit: Rc<dyn Fn(Option<u64>)>) {
        *self.blocking_wheel_invalidation.borrow_mut() = Some(emit);
    }
    /// EventHandlerTargets(kWheelEventBlocking) as the node identities of
    /// `document`'s objects: the Window's and the Document's own listeners
    /// are the LayoutView's (0). Retained until a blocking wheel listener
    /// changes membership.
    pub fn BlockingWheelEventHandlerTargets(&self, document: u64) -> Arc<[u64]> {
        if let Some((cached_document, targets)) = self.blocking_wheel_targets.borrow().as_ref() {
            if *cached_document == document {
                return targets.clone();
            }
        }
        let nodes = self.target_nodes.borrow();
        let mut targets = self.classes_[EventHandlerClass::kWheelEventBlocking.index()]
            .borrow()
            .entries
            .keys()
            .filter_map(|key| nodes.get(key).copied())
            .map(|node| if node == document { 0 } else { node })
            .collect::<Vec<_>>();
        targets.sort_unstable();
        targets.dedup();
        let targets: Arc<[u64]> = targets.into();
        *self.blocking_wheel_targets.borrow_mut() = Some((document, targets.clone()));
        targets
    }
    pub fn HasBlockingWheelEventHandlers(&self) -> bool {
        self.HasEventHandlers(EventHandlerClass::kWheelEventBlocking)
    }
    pub fn HasBlockingWheelHandler(&self, target: &EventTargetRef) -> bool {
        self.classes_[EventHandlerClass::kWheelEventBlocking.index()]
            .borrow()
            .Contains(target)
    }
    fn EmitBlockingWheelInvalidation(&self, node: Option<u64>) {
        self.blocking_wheel_targets.borrow_mut().take();
        if let Some(emit) = self.blocking_wheel_invalidation.borrow().clone() {
            emit(node);
        }
    }
    // event_handler_registry.cc:103-126.
    pub fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.HasEventHandlers(EventHandlerClass::kPointerRawUpdateEvent)
    }
    pub fn HasPointerEventHandlers(&self) -> bool {
        self.HasEventHandlers(EventHandlerClass::kPointerEvent)
    }
    pub fn HasTouchEventHandlers(&self) -> bool {
        [
            EventHandlerClass::kTouchStartOrMoveEventBlocking,
            EventHandlerClass::kTouchStartOrMoveEventBlockingLowLatency,
            EventHandlerClass::kTouchStartOrMoveEventPassive,
            EventHandlerClass::kTouchEndOrCancelEventBlocking,
            EventHandlerClass::kTouchEndOrCancelEventPassive,
        ]
        .into_iter()
        .any(|class| self.HasEventHandlers(class))
    }
    pub fn HasBlockingTouchHandler(&self, target: &EventTargetRef) -> bool {
        [
            EventHandlerClass::kTouchStartOrMoveEventBlocking,
            EventHandlerClass::kTouchStartOrMoveEventBlockingLowLatency,
        ]
        .into_iter()
        .any(|class| self.classes_[class.index()].borrow().Contains(target))
    }

    fn HasEventHandlers(&self, class: EventHandlerClass) -> bool {
        self.classes_[class.index()].borrow().size() != 0
    }

    fn Update(
        &self,
        operation: ChangeOperation,
        class: EventHandlerClass,
        target: &EventTargetRef,
    ) {
        let mut targets = self.classes_[class.index()].borrow_mut();
        let key = EventTargetSet::key(target);
        match operation {
            ChangeOperation::kAdd => {
                let entry = targets
                    .entries
                    .entry(key)
                    .or_insert_with(|| (Rc::downgrade(target), 0));
                entry.1 += 1;
            }
            ChangeOperation::kRemove => {
                if let Some(entry) = targets.entries.get_mut(&key) {
                    entry.1 -= 1;
                    if entry.1 == 0 {
                        targets.entries.remove(&key);
                    }
                }
            }
        }
    }

    pub fn BindTarget(self: &Rc<Self>, target: &EventTargetRef) -> EventHandlerRegistryTarget {
        self.BindTargetWithNodeId(target, None)
    }
    pub fn BindTargetWithNodeId(
        self: &Rc<Self>,
        target: &EventTargetRef,
        node: Option<u64>,
    ) -> EventHandlerRegistryTarget {
        self.target_nodes
            .borrow_mut()
            .insert(EventTargetSet::key(target), node.unwrap_or(0));
        EventHandlerRegistryTarget {
            owner: self.clone(),
            target: Rc::downgrade(target),
            key: EventTargetSet::key(target),
            node,
        }
    }

    fn RemoveTarget(&self, key: usize) {
        for class in &self.classes_ {
            class.borrow_mut().entries.remove(&key);
        }
    }
}

/// Source-local target registration lifetime. The token holds no target alive;
/// its teardown supplies the weak-node cleanup from registry.cc:312-338.
pub struct EventHandlerRegistryTarget {
    owner: Rc<EventHandlerRegistryTargets>,
    target: Weak<dyn interaction_event_dispatch::core::dom::events::event::EventTarget>,
    key: usize,
    node: Option<u64>,
}

impl EventHandlerRegistryTarget {
    pub fn DidAddEventHandler(&self, event_type: &str, options: &AddEventListenerOptions) {
        if let (Some(class), Some(target)) = (
            EventTypeToClass(event_type, options),
            self.target.upgrade(),
        ) {
            let before = self.owner.HasBlockingWheelHandler(&target);
            self.owner.Update(ChangeOperation::kAdd, class, &target);
            if before != self.owner.HasBlockingWheelHandler(&target) {
                self.owner.EmitBlockingWheelInvalidation(self.node);
            }
        }
    }
    pub fn DidRemoveEventHandler(&self, event_type: &str, options: &AddEventListenerOptions) {
        if let (Some(class), Some(target)) = (
            EventTypeToClass(event_type, options),
            self.target.upgrade(),
        ) {
            let before = self.owner.HasBlockingWheelHandler(&target);
            self.owner.Update(ChangeOperation::kRemove, class, &target);
            if before != self.owner.HasBlockingWheelHandler(&target) {
                self.owner.EmitBlockingWheelInvalidation(self.node);
            }
        }
    }
    pub fn DidRemoveAllEventHandlers(&self) {
        let before = self.owner.classes_[EventHandlerClass::kWheelEventBlocking.index()]
            .borrow()
            .entries
            .contains_key(&self.key);
        self.owner.RemoveTarget(self.key);
        if before {
            self.owner.EmitBlockingWheelInvalidation(self.node);
        }
    }
}

impl Drop for EventHandlerRegistryTarget {
    fn drop(&mut self) {
        self.DidRemoveAllEventHandlers();
        self.owner.target_nodes.borrow_mut().remove(&self.key);
    }
}

impl EventTargetSet {
    fn key(target: &EventTargetRef) -> usize {
        Rc::as_ptr(target) as *const () as usize
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    pub fn Contains(&self, target: &EventTargetRef) -> bool {
        self.entries.contains_key(&Self::key(target))
    }
}

// Source: event_handler_registry.cc:59-95
pub fn EventTypeToClass(
    event_type: &str,
    options: &AddEventListenerOptions,
) -> Option<EventHandlerClass> {
    if event_type == "scroll" {
        Some(EventHandlerClass::kScrollEvent)
    } else if matches!(event_type, "wheel" | "mousewheel") {
        Some(if options.passive() {
            EventHandlerClass::kWheelEventPassive
        } else {
            EventHandlerClass::kWheelEventBlocking
        })
    } else if matches!(event_type, "touchend" | "touchcancel") {
        Some(if options.passive() {
            EventHandlerClass::kTouchEndOrCancelEventPassive
        } else {
            EventHandlerClass::kTouchEndOrCancelEventBlocking
        })
    } else if matches!(event_type, "touchstart" | "touchmove") {
        Some(if options.passive() {
            EventHandlerClass::kTouchStartOrMoveEventPassive
        } else {
            EventHandlerClass::kTouchStartOrMoveEventBlocking
        })
    } else if event_type == "pointerrawupdate" {
        Some(EventHandlerClass::kPointerRawUpdateEvent)
    } else if matches!(
        event_type,
        "gotpointercapture"
            | "lostpointercapture"
            | "pointercancel"
            | "pointerdown"
            | "pointerenter"
            | "pointerleave"
            | "pointermove"
            | "pointerout"
            | "pointerover"
            | "pointerup"
    ) {
        Some(EventHandlerClass::kPointerEvent)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use interaction_event_dispatch::core::dom::events::event::{EventTarget, EventTargetKind};

    struct Target;
    impl EventTarget for Target {
        fn Kind(&self) -> EventTargetKind {
            EventTargetKind::Node
        }
    }

    #[test]
    fn blocking_wheel_invalidation_tracks_distinct_target_membership() {
        let registry = Rc::new(EventHandlerRegistryTargets::default());
        let changes = Rc::new(RefCell::new(Vec::new()));
        let output = changes.clone();
        registry.SetBlockingWheelInvalidation(Rc::new(move |node| output.borrow_mut().push(node)));
        let target: EventTargetRef = Rc::new(Target);
        let token = registry.BindTargetWithNodeId(&target, Some(42));
        let options = AddEventListenerOptions::default();
        token.DidAddEventHandler("wheel", &options);
        token.DidAddEventHandler("wheel", &options);
        assert_eq!(&*changes.borrow(), &[Some(42)]);
        token.DidRemoveEventHandler("wheel", &options);
        assert!(registry.HasBlockingWheelEventHandlers());
        token.DidRemoveAllEventHandlers();
        assert!(!registry.HasBlockingWheelEventHandlers());
        assert_eq!(&*changes.borrow(), &[Some(42), Some(42)]);
        drop(token);
        assert_eq!(changes.borrow().len(), 2);
    }
}
