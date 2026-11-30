//! JavaScript Event wrappers over the translated Blink Events (moved from
//! crates/webapi/webapi/src/dom_bindings/services.rs).
//! Chromium core/dom/events/event.{h,cc} (Event::Trace, target, composedPath).
use std::collections::HashMap;

use interaction::dispatch::core::dom::events::event::{
    EventRef, EventTargetKind, EventTargetRef, PhaseType,
};
use interaction::event::EventPhase;
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostObjectTraceChange as C, HostValue,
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

/// The binding identity of a dispatch target (Window is object 0).
pub fn NativeTargetId(target: &EventTargetRef) -> Option<HostObjectId> {
    match target.Kind() {
        EventTargetKind::Window => Some(0),
        EventTargetKind::Node => target.NodeId(),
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
            self.native
                .borrow()
                .BaseEvent()
                .target()
                .as_ref()
                .and_then(NativeTargetId)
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
            targets.extend(base.target().as_ref().and_then(NativeTargetId));
        } else {
            if base.HasEventPath() {
                let path = base.GetEventPath();
                let nodes = path.borrow().NodeTargets();
                targets.extend(nodes.iter().filter_map(NativeTargetId));
            }
            targets.push(self.target);
            targets.push(self.current_target);
        }
        targets.extend(owner.Submitter().as_ref().and_then(NativeTargetId));
        targets.extend(owner.relatedTarget().as_ref().and_then(NativeTargetId));
        targets.retain(|&id| id != 0);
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
            EventTargetKind::Window => Some(0),
            EventTargetKind::Node => target.NodeId(),
            // A generic EventTarget has a singleton path and no DOM
            // node identity; its binding identity is currentTarget.
            EventTargetKind::Other => Some(current_target),
        })
        .collect()
}

/// Event.composedPath() projected to binding identities.
pub fn EventPathValue(native: &EventRef, current_target: HostObjectId) -> HostValue {
    let nodes = EventPathTargets(native, current_target);
    let mut values = Vec::with_capacity(nodes.len() + 1);
    values.push(("length".into(), HostValue::Number(nodes.len() as f64)));
    values.extend(
        nodes
            .into_iter()
            .enumerate()
            .map(|(index, id)| (index.to_string(), HostValue::Object(HostObjectRef { id }))),
    );
    HostValue::Record(values)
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

// Event::Trace owns target/path references. A dispatch supplies a temporary
// native root; a retained JS wrapper subsequently owns only the final target.
#[derive(Default)]
pub struct BoundEvents {
    records: HashMap<HostObjectId, BoundEvent>,
    native_identities: HashMap<usize, HostObjectId>,
    active: std::collections::HashSet<HostObjectId>,
    pending: Vec<C>,
}
impl BoundEvents {
    fn NativeDispatchState(
        native: &EventRef,
        fallback_target: HostObjectId,
    ) -> (HostObjectId, HostObjectId, EventPhase) {
        let owner = native.borrow();
        let base = owner.BaseEvent();
        let project = |target: Option<EventTargetRef>| {
            target
                .as_ref()
                .and_then(NativeTargetId)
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
    /// Conservative: an active event may have finished dispatch since the
    /// last drain, so it reports a change until TakeChanges retires it.
    pub fn HasChanges(&self) -> bool {
        !self.active.is_empty() || !self.pending.is_empty()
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
        self.active.remove(&id);
    }
}
