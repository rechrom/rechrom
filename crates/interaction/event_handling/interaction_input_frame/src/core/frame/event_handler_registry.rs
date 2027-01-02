// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/frame/event_handler_registry.h:25-137
// Source: third_party/blink/renderer/core/frame/event_handler_registry.cc:25-310,377-405

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use interaction_event_dispatch::core::dom::events::add_event_listener_options_resolved::AddEventListenerOptions;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;

pub use interaction_scrolling::cc::input::event_listener_properties::{
    EventListenerClass, EventListenerProperties,
};

// The local root's EventHandlerRegistry is EventHandlerRegistryTargets
// below: the counted target sets of event_handler_registry.h:136. Blink
// creates one only for a local root (LocalFrame::LocalFrame in
// core/frame/local_frame.cc: `event_handler_registry_` is made for
// IsLocalRoot() only) and every frame reaches it through
// LocalFrame::GetEventHandlerRegistry, which returns
// LocalFrameRoot().GetEventHandlerRegistry(): the targets of every frame of
// the local root share these sets. Its ChromeClient and LayoutObject
// notifications (event_handler_registry.cc:223-310) go to the target's own
// frame (GetLocalFrameForTarget) and LayoutObject: here they reach the
// target's Document through the blocking-wheel invalidation that Document
// installs; the Page projects the other listener properties from these
// sets.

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

/// A bound target's place in the local root: the Document whose frame it
/// belongs to (Node::GetDocument, or the Window's Document) and its node id
/// in that Document (0 for the Window). Node ids are unique only within
/// their Document arena, so every per-Document read filters by `document`.
#[derive(Clone, Copy)]
struct TargetIdentity {
    document: dom::Node,
    node: u64,
}

/// The source registry's counted target sets, independent of its downstream
/// rendering notifications. Bindings and the frames use this one membership
/// implementation; queries never reconstruct it from DOM listeners. One
/// instance serves a whole local root (LocalFrame::GetEventHandlerRegistry).
#[derive(Default)]
pub struct EventHandlerRegistryTargets {
    // EventHandlerRegistry::NotifyHandlersChanged (event_handler_registry.cc:
    // 223-310). Publish listener properties for the local root.
    // The counted targets and listener lifetimes stay on the document thread.
    touch_consumers: Arc<AtomicBool>,
    passive_start_or_move: Arc<AtomicBool>,
    start_or_move_changed: RefCell<Option<Rc<dyn Fn(EventListenerProperties)>>>,
    classes_: [RefCell<EventTargetSet>; 11],
    /// NotifyHandlersChanged's per-frame half for each attached Document:
    /// the invalidation the Document's frame installed.
    blocking_wheel_invalidation: RefCell<HashMap<dom::Node, Rc<dyn Fn(Option<u64>)>>>,
    /// Each bound target's Document and node identity (0 for the Window),
    /// the identity PrePaint matches against its objects' nodes
    /// (pre_paint_tree_walk.cc:215-252 HasBlockingWheelEventHandlerHelper
    /// reads EventHandlerTargets(kWheelEventBlocking)->Contains(node)).
    target_nodes: RefCell<HashMap<usize, TargetIdentity>>,
    /// The kWheelEventBlocking targets as node identities, per Document
    /// (its own node and its Window folded into 0, the LayoutView),
    /// retained between listener changes: Blink keeps the target set and
    /// recomputes nothing per frame (event_handler_registry.cc:128-170).
    blocking_wheel_targets: RefCell<HashMap<dom::Node, Arc<[u64]>>>,
}

