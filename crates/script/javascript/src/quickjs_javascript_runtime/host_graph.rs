//! Host ownership half of traced wrappers. It consumes typed host facts;
//! no DOM, host borrows, JS execution or source callbacks occur during GC.
use super::*;
use memory_allocator::MemoryAllocator;
use std::collections::{HashMap, HashSet};

pub(super) type GraphMap<K, V> = HashMap<K, V, std::hash::RandomState, MemoryAllocator>;
pub(super) type GraphSet<K> = HashSet<K, std::hash::RandomState, MemoryAllocator>;
pub(super) const WRAPPER_SLOT: u64 = u64::MAX;
pub(super) struct HostCell {
    weak: WeakObject,
    generation: u64,
}
pub(super) struct HostGraph {
    pub(super) source: Option<Rc<dyn HostObjectTraceSource>>,
    pub(super) owner: MemoryAllocator,
    declared: GraphSet<HostObjectId>,
    edges: GraphMap<HostObjectId, GraphMap<u64, HostObjectId>>,
    lists: GraphMap<HostObjectId, Rc<[HostObjectId]>>,
    ephemerons: GraphMap<HostObjectId, GraphMap<u64, (HostObjectId, HostObjectId)>>,
    cells: GraphMap<HostObjectId, HostCell>,
    roots: GraphMap<HostObjectId, GraphSet<u64>>,
    rooted_cells: GraphMap<HostObjectId, JsObject>,
    released: Rc<RefCell<Vec<(HostObjectId, u64), MemoryAllocator>>>,
    next_generation: u64,
    pending: Vec<HostObjectTraceChange, MemoryAllocator>,
}
impl HostGraph {
    pub(super) fn new(
        source: Option<Rc<dyn HostObjectTraceSource>>,
        owner: &MemoryAllocator,
    ) -> Self {
        Self {
            source,
            owner: owner.clone(),
            declared: HashSet::new_in(owner.clone()),
            edges: HashMap::new_in(owner.clone()),
            lists: HashMap::new_in(owner.clone()),
            ephemerons: HashMap::new_in(owner.clone()),
            cells: HashMap::new_in(owner.clone()),
            roots: HashMap::new_in(owner.clone()),
            rooted_cells: HashMap::new_in(owner.clone()),
            released: Rc::new(RefCell::new(Vec::new_in(owner.clone()))),
            next_generation: 0,
            pending: Vec::new_in(owner.clone()),
        }
    }
    pub(super) fn Manages(&self, id: HostObjectId) -> bool {
        self.declared.contains(&id)
    }
    /// The traced cell of `id`, leaving this graph with its moved wrapper
    /// (`host_namespaces::MoveWrapper`). Its release callback still names
    /// this graph's id, which no longer has a cell, so it is ignored here.
    pub(super) fn TakeCell(&mut self, id: HostObjectId) -> Option<HostCell> {
        self.cells.remove(&id)
    }
    /// A moved wrapper's cell, now the cell of `id` in this graph: edges to
    /// `id` reach the same traced object the wrapper is attached to.
    pub(super) fn AdoptCell(&mut self, id: HostObjectId, cell: HostCell) {
        self.cells.insert(id, cell);
    }
    pub(super) fn TakeReleased(&mut self) -> Vec<HostObjectId> {
        let released = self.released.replace(Vec::new_in(self.owner.clone()));
        let mut ids = Vec::new();
        for (id, generation) in released {
            if self
                .cells
                .get(&id)
                .is_some_and(|cell| cell.generation == generation)
            {
                self.cells.remove(&id);
                ids.push(id);
            }
        }
        ids
    }
    fn EnsureCell(
        &mut self,
        ctx: &mut Context,
        id: HostObjectId,
        work: &mut Vec<(HostObjectId, JsObject)>,
        keep: &mut Vec<JsObject>,
    ) -> JsResult<JsObject> {
        if let Some(object) = self.cells.get(&id).and_then(|cell| cell.weak.upgrade()) {
            return Ok(object);
        }
        if id == GLOBAL_HOST_OBJECT_ID {
            // The realm's global (`ConvertHostValue` surfaces id 0 as the
            // global object itself, never a wrapper over a cell). A native
            // Member naming the Window (UIEvent::view_, CustomEvent::detail_,
            // a MessageEvent source, ...) gets a stand-in cell that lives as
            // long as the realm, as V8 keeps the context's global proxy alive:
            // it has no release callback and stays rooted, so its collection
            // can never report the Window released and retire its listeners.
            let object = ctx.new_traced_object(None)?;
            self.cells.insert(
                id,
                HostCell {
                    weak: WeakObject::new(&object),
                    generation: 0,
                },
            );
            self.rooted_cells.insert(id, object.clone());
            keep.push(object.clone());
            work.push((id, object.clone()));
            return Ok(object);
        }
        self.next_generation += 1;
        let generation = self.next_generation;
        let released = self.released.clone();
        let object = ctx.new_traced_object(Some(Box::new_in(
            move || released.borrow_mut().push((id, generation)),
            self.owner.clone(),
        )))?;
        self.cells.insert(
            id,
            HostCell {
                weak: WeakObject::new(&object),
                generation,
            },
        );
        keep.push(object.clone());
        work.push((id, object.clone()));
        Ok(object)
    }
    fn Populate(
        &mut self,
        ctx: &mut Context,
        work: &mut Vec<(HostObjectId, JsObject)>,
        keep: &mut Vec<JsObject>,
    ) -> JsResult<()> {
        // Iterative host graph walk also handles deep trees and cycles.
        while let Some((id, object)) = work.pop() {
            let edges = self
                .edges
                .get(&id)
                .map(|edges| {
                    edges
                        .iter()
                        .map(|(&slot, &target)| (slot, target))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for (slot, target) in edges {
                let target = self.EnsureCell(ctx, target, work, keep)?;
                ctx.set_traced_reference(&object, slot, Some(&target))?;
            }
            if let Some(targets) = self.lists.get(&id).cloned() {
                let values = targets
                    .iter()
                    .map(|&id| self.EnsureCell(ctx, id, work, keep).map(Value::Object))
                    .collect::<JsResult<Vec<_>>>()?;
                ctx.set_traced_references(&object, &values)?;
            }
            let ephemerons: Vec<_> = self
                .ephemerons
                .get(&id)
                .map(|entries| {
                    entries
                        .iter()
                        .map(|(&slot, &entry)| (slot, entry))
                        .collect()
                })
                .unwrap_or_default();
            for (slot, (key, target)) in ephemerons {
                let key = self.EnsureCell(ctx, key, work, keep)?;
                let target = self.EnsureCell(ctx, target, work, keep)?;
                let map = ctx.new_ephemeron(&key, &target)?;
                ctx.set_traced_ephemeron(&object, slot, Some(&map))?;
            }
        }
        Ok(())
    }
    pub(super) fn Cell(
        &mut self,
        ctx: &mut Context,
        id: HostObjectId,
        keep: &mut Vec<JsObject>,
    ) -> JsResult<JsObject> {
        let mut work = Vec::new();
        let object = self.EnsureCell(ctx, id, &mut work, keep)?;
        self.Populate(ctx, &mut work, keep)?;
        Ok(object)
    }
    pub(super) fn Apply(
        &mut self,
        ctx: &mut Context,
        changes: Vec<HostObjectTraceChange>,
    ) -> JsResult<Vec<JsObject>> {
        self.pending.extend(changes);
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        let mut trace = browser_tracing::span("javascript", "HostObjectTrace");
        trace.set("changes", self.pending.len() as f64);
        let generation_before = self.next_generation;
        let mut changed = HashMap::<HostObjectId, HashSet<u64>>::new();
        let mut root_changes = HashSet::new();
        let mut list_changes = HashSet::new();
        let mut function_changes =
            HashMap::<(HostObjectId, u64), Option<JavaScriptFunction>>::new();
        let mut value_changes = HashMap::<(HostObjectId, u64), Option<JavaScriptValue>>::new();
        let mut ephemeron_changes = HashMap::new();
        for change in self.pending.iter().cloned() {
            match change {
                HostObjectTraceChange::Object { id } => {
                    self.declared.insert(id);
                }
                HostObjectTraceChange::ReferenceList { owner, targets } => {
                    self.declared.insert(owner);
                    self.declared.extend(targets.iter().copied());
                    self.lists.insert(owner, targets);
                    list_changes.insert(owner);
                }
                // The realm's global outlives every host record: nothing
                // retires its stand-in cell (see EnsureCell).
                HostObjectTraceChange::Retire { id } if id == GLOBAL_HOST_OBJECT_ID => {}
                HostObjectTraceChange::Retire { id } => {
                    self.declared.remove(&id);
                    self.edges.remove(&id);
                    self.lists.remove(&id);
                    self.ephemerons.remove(&id);
                    self.roots.remove(&id);
                    self.rooted_cells.remove(&id);
                    self.cells.remove(&id);
                }
                HostObjectTraceChange::Reference {
                    owner,
                    slot,
                    target,
                } => {
                    // A native MemberScriptValue can change representation
                    // (host wrapper, VM object, function or primitive). Preserve
                    // source write order when several updates share a slot.
                    function_changes.remove(&(owner, slot));
                    value_changes.remove(&(owner, slot));
                    assert_ne!(
                        slot, WRAPPER_SLOT,
                        "wrapper reference slot is backend-owned"
                    );
                    self.declared.insert(owner);
                    if let Some(target) = target {
                        self.declared.insert(target);
                        self.edges.entry(owner)
                            .or_insert_with(|| HashMap::new_in(self.owner.clone()))
                            .insert(slot, target);
                    } else if let Some(edges) = self.edges.get_mut(&owner) {
                        edges.remove(&slot);
                    }
                    changed.entry(owner).or_default().insert(slot);
                }
                HostObjectTraceChange::ClearReferenceRange {
                    owner,
                    first_slot,
                    end_slot,
                } => {
                    assert!(first_slot <= end_slot && end_slot != u64::MAX);
                    if let Some(edges) = self.edges.get_mut(&owner) {
                        let slots: Vec<_> = edges
                            .keys()
                            .copied()
                            .filter(|slot| *slot >= first_slot && *slot < end_slot)
                            .collect();
                        for slot in slots {
                            edges.remove(&slot);
                            changed.entry(owner).or_default().insert(slot);
                        }
                    }
                    function_changes.retain(|&(id, slot), _| {
                        id != owner || slot < first_slot || slot >= end_slot
                    });
                    value_changes.retain(|&(id, slot), _| {
                        id != owner || slot < first_slot || slot >= end_slot
                    });
                }
                HostObjectTraceChange::FunctionReference {
                    owner,
                    slot,
                    function,
                } => {
                    if let Some(edges) = self.edges.get_mut(&owner) {
                        edges.remove(&slot);
                    }
                    if let Some(slots) = changed.get_mut(&owner) {
                        slots.remove(&slot);
                    }
                    value_changes.remove(&(owner, slot));
                    assert_ne!(
                        slot, WRAPPER_SLOT,
                        "wrapper reference slot is backend-owned"
                    );
                    self.declared.insert(owner);
                    function_changes.insert((owner, slot), function);
                }
                HostObjectTraceChange::ValueReference { owner, slot, value } => {
                    if let Some(edges) = self.edges.get_mut(&owner) {
                        edges.remove(&slot);
                    }
                    if let Some(slots) = changed.get_mut(&owner) {
                        slots.remove(&slot);
                    }
                    function_changes.remove(&(owner, slot));
                    assert_ne!(
                        slot, WRAPPER_SLOT,
                        "wrapper reference slot is backend-owned"
                    );
                    self.declared.insert(owner);
                    value_changes.insert((owner, slot), value);
                }
                HostObjectTraceChange::Ephemeron { owner, slot, entry } => {
                    self.declared.insert(owner);
                    if let Some((key, target)) = entry {
                        self.declared.insert(key);
                        self.declared.insert(target);
                        self.ephemerons
                            .entry(owner)
                            .or_insert_with(|| HashMap::new_in(self.owner.clone()))
                            .insert(slot, (key, target));
                    } else if let Some(entries) = self.ephemerons.get_mut(&owner) {
                        entries.remove(&slot);
                    }
                    ephemeron_changes.insert((owner, slot), entry);
                }
                HostObjectTraceChange::Root { id, reason, rooted } => {
                    self.declared.insert(id);
                    if rooted {
                        self.roots.entry(id)
                            .or_insert_with(|| HashSet::new_in(self.owner.clone()))
                            .insert(reason);
                    } else if let Some(roots) = self.roots.get_mut(&id) {
                        roots.remove(&reason);
                    }
                    root_changes.insert(id);
                }
            }
        }
        let mut keep = Vec::new();
        let mut work = Vec::new();
        // Root the new graph before dropping any old roots/edges.
        for id in root_changes
            .iter()
            .copied()
            .filter(|id| self.roots.get(id).is_some_and(|roots| !roots.is_empty()))
            .collect::<Vec<_>>()
        {
            let object = self.EnsureCell(ctx, id, &mut work, &mut keep)?;
            self.rooted_cells.insert(id, object);
        }
        let mut prepared = Vec::new();
        for (id, slots) in changed {
            let Some(object) = self.cells.get(&id).and_then(|cell| cell.weak.upgrade()) else {
                continue;
            };
            keep.push(object.clone());
            for slot in slots {
                let target = self
                    .edges
                    .get(&id)
                    .and_then(|edges| edges.get(&slot))
                    .copied();
                let target = target
                    .map(|id| self.EnsureCell(ctx, id, &mut work, &mut keep))
                    .transpose()?;
                prepared.push((object.clone(), slot, target));
            }
        }
        let mut prepared_lists = Vec::new();
        for id in list_changes {
            let Some(object) = self.cells.get(&id).and_then(|cell| cell.weak.upgrade()) else {
                continue;
            };
            let Some(targets) = self.lists.get(&id).cloned() else {
                continue;
            };
            let values = targets
                .iter()
                .map(|&id| {
                    self.EnsureCell(ctx, id, &mut work, &mut keep)
                        .map(Value::Object)
                })
                .collect::<JsResult<Vec<_>>>()?;
            prepared_lists.push((object, values));
        }
        self.Populate(ctx, &mut work, &mut keep)?;
        for ((id, slot), function) in function_changes {
            let object = if function.is_some() {
                self.EnsureCell(ctx, id, &mut work, &mut keep)?
            } else if let Some(object) = self.cells.get(&id).and_then(|cell| cell.weak.upgrade()) {
                object
            } else {
                continue;
            };
            let target = function
                .as_ref()
                .map(|function| {
                    function
                        .Implementation::<JsObject>()
                        .cloned()
                        .ok_or_else(|| ctx.type_error("Function belongs to another engine"))
                })
                .transpose()?;
            if let Some(target) = target.as_ref() {
                ctx.validate_value(&Value::Object(target.clone()))?;
            }
            prepared.push((object, slot, target));
        }
        self.Populate(ctx, &mut work, &mut keep)?;
        let mut prepared_values = Vec::new();
        for ((id, slot), value) in value_changes {
            let object = if value.is_some() {
                self.EnsureCell(ctx, id, &mut work, &mut keep)?
            } else if let Some(object) = self.cells.get(&id).and_then(|cell| cell.weak.upgrade()) {
                object
            } else {
                continue;
            };
            let target = value
                .as_ref()
                .map(|value| {
                    value
                        .Implementation::<Value>()
                        .cloned()
                        .ok_or_else(|| ctx.type_error("Value belongs to another engine"))
                })
                .transpose()?;
            if let Some(target) = &target {
                ctx.validate_value(target)?;
            }
            prepared_values.push((object, slot, target));
        }
        self.Populate(ctx, &mut work, &mut keep)?;
        let mut prepared_ephemerons = Vec::new();
        for ((id, slot), entry) in ephemeron_changes {
            let object = if entry.is_some() {
                self.EnsureCell(ctx, id, &mut work, &mut keep)?
            } else if let Some(object) = self.cells.get(&id).and_then(|cell| cell.weak.upgrade()) {
                object
            } else {
                continue;
            };
            if self
                .cells
                .get(&id)
                .is_some_and(|cell| cell.generation > generation_before)
            {
                // Populate initializes all fields of a newly allocated cell.
                // Do not allocate the same private WeakMap a second time.
                continue;
            }
            let map = if let Some((key, target)) = entry {
                let key = self.EnsureCell(ctx, key, &mut work, &mut keep)?;
                let target = self.EnsureCell(ctx, target, &mut work, &mut keep)?;
                Some(ctx.new_ephemeron(&key, &target)?)
            } else {
                None
            };
            prepared_ephemerons.push((object, slot, map));
        }
        self.Populate(ctx, &mut work, &mut keep)?;
        // All allocations and new references are ready while old physical
        // edges/roots still protect their objects. Commit performs no JS
        // allocation; removals cannot expose a half-published host graph.
        for (object, slot, target) in prepared {
            if let Some(previous) = ctx.set_traced_reference(&object, slot, target.as_ref())? {
                keep.push(previous);
            }
        }
        for (object, slot, target) in prepared_values {
            if let Some(Value::Object(previous)) =
                ctx.set_traced_value_reference(&object, slot, target.as_ref())?
            {
                keep.push(previous);
            }
        }
        for (object, slot, map) in prepared_ephemerons {
            if let Some(previous) = ctx.set_traced_ephemeron(&object, slot, map.as_ref())? {
                keep.push(previous);
            }
        }
        for (object, values) in prepared_lists {
            for value in ctx.set_traced_references(&object, &values)? {
                if let Value::Object(object) = value {
                    keep.push(object);
                }
            }
        }
        for id in root_changes {
            if id != GLOBAL_HOST_OBJECT_ID
                && self.roots.get(&id).is_none_or(|roots| roots.is_empty())
            {
                if let Some(previous) = self.rooted_cells.remove(&id) {
                    keep.push(previous);
                }
            }
        }
        self.pending.clear();
        trace.set(
            "created_cells",
            (self.next_generation - generation_before) as f64,
        );
        trace.set("live_cells", self.cells.len() as f64);
        Ok(keep)
    }
    pub(super) fn Clear(&mut self) {
        self.rooted_cells.clear();
        self.cells.clear();
        self.edges.clear();
        self.lists.clear();
        self.ephemerons.clear();
        self.roots.clear();
        self.declared.clear();
        self.pending.clear();
        self.source = None;
    }
}

thread_local! {
    /// Synchronizations answered as clean (nothing released, queued or
    /// reported by any source) since the last performed one: the `skipped`
    /// field of the next `HostGraph.Sync` span, so a trace shows performed
    /// syncs as spans and the skipped ones as their count.
    static SKIPPED_SYNCS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// Whether the collector released one of this namespace's cells.
fn NamespaceReleased(state: &RefCell<State>) -> bool {
    // A namespace borrowed elsewhere is reported dirty: its synchronization
    // then behaves (and fails) exactly as an unconditional one would.
    state.try_borrow().map_or(true, |state| {
        state.host_graph.source.is_some() && !state.host_graph.released.borrow().is_empty()
    })
}
/// Whether SynchronizeNamespaceGraph would do anything for this namespace:
/// a released cell to report, a change queued in the graph, or a change its
/// source reports (`HostObjectTraceSource::HasChanges`, a conservative
/// allocation-free dirty bit). A namespace without a source has nothing.
fn NamespaceHasChanges(state: &RefCell<State>) -> bool {
    let Ok(state) = state.try_borrow() else {
        return true;
    };
    if state.native_properties.as_ref().is_some_and(native_properties::NativeProperties::pending) {
        return true;
    }
    let graph = &state.host_graph;
    let Some(source) = graph.source.as_ref() else {
        return false;
    };
    !graph.pending.is_empty() || !graph.released.borrow().is_empty() || source.HasChanges()
}
/// Synchronize only the namespaces whose wrapper cells the collector
/// released since their last synchronization (see `invoke`): their hosts
/// learn the releases, and retire what they own, before the next host call.
pub(super) fn SynchronizeReleased(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
) -> JsResult<Vec<JsObject>> {
    // The common case (no collection since the last call) neither clones
    // the registry nor a namespace handle.
    if !host_namespaces::AnyState(&state.borrow().namespaces, state, NamespaceReleased) {
        return Ok(Vec::new());
    }
    let registry = state.borrow().namespaces.clone();
    let mut roots = Vec::new();
    let mut index = 0;
    while let Some(namespace) = host_namespaces::StateAt(&registry, index) {
        if NamespaceReleased(&namespace) {
            roots.extend(SynchronizeNamespaceGraph(ctx, &namespace)?);
        }
        index += 1;
    }
    Ok(roots)
}
/// Publish every namespace's pending wrapper-graph changes before QuickJS
/// can next collect (after a host call, before script runs a host-supplied
/// callback or job). A graph with nothing to publish costs one dirty-bit
/// probe per namespace and no span, allocation or handle clone.
pub(super) fn SynchronizeHostGraph(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
) -> JsResult<Vec<JsObject>> {
    if !host_namespaces::AnyState(&state.borrow().namespaces, state, NamespaceHasChanges) {
        SKIPPED_SYNCS.with(|skipped| skipped.set(skipped.get() + 1));
        return Ok(Vec::new());
    }
    let mut trace = browser_tracing::span("javascript", "HostGraph.Sync");
    trace.set(
        "skipped",
        SKIPPED_SYNCS.with(|skipped| skipped.replace(0)) as f64,
    );
    // Walk the registry in place (no per-call Vec of namespace handles),
    // synchronizing only the dirty namespaces; an empty drain returns an
    // unallocated Vec.
    let registry = state.borrow().namespaces.clone();
    let mut roots = Vec::new();
    let mut index = 0;
    let mut synchronized_namespaces = 0;
    while let Some(namespace) = host_namespaces::StateAt(&registry, index) {
        index += 1;
        if !NamespaceHasChanges(&namespace) {
            continue;
        }
        synchronized_namespaces += 1;
        let synchronized = SynchronizeNamespaceGraph(ctx, &namespace)?;
        if roots.is_empty() {
            roots = synchronized;
        } else {
            roots.extend(synchronized);
        }
    }
    trace.set("namespaces", index as f64);
    trace.set("synchronized_namespaces", synchronized_namespaces as f64);
    Ok(roots)
}
fn SynchronizeNamespaceGraph(
    ctx: &mut Context,
    state: &Rc<RefCell<State>>,
) -> JsResult<Vec<JsObject>> {
    native_properties::apply(ctx, state)?;
    let _boundary = bridge_profile::enter(bridge_profile::Phase::Graph);
    let source = state.borrow().host_graph.source.clone();
    let Some(source) = source else {
        return Ok(Vec::new());
    };
    let released = {
        let mut state = state.borrow_mut();
        let mut released = state.host_graph.TakeReleased();
        // A wrapper created before its id was declared to the graph is a
        // strong object of its own, not the released cell: it (and the
        // native object it wraps) stays alive. Only a dead wrapper is
        // forgotten and reported.
        released.retain(|id| {
            !state
                .wrappers
                .get(id)
                .is_some_and(|wrapper| wrapper.object.get().is_some())
        });
        for id in &released {
            if let Some(wrapper) = state.wrappers.remove(id) {
                state
                    .namespaces
                    .RemoveWrapperIdentity(wrapper.object.identity());
                state.wrapper_ids.remove(&wrapper.object.identity());
            }
        }
        released
    };
    if !released.is_empty() {
        source.Released(&released);
    }
    // Nothing queued here or in the source: Apply would return no roots.
    if state.borrow().host_graph.pending.is_empty() && !source.HasChanges() {
        return Ok(Vec::new());
    }
    let changes = {
        let _collect = bridge_profile::enter(bridge_profile::Phase::GraphSource);
        source.TakeChanges()
    };
    let _apply = bridge_profile::enter(bridge_profile::Phase::GraphApply);
    state.borrow_mut().host_graph.Apply(ctx, changes)
}

#[cfg(test)]
mod ephemeron_tests {
    use super::*;
    #[test]
    fn rooted_registry_does_not_root_a_key_through_its_value_cycle() {
        let mut context = Context::new();
        let mut graph = HostGraph::new(None, context.host_graph_allocator());
        let stack_roots = graph
            .Apply(
                &mut context,
                vec![
                    HostObjectTraceChange::Object { id: 1 },
                    HostObjectTraceChange::Object { id: 2 },
                    HostObjectTraceChange::Object { id: 3 },
                    HostObjectTraceChange::Root {
                        id: 1,
                        reason: 0,
                        rooted: true,
                    },
                    HostObjectTraceChange::Reference {
                        owner: 3,
                        slot: 0,
                        target: Some(2),
                    },
                    HostObjectTraceChange::Ephemeron {
                        owner: 1,
                        slot: 0,
                        entry: Some((2, 3)),
                    },
                ],
            )
            .unwrap();
        let key = graph.cells[&2].weak.upgrade().unwrap();
        drop(stack_roots);
        context.collect_garbage();
        assert!(
            graph.cells[&3].weak.upgrade().is_some(),
            "live key retains its value"
        );
        drop(key);
        context.collect_garbage();
        assert!(
            graph.cells[&2].weak.upgrade().is_none(),
            "value-to-key cycle cannot rescue a weak key"
        );
        assert!(
            graph.cells[&3].weak.upgrade().is_none(),
            "registry retains no value after key collection"
        );
        assert!(
            graph.cells[&1].weak.upgrade().is_some(),
            "the registry remains rooted"
        );
    }

    /// A native Member naming the Window (UIEvent::view_) must not make the
    /// global collectable: when its owner dies, only the owner is released.
    #[test]
    fn member_edge_to_the_global_never_releases_the_global() {
        let mut context = Context::new();
        let mut graph = HostGraph::new(None, context.host_graph_allocator());
        let stack_roots = graph
            .Apply(
                &mut context,
                vec![
                    HostObjectTraceChange::Object { id: 7 },
                    HostObjectTraceChange::Root {
                        id: 7,
                        reason: 6,
                        rooted: true,
                    },
                    HostObjectTraceChange::Reference {
                        owner: 7,
                        slot: 0,
                        target: Some(GLOBAL_HOST_OBJECT_ID),
                    },
                ],
            )
            .unwrap();
        drop(stack_roots);
        let stack_roots = graph
            .Apply(
                &mut context,
                vec![HostObjectTraceChange::Root {
                    id: 7,
                    reason: 6,
                    rooted: false,
                }],
            )
            .unwrap();
        drop(stack_roots);
        context.collect_garbage();
        assert_eq!(graph.TakeReleased(), vec![7], "only the Member's owner dies");
        assert!(
            graph.cells[&GLOBAL_HOST_OBJECT_ID].weak.upgrade().is_some(),
            "the global's cell lives with the realm"
        );
        let stack_roots = graph
            .Apply(
                &mut context,
                vec![HostObjectTraceChange::Retire {
                    id: GLOBAL_HOST_OBJECT_ID,
                }],
            )
            .unwrap();
        drop(stack_roots);
        context.collect_garbage();
        assert!(graph.TakeReleased().is_empty());
        assert!(graph.Manages(GLOBAL_HOST_OBJECT_ID));
    }
}

// Ordinary host wrappers are the cell itself. Exotic wrappers additionally
// retain their public Proxy identity while the host target is reachable.
pub(super) fn AttachWrapper(
    ctx: &mut Context,
    object: &JsObject,
    target: &JsObject,
) -> JsResult<()> {
    if object.identity() != target.identity() {
        ctx.set_traced_reference(target, WRAPPER_SLOT, Some(object))?;
    }
    Ok(())
}
