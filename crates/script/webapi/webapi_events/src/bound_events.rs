//! JavaScript Event wrappers over the translated Blink Events (moved from
//! crates/script/webapi/webapi/src/dom_bindings/services.rs).
//! Chromium core/dom/events/event.{h,cc} (Event::Trace, target, composedPath).
use std::collections::HashMap;

use interaction::events::{
    EventRef, EventTargetKind, EventTargetRef, PhaseType,
};
use interaction::events::EventPhase;
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostObjectTraceChange as C, HostValue, JavaScriptNull,
    GLOBAL_HOST_OBJECT_ID,
    WeakJavaScriptFunction, WeakJavaScriptValue,
};

// cpp: webapi/dom_bindings.h:84-111
// A JavaScript Event wrapper over the dispatched Blink Event itself: identity
// (EventRef::Identity), type, flags, path, target, submitter and related
// target are read from that Event. Only the binding's view for the running
// listener (target, currentTarget and phase as that listener sees them, its
// passive state and the stop requests it made) lives here.
pub struct BoundEvent {
    pub native: EventRef,
    pub target: HostObjectId,
    pub current_target: HostObjectId,
    pub phase: EventPhase,
    pub dispatching: bool,
    pub passive_listener: bool,
    pub stop_propagation: bool,
    pub stop_immediate_propagation: bool,
}

/// ToV8Traits<EventTarget>::ToV8 (bindings/core/v8/to_v8_traits.h): the
/// wrapper of a dispatch target. The Window is the realm's global object 0;
/// a Node target is its `dom::Node`, the native object of its wrapper, whose
/// wrapper identity is the node's id in this Window's Document arena. A
/// generic EventTarget has no wrapper reachable from the target alone.
pub fn ToV8Identity(target: &EventTargetRef) -> Option<HostObjectId> {
    match target.Kind() {
        EventTargetKind::Window => Some(GLOBAL_HOST_OBJECT_ID),
        EventTargetKind::Node => target.ToNode().map(dom::Node::Id),
        EventTargetKind::Other => None,
    }
}

impl BoundEvent {
    /// The dispatch that bound this wrapper has ended: no listener runs and
    /// the Event is not being dispatched.
    pub fn Finished(&self) -> bool {
        !self.dispatching && !self.native.borrow().BaseEvent().IsBeingDispatched()
    }
    /// Event::target after dispatch (Blink keeps it unless dispatch retargeted
    /// it out of a shadow tree), or the running listener's target.
    pub fn Target(&self) -> Option<HostObjectId> {
        if self.Finished() {
            // EventTarget::DispatchEventInternal (event_target.cc:873-883)
            // clears currentTarget, retaining target. Generic EventTargets
            // have no Node id, so use the wrapper bound by the dispatch.
            // A cleared or retargeted native target still takes precedence.
            let target = self.native.borrow().BaseEvent().target()?;
            match target.Kind() {
                EventTargetKind::Other => Some(self.target),
                EventTargetKind::Node | EventTargetKind::Window => ToV8Identity(&target),
            }
        } else {
            Some(self.target)
        }
    }
    /// Event::Trace: while dispatching, every node of the Event's own
    /// EventPath (including those composedPath() hides) and the listener's
    /// targets; afterwards the final target. Submitter and relatedTarget in
    /// both cases.
    pub fn References(&self) -> Vec<HostObjectId> {
        let finished = self.Finished();
        let owner = self.native.borrow();
        let base = owner.BaseEvent();
        let mut targets = Vec::new();
        if finished {
            targets.extend(self.Target());
        } else {
            if base.HasEventPath() {
                let path = base.GetEventPath();
                let nodes = path.borrow().NodeTargets();
                targets.extend(nodes.iter().filter_map(ToV8Identity));
            }
            targets.push(self.target);
            targets.push(self.current_target);
        }
        targets.extend(owner.Submitter().as_ref().and_then(ToV8Identity));
        targets.extend(owner.relatedTarget().as_ref().and_then(ToV8Identity));
        // The Window outlives its Events (the realm's global); Event::Trace
        // needs no edge to keep it.
        targets.retain(|&id| id != GLOBAL_HOST_OBJECT_ID);
        targets
    }
}