impl EventHandlerRegistryTargets {
    /// EventHandlerRegistry::NotifyHandlersChanged's LayoutObject and
    /// ChromeClient notifications for the blocking wheel class
    /// (event_handler_registry.cc:223-310) for targets of `document`,
    /// installed by that Document's frame (GetLocalFrameForTarget).
    pub fn SetBlockingWheelInvalidation(&self, document: dom::Node, emit: Rc<dyn Fn(Option<u64>)>) {
        self.blocking_wheel_invalidation
            .borrow_mut()
            .insert(document, emit);
    }
    /// EventHandlerTargets(kWheelEventBlocking) as the node identities of
    /// `document`'s objects: the Window's and the Document's own listeners
    /// are the LayoutView's (0). Targets of the local root's other frames
    /// are left to their own Documents. Retained until a blocking wheel
    /// listener of `document` changes membership.
    pub fn BlockingWheelEventHandlerTargets(&self, document: dom::Node) -> Arc<[u64]> {
        if let Some(targets) = self.blocking_wheel_targets.borrow().get(&document) {
            return targets.clone();
        }
        let nodes = self.target_nodes.borrow();
        let mut targets = self.classes_[EventHandlerClass::kWheelEventBlocking.index()]
            .borrow()
            .entries
            .keys()
            .filter_map(|key| nodes.get(key).copied())
            .filter(|identity| identity.document == document)
            .map(|identity| {
                if identity.node == document.Id() {
                    0
                } else {
                    identity.node
                }
            })
            .collect::<Vec<_>>();
        targets.sort_unstable();
        targets.dedup();
        let targets: Arc<[u64]> = targets.into();
        self.blocking_wheel_targets
            .borrow_mut()
            .insert(document, targets.clone());
        targets
    }
    /// EventHandlerRegistry::DocumentDetached (event_handler_registry.cc,
    /// called from Document::Shutdown through the frame's
    /// GetEventHandlerRegistry()): every node target of `document` leaves
    /// every class (kRemoveAll). The Window's targets stay: "DOMWindows may
    /// outlive their documents". Blink also removes targets of Documents
    /// nested under `document` (the LocalOwner chain); each nested frame's
    /// Document runs its own Shutdown here. The Document's retained target
    /// set and its frame's invalidation go with it: it has no LayoutObjects
    /// left to mark.
    pub fn DocumentDetached(&self, document: dom::Node) {
        let keys = self
            .target_nodes
            .borrow()
            .iter()
            .filter(|(_, identity)| identity.document == document && identity.node != 0)
            .map(|(key, _)| *key)
            .collect::<Vec<_>>();
        for key in keys {
            self.RemoveTarget(key);
        }
        self.blocking_wheel_targets.borrow_mut().remove(&document);
        self.blocking_wheel_invalidation
            .borrow_mut()
            .remove(&document);
    }
    /// A Window reused for its frame's next Document (DocumentLoader::
    /// CommitNavigation's ShouldReuseDOMWindow): its registered targets stay
    /// (the registry is the local root's, the Window the frame's), and
    /// PrePaint now reads them for the new Document's LayoutView
    /// (HasBlockingWheelEventHandlerHelper checks frame.DomWindow()).
    pub fn DidMoveWindowToNewDocument(&self, window: &EventTargetRef, document: dom::Node) {
        let key = EventTargetSet::key(window);
        let previous = {
            let mut nodes = self.target_nodes.borrow_mut();
            let Some(identity) = nodes.get_mut(&key) else {
                return;
            };
            std::mem::replace(&mut identity.document, document)
        };
        if previous == document {
            return;
        }
        if self.HasBlockingWheelHandler(window) {
            self.blocking_wheel_targets.borrow_mut().remove(&previous);
            self.EmitBlockingWheelInvalidation(key);
        }
    }
    pub fn HasBlockingWheelEventHandlers(&self) -> bool {
        self.HasEventHandlers(EventHandlerClass::kWheelEventBlocking)
    }
    pub fn HasBlockingWheelHandler(&self, target: &EventTargetRef) -> bool {
        self.classes_[EventHandlerClass::kWheelEventBlocking.index()]
            .borrow()
            .Contains(target)
    }
    /// NotifyHandlersChanged for the target `key`: its own Document's
    /// retained set is recomputed and its frame marks the target's
    /// LayoutObject (the LayoutView for the Window, None).
    fn EmitBlockingWheelInvalidation(&self, key: usize) {
        let Some(identity) = self.target_nodes.borrow().get(&key).copied() else {
            return;
        };
        self.blocking_wheel_targets
            .borrow_mut()
            .remove(&identity.document);
        let emit = self
            .blocking_wheel_invalidation
            .borrow()
            .get(&identity.document)
            .cloned();
        if let Some(emit) = emit {
            emit((identity.node != 0).then_some(identity.node));
        }
    }
    // event_handler_registry.cc:103-126.
    pub fn TouchConsumers(&self) -> std::sync::Weak<AtomicBool> {
        Arc::downgrade(&self.touch_consumers)
    }
    // EventHandlerRegistry::NotifyHandlersChanged (event_handler_registry.cc:
    // 246-261). Pointer events make a passive listener, not a cancelable
    // touchstart. A blocking listener can coexist with a passive one.
    fn TouchStartOrMoveProperties(&self) -> EventListenerProperties {
        use EventHandlerClass::*;
        let blocking = self.HasEventHandlers(kTouchAction)
            || self.HasEventHandlers(kTouchStartOrMoveEventBlocking)
            || self.HasEventHandlers(kTouchStartOrMoveEventBlockingLowLatency);
        let passive = self.HasEventHandlers(kTouchStartOrMoveEventPassive)
            || self.HasEventHandlers(kPointerEvent);
        match (blocking, passive) {
            (false, false) => EventListenerProperties::kNone,
            (false, true) => EventListenerProperties::kPassive,
            (true, false) => EventListenerProperties::kBlocking,
            (true, true) => EventListenerProperties::kBlockingAndPassive,
        }
    }
    pub fn BindTouchStartOrMoveProperties(&self, notify: Rc<dyn Fn(EventListenerProperties)>) {
        notify(self.TouchStartOrMoveProperties());
        self.start_or_move_changed.replace(Some(notify));
    }
    pub fn PassiveTouchStartOrMove(&self) -> std::sync::Weak<AtomicBool> {
        Arc::downgrade(&self.passive_start_or_move)
    }
    fn NotifyTouchHandlersChanged(&self) {
        let properties = self.TouchStartOrMoveProperties();
        // A newly registered blocking handler must be respected even while
        // the new tree is still waiting for activation.
        self.passive_start_or_move.store(
            properties == EventListenerProperties::kPassive, Ordering::Release,
        );
        self.touch_consumers.store(
            self.HasTouchEventHandlers()
                || self.HasPointerEventHandlers()
                || self.HasPointerRawUpdateEventHandlers()
                || self.HasEventHandlers(EventHandlerClass::kTouchAction),
            Ordering::Release,
        );
        if let Some(notify) = self.start_or_move_changed.borrow().clone() {
            notify(properties);
        }
    }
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
        // UpdateEventHandlerInternal (event_handler_registry.cc:128-140)
        // compares the number of targets, not the number of registrations.
        let mut targets = self.classes_[class.index()].borrow_mut();
        let old_size = targets.size();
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
        if targets.size() == old_size {
            return;
        }
        drop(targets);
        if !matches!(
            class,
            EventHandlerClass::kScrollEvent
                | EventHandlerClass::kWheelEventBlocking
                | EventHandlerClass::kWheelEventPassive
        ) {
            self.NotifyTouchHandlersChanged();
        }
    }

    /// Binds `target`, node `node` of `document` (None for `document`'s
    /// Window), to this local root's registry.
    pub fn BindTargetWithNodeId(
        self: &Rc<Self>,
        target: &EventTargetRef,
        document: dom::Node,
        node: Option<u64>,
    ) -> EventHandlerRegistryTarget {
        self.target_nodes.borrow_mut().insert(
            EventTargetSet::key(target),
            TargetIdentity {
                document,
                node: node.unwrap_or(0),
            },
        );
        EventHandlerRegistryTarget {
            owner: self.clone(),
            target: Rc::downgrade(target),
            key: EventTargetSet::key(target),
        }
    }

    /// EventHandlerRegistry::DidAddEventHandler(target, handler_class)
    /// (event_handler_registry.cc:168-171) for a user-agent registration
    /// that has no script listener behind it, such as
    /// TextFieldInputType::UpdateWheelEventRegistration's
    /// kWheelEventBlocking (text_field_input_type.cc:938-955). `target` is
    /// node `node` of `document`.
    pub fn DidAddEventHandlerForNode(
        &self,
        target: &EventTargetRef,
        document: dom::Node,
        node: u64,
        class: EventHandlerClass,
    ) {
        let key = EventTargetSet::key(target);
        self.target_nodes
            .borrow_mut()
            .entry(key)
            .or_insert(TargetIdentity { document, node });
        let before = self.HasBlockingWheelHandler(target);
        self.Update(ChangeOperation::kAdd, class, target);
        if before != self.HasBlockingWheelHandler(target) {
            self.EmitBlockingWheelInvalidation(key);
        }
    }
    /// EventHandlerRegistry::DidRemoveEventHandler(target, handler_class)
    /// (event_handler_registry.cc:173-177), the counterpart of
    /// [`Self::DidAddEventHandlerForNode`]. The target's identity is
    /// dropped once it is in no class.
    pub fn DidRemoveEventHandlerForNode(&self, target: &EventTargetRef, class: EventHandlerClass) {
        let key = EventTargetSet::key(target);
        let before = self.HasBlockingWheelHandler(target);
        self.Update(ChangeOperation::kRemove, class, target);
        if before != self.HasBlockingWheelHandler(target) {
            self.EmitBlockingWheelInvalidation(key);
        }
        if self
            .classes_
            .iter()
            .all(|set| !set.borrow().entries.contains_key(&key))
        {
            self.target_nodes.borrow_mut().remove(&key);
        }
    }

    fn RemoveTarget(&self, key: usize) {
        // DidRemoveAllEventHandlers (event_handler_registry.cc:204-218)
        // publishes only after removing the target from every class.
        let mut changed = false;
        for (index, class) in self.classes_.iter().enumerate() {
            if class.borrow_mut().entries.remove(&key).is_some()
                && index >= EventHandlerClass::kTouchAction.index()
            {
                changed = true;
            }
        }
        if changed {
            self.NotifyTouchHandlersChanged();
        }
    }
}