/// Event::composedPath (event.cc:326-374) as binding identities.
pub fn EventPathTargets(native: &EventRef, current_target: HostObjectId) -> Vec<HostObjectId> {
    native
        .borrow()
        .BaseEvent()
        .composedPath(true)
        .into_iter()
        .filter_map(|target| match target.Kind() {
            // A generic EventTarget has a singleton path and no DOM
            // node identity; its binding identity is currentTarget.
            EventTargetKind::Other => Some(current_target),
            EventTargetKind::Window | EventTargetKind::Node => ToV8Identity(&target),
        })
        .collect()
}

// cpp: webapi/dom_bindings.h:139-141
// A dispatchEvent() whose JavaScript handle is not a bound native wrapper:
// listeners receive that handle for the Event of this native identity.
#[derive(Clone)]
pub struct SyntheticDispatch {
    pub identity: usize,
    pub handle: HostValue,
    pub target: HostObjectId,
}

/// The trace slot of CustomEvent::detail_ on its wrapper.
const CUSTOM_EVENT_DETAIL: u64 = u64::MAX - 11;

/// CustomEvent::detail_ (custom_event.h: TraceWrapperV8Reference). A script
/// value is held through the wrapper's traced edge, read back weakly;
/// primitives and host wrappers are held as values.
enum CustomEventDetail {
    Value(HostValue),
    Script(WeakJavaScriptValue),
    Function(WeakJavaScriptFunction),
}

// Event::Trace owns target/path references. A dispatch supplies a temporary
// native root; a retained JS wrapper subsequently owns only the final target.
#[derive(Default)]
pub struct BoundEvents {
    records: HashMap<HostObjectId, BoundEvent>,
    native_identities: HashMap<usize, HostObjectId>,
    active: std::collections::HashSet<HostObjectId>,
    pending: Vec<C>,
    /// The wrappers that are CustomEvents (interaction has no native
    /// CustomEvent; the detail_ member lives with the wrapper).
    custom_details: HashMap<HostObjectId, CustomEventDetail>,
    /// The platform-object members of other areas an Event subclass holds
    /// (StorageEvent::storage_area_, PageRevealEvent / PageSwapEvent's
    /// dom_view_transition_ and PageSwapEvent::activation_): the member's
    /// wrapper, traced from the Event wrapper at the member's slot.
    object_members: HashMap<(HostObjectId, u64), HostObjectId>,
}

/// The trace slots of `BoundEvents::SetObjectMember`.
pub const STORAGE_EVENT_STORAGE_AREA: u64 = u64::MAX - 20;
pub const PAGE_EVENT_VIEW_TRANSITION: u64 = u64::MAX - 21;
pub const PAGE_SWAP_EVENT_ACTIVATION: u64 = u64::MAX - 22;
/// The trace slots of a TouchEvent's touches_, target_touches_ and
/// changed_touches_ (touch_event.cc:185-190).
pub const TOUCH_EVENT_TOUCHES: u64 = u64::MAX - 23;
pub const TOUCH_EVENT_TARGET_TOUCHES: u64 = u64::MAX - 24;
pub const TOUCH_EVENT_CHANGED_TOUCHES: u64 = u64::MAX - 25;

impl BoundEvents {
    /// The wrapper Event wrapper `id` holds at member `slot`, if any.
    pub fn ObjectMember(&self, id: HostObjectId, slot: u64) -> Option<HostObjectRef> {
        self.object_members
            .get(&(id, slot))
            .map(|&target| HostObjectRef { id: target })
    }

    /// Replaces the member of Event wrapper `id` at `slot` (a Member<>
    /// assignment) and its traced edge.
    pub fn SetObjectMember(&mut self, id: HostObjectId, slot: u64, target: Option<HostObjectRef>) {
        match target {
            Some(target) => {
                self.object_members.insert((id, slot), target.id);
            }
            None => {
                self.object_members.remove(&(id, slot));
            }
        }
        self.pending.push(C::Reference {
            owner: id,
            slot,
            target: target.map(|target| target.id),
        });
    }

    /// CustomEvent::detail() (custom_event.cc:67-72) of wrapper `id`; `None`
    /// when the wrapper is not a CustomEvent. A collected script value
    /// reads as null.
    pub fn CustomEventDetail(&self, id: HostObjectId) -> Option<HostValue> {
        let null = || HostValue::Null(JavaScriptNull);
        Some(match self.custom_details.get(&id)? {
            CustomEventDetail::Value(value) => value.clone(),
            CustomEventDetail::Script(weak) => weak
                .Upgrade()
                .map_or_else(null, HostValue::JavaScriptValue),
            CustomEventDetail::Function(weak) => weak
                .Upgrade()
                .map_or_else(null, HostValue::JavaScriptFunction),
        })
    }

    /// Makes wrapper `id` a CustomEvent whose detail_ is `detail`
    /// (custom_event.cc:43-51 Create, 57-65 initCustomEvent): the new value
    /// replaces the wrapper's traced detail edge.
    pub fn SetCustomEventDetail(&mut self, id: HostObjectId, detail: HostValue) {
        let slot = CUSTOM_EVENT_DETAIL;
        let (stored, change) = match detail {
            HostValue::JavaScriptValue(value) => {
                let stored = match value.Downgrade() {
                    Some(weak) => CustomEventDetail::Script(weak),
                    None => CustomEventDetail::Value(HostValue::JavaScriptValue(value.clone())),
                };
                (stored, C::ValueReference { owner: id, slot, value: Some(value) })
            }
            HostValue::JavaScriptFunction(function) => (
                CustomEventDetail::Function(function.Downgrade()),
                C::FunctionReference { owner: id, slot, function: Some(function) },
            ),
            // A platform object lent across host namespaces: its original
            // binding cell is the traced script value.
            value @ HostValue::Retained(..) => {
                match webapi_bindings::native_reference::RetainedNativeReference(&value)
                    .map(|reference| reference.BindingCell().clone())
                {
                    Some(cell) => {
                        let stored = match cell.Downgrade() {
                            Some(weak) => CustomEventDetail::Script(weak),
                            None => CustomEventDetail::Value(value),
                        };
                        (stored, C::ValueReference { owner: id, slot, value: Some(cell) })
                    }
                    None => (
                        CustomEventDetail::Value(value),
                        C::ValueReference { owner: id, slot, value: None },
                    ),
                }
            }
            HostValue::Object(object) => (
                CustomEventDetail::Value(HostValue::Object(object)),
                C::Reference { owner: id, slot, target: Some(object.id) },
            ),
            value => (
                CustomEventDetail::Value(value),
                C::ValueReference { owner: id, slot, value: None },
            ),
        };
        self.custom_details.insert(id, stored);
        self.pending.push(change);
    }

    fn NativeDispatchState(
        native: &EventRef,
        fallback_target: HostObjectId,
    ) -> (HostObjectId, HostObjectId, EventPhase) {
        let owner = native.borrow();
        let base = owner.BaseEvent();
        let project = |target: Option<EventTargetRef>| {
            target
                .as_ref()
                .and_then(ToV8Identity)
                .unwrap_or(fallback_target)
        };
        let phase = match base.eventPhase() {
            PhaseType::kNone => EventPhase::kNone,
            PhaseType::kCapturingPhase => EventPhase::kCapturing,
            PhaseType::kAtTarget => EventPhase::kAtTarget,
            PhaseType::kBubblingPhase => EventPhase::kBubbling,
        };
        (project(base.target()), project(base.currentTarget()), phase)
    }

    fn SyncNativeDispatch(&mut self, id: HostObjectId, native: &EventRef, fallback_target: HostObjectId) {
        let (target, current_target, phase) = Self::NativeDispatchState(native, fallback_target);
        let dispatching = native.borrow().BaseEvent().IsBeingDispatched();
        let bound = self.records.get_mut(&id).expect("native Event wrapper");
        bound.target = target;
        bound.current_target = current_target;
        bound.phase = phase;
        bound.dispatching = dispatching;
        self.PublishReferences(id);
    }

    fn PublishReferences(&mut self, id: HostObjectId) {
        let targets = self.records.get(&id).expect("bound Event").References();
        self.pending.push(C::ReferenceList {
            owner: id,
            targets: targets.into(),
        });
    }