/// Source-local target registration lifetime. The token holds no target alive;
/// its teardown supplies the weak-node cleanup from registry.cc:312-338.
pub struct EventHandlerRegistryTarget {
    owner: Rc<EventHandlerRegistryTargets>,
    target: Weak<dyn interaction_event_dispatch::core::dom::events::event::EventTarget>,
    key: usize,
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
                self.owner.EmitBlockingWheelInvalidation(self.key);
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
                self.owner.EmitBlockingWheelInvalidation(self.key);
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
            self.owner.EmitBlockingWheelInvalidation(self.key);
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
    fn touch_consumers_follow_listener_counts_and_target_lifetime() {
        let registry = Rc::new(EventHandlerRegistryTargets::default());
        let consumers = registry.TouchConsumers();
        let interested = || consumers.upgrade().unwrap().load(Ordering::Acquire);
        let target: EventTargetRef = Rc::new(Target);
        let document = dom::DOM::new().GetDocument().RootHandle();
        let token = registry.BindTargetWithNodeId(&target, document, Some(42));
        let options = AddEventListenerOptions::default();
        token.DidAddEventHandler("wheel", &options);
        assert!(!interested());
        token.DidAddEventHandler("touchmove", &options);
        token.DidAddEventHandler("touchmove", &options);
        token.DidRemoveEventHandler("touchmove", &options);
        assert!(interested());
        token.DidRemoveEventHandler("touchmove", &options);
        assert!(!interested());
        let properties = Rc::new(RefCell::new(Vec::new()));
        let log = properties.clone();
        registry.BindTouchStartOrMoveProperties(Rc::new(move |p| log.borrow_mut().push(p)));
        token.DidAddEventHandler("pointerdown", &options);
        assert!(interested());
        token.DidAddEventHandler("touchmove", &options);
        assert!(!registry.PassiveTouchStartOrMove().upgrade().unwrap().load(Ordering::Acquire));
        token.DidRemoveEventHandler("touchmove", &options);
        assert!(registry.PassiveTouchStartOrMove().upgrade().unwrap().load(Ordering::Acquire));
        token.DidRemoveAllEventHandlers();
        use EventListenerProperties::*;
        assert_eq!(&*properties.borrow(), &[kNone, kPassive, kBlockingAndPassive, kPassive, kNone]);
        assert!(!interested());
        token.DidAddEventHandler("touchstart", &options);
        registry.DocumentDetached(document);
        assert!(!interested());
    }

    #[test]
    fn blocking_wheel_invalidation_tracks_distinct_target_membership() {
        let registry = Rc::new(EventHandlerRegistryTargets::default());
        let changes = Rc::new(RefCell::new(Vec::new()));
        let output = changes.clone();
        let document = dom::DOM::new().GetDocument().RootHandle();
        registry.SetBlockingWheelInvalidation(
            document,
            Rc::new(move |node| output.borrow_mut().push(node)),
        );
        let target: EventTargetRef = Rc::new(Target);
        let token = registry.BindTargetWithNodeId(&target, document, Some(42));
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