    /// The wrapper record of a bound Event.
    pub fn Record(&self, id: HostObjectId) -> Option<&BoundEvent> {
        self.records.get(&id)
    }
    pub fn RecordMut(&mut self, id: HostObjectId) -> Option<&mut BoundEvent> {
        self.records.get_mut(&id)
    }
    /// The wrapper already bound to this native Event identity.
    pub fn BindingForIdentity(&self, identity: usize) -> Option<HostObjectId> {
        self.native_identities.get(&identity).copied()
    }
    /// (wrapper records, native identities) for memory diagnostics.
    pub fn Counts(&self) -> (usize, usize) {
        (self.records.len(), self.native_identities.len())
    }

    pub fn NativeEvent(&self, id: u64) -> Option<EventRef> {
        Some(self.records.get(&id)?.native.clone())
    }
    pub fn BindConstructedNative(&mut self, native: &EventRef, allocate: impl FnOnce() -> u64) -> u64 {
        let id = self.BindNative(native, 0, allocate);
        self.EndNative(id);
        id
    }
    pub fn BindNative(&mut self, native: &EventRef, target: u64, allocate: impl FnOnce() -> u64) -> u64 {
        let existing = self.native_identities.get(&native.Identity()).copied();
        if let Some(id) = existing {
            if self.records[&id].dispatching {
                self.SyncNativeDispatch(id, native, target);
                return id;
            }
        }
        let id = existing.unwrap_or_else(allocate);
        let (target, current_target, phase) = Self::NativeDispatchState(native, target);
        let dispatching = native.borrow().BaseEvent().IsBeingDispatched();
        self.Insert(
            id,
            BoundEvent {
                native: native.clone(),
                target,
                current_target,
                phase,
                dispatching,
                passive_listener: false,
                stop_propagation: false,
                stop_immediate_propagation: false,
            },
        );
        id
    }
    pub fn SetNativePassive(&mut self, id: u64, passive: bool) {
        self.records
            .get_mut(&id)
            .expect("native Event wrapper")
            .passive_listener = passive;
    }
    pub fn EndNative(&mut self, id: u64) {
        let bound = self.records.get_mut(&id).expect("native Event wrapper");
        bound.dispatching = false;
        bound.phase = EventPhase::kNone;
        bound.passive_listener = false;
    }
    pub fn Insert(&mut self, id: HostObjectId, bound: BoundEvent) {
        self.native_identities.insert(bound.native.Identity(), id);
        let started = self.active.insert(id);
        self.records.insert(id, bound);
        self.PublishReferences(id);
        if started {
            self.pending.push(C::Root {
                id,
                reason: 6,
                rooted: true,
            });
        }
    }
    /// Whether TakeChanges has something to drain: a queued change, or an
    /// active event that finished dispatch since the last drain (its stack
    /// root drops). An event still being dispatched (the whole script turn
    /// of a click or popstate handler) changes nothing until it finishes, so
    /// it does not make every synchronization of that turn a full drain.
    /// Probed after every host call: with no active event (the common case
    /// outside a dispatch) it answers without building a set iterator, the
    /// same answer `any` gives over no ids.
    #[inline]
    pub fn HasChanges(&self) -> bool {
        !self.pending.is_empty()
            || !self.active.is_empty()
                && self
                    .active
                    .iter()
                    .any(|id| self.records.get(id).is_none_or(|bound| bound.Finished()))
    }
    pub fn TakeChanges(&mut self) -> Vec<C> {
        let records = &self.records;
        let pending = &mut self.pending;
        self.active.retain(|&id| {
            let bound = &records[&id];
            if !bound.Finished() {
                return true;
            }
            pending.extend([
                C::ReferenceList {
                    owner: id,
                    targets: bound.References().into(),
                },
                C::Root {
                    id,
                    reason: 6,
                    rooted: false,
                },
            ]);
            false
        });
        std::mem::take(&mut self.pending)
    }
    pub fn Retire(&mut self, id: HostObjectId) {
        if let Some(bound) = self.records.remove(&id) {
            self.native_identities.remove(&bound.native.Identity());
        }
        self.custom_details.remove(&id);
        self.object_members.retain(|&(owner, _), _| owner != id);
        self.active.remove(&id);
    }
}
