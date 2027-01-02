//! Host lifetime facts projected from DOM ownership. Portable callback handles
//! are retained only until their traced edges are committed. Engine-specific
//! values and GC operations stay in the realm on its owner thread.
use super::*;
use interaction::script::ScriptNativeObject as _;
use javascript::javascript_runtime::{
    HostObjectTraceChange as C, HostObjectTraceSource, GLOBAL_HOST_OBJECT_ID as WINDOW,
};
const PARENT: u64 = u64::MAX - 1;
const SHADOW_ROOT: u64 = u64::MAX - 2;
const SHADOW_HOST: u64 = u64::MAX - 3;
const TEMPLATE_CONTENT: u64 = u64::MAX - 4;
const COLLECTION_OWNER: u64 = u64::MAX - 5;
const OWNER_DOCUMENT: u64 = u64::MAX - 6;
/// The root reason of an [ActiveScriptWrappable] wrapper while its native
/// object HasPendingActivity (ScriptNativeObject::HasPendingActivity).
const ACTIVE_SCRIPT_WRAPPABLE_ROOT: u64 = 14;
/// Synchronizations after which the registered [ActiveScriptWrappable]s are
/// asked again although no input moved the pending-activity epoch: a rooted
/// wrapper whose activity ended (a request completed, a worker exited, the
/// context was destroyed) becomes collectable within this many host calls,
/// as Blink's would at its next GC.
const ACTIVE_SCRIPT_WRAPPABLE_REPOLL_INTERVAL: u32 = 256;
pub(super) type LiveCollectionIds =
    BindingMap<HostObjectId, BindingMap<String, BindingMap<String, HostObjectId>>>;
pub(super) struct DOMHostGraph {
    document: Rc<RefCell<DOM>>,
    streams: RefCell<BindingMap<dom::Node, Rc<dom::node_references::NodeReferenceQueue>>>,
    /// The values of `streams`, for HasChanges' `any` probe only (whose
    /// answer does not depend on visiting order; TakeChanges still drains in
    /// the map's order). Invariant: the same set of queues as
    /// `streams.values()`, because the map's one writer (TakeChanges' insert
    /// of a key IsSubscribed just reported absent, so never a replacement)
    /// pushes the same `Rc` here, and nothing removes from either. Probing a
    /// Vec avoids a hash-table iterator at every synchronization.
    stream_queues: RefCell<Vec<Rc<dom::node_references::NodeReferenceQueue>, MemoryAllocator>>,
    /// The last Document root found in, or inserted into, `streams`.
    /// Invariant: `streams` only ever gains entries (TakeChanges inserts;
    /// nothing removes), so a key recorded here stays a key of `streams`,
    /// and `subscribed_root == Some(key)` answers `contains_key(&key)` as
    /// true without hashing. Any other key still asks the map.
    subscribed_root: Cell<Option<dom::Node>>,
    /// The Document (its root handle) and its
    /// ElementInternalsAnchorGeneration whose ElementInternals anchor edges
    /// were last published. Invariant: while the Document's generation still
    /// equals the recorded one, every edge TakeChanges would publish is
    /// already in the collector's graph, so HasChanges reports no anchor
    /// change. The generation advances at every DOM writer of those edges
    /// (see ElementInternalsAnchorGeneration); TakeChanges records it after
    /// publishing; RetireRecords forgets it, because a Retire drops all of
    /// the retired owner's edges, the anchor edge included. Blink traces
    /// these edges in ElementRareData::Trace during GC, at no per-call cost.
    published_anchors: Cell<Option<(dom::Node, u64)>>,
    pending: RefCell<Vec<C, MemoryAllocator>>,
    collections: Rc<RefCell<foundation::IdMap<HostObjectId, NodeCollection>>>,
    live_ids: Rc<RefCell<LiveCollectionIds>>,
    records: Rc<RefCell<foundation::IdMap<HostObjectId, HashMap<String, HostValue>>>>,
    native_record_classes: Rc<RefCell<HashMap<HostObjectId, &'static str>>>,
    listeners: ListenerTargets,
    events: Rc<RefCell<doors::BoundEvents>>,
    retire: RefCell<Vec<HostObjectId, MemoryAllocator>>,
    reaction_roots: RefCell<std::collections::HashSet<HostObjectId>>,
    listener_roots: RefCell<BindingMap<HostObjectId, usize>>,
    /// The Window store's [ActiveScriptWrappable] objects by wrapper id, each
    /// with whether its wrapper is currently rooted for pending activity
    /// (Blink's ActiveScriptWrappableManager).
    active_wrappables: RefCell<BindingMap<HostObjectId, bool>>,
    /// When the registry was last asked: the pending-activity epoch
    /// (interaction::script::PendingActivityEpoch) it saw, whether an object
    /// registered since, and the synchronizations since (the periodic
    /// re-poll, [ACTIVE_SCRIPT_WRAPPABLE_REPOLL_INTERVAL]).
    active_wrappables_epoch: Cell<u64>,
    active_wrappables_registered: Cell<bool>,
    syncs_since_active_poll: Cell<u32>,
    pub(super) window_store: std::cell::OnceCell<Rc<super::window_store::WindowWrapperStore>>,
}
impl DOMHostGraph {
    pub(super) fn new(
        owner: &MemoryAllocator,
        document: Rc<RefCell<DOM>>,
        collections: Rc<RefCell<foundation::IdMap<HostObjectId, NodeCollection>>>,
        live_ids: Rc<RefCell<LiveCollectionIds>>,
        records: Rc<RefCell<foundation::IdMap<HostObjectId, HashMap<String, HostValue>>>>,
        native_record_classes: Rc<RefCell<HashMap<HostObjectId, &'static str>>>,
        listeners: ListenerTargets,
        events: Rc<RefCell<doors::BoundEvents>>,
    ) -> Self {
        Self {
            document,
            collections,
            live_ids,
            records,
            native_record_classes,
            listeners,
            events,
            streams: RefCell::new(HashMap::new_in(owner.clone())),
            stream_queues: RefCell::new(Vec::new_in(owner.clone())),
            subscribed_root: Cell::new(None),
            published_anchors: Cell::new(None),
            pending: RefCell::new(Vec::new_in(owner.clone())),
            retire: RefCell::new(Vec::new_in(owner.clone())),
            reaction_roots: Default::default(),
            listener_roots: RefCell::new(HashMap::new_in(owner.clone())),
            active_wrappables: RefCell::new(HashMap::new_in(owner.clone())),
            active_wrappables_epoch: Cell::new(interaction::script::PendingActivityEpoch()),
            active_wrappables_registered: Cell::new(false),
            syncs_since_active_poll: Cell::new(0),
            window_store: Default::default(),
        }
    }
    /// `streams.contains_key(&key)`, answered from `subscribed_root` when
    /// `key` is the root last seen subscribed (see its invariant). A hit in
    /// the map records `key` there.
    fn IsSubscribed(&self, key: dom::Node) -> bool {
        if self.subscribed_root.get() == Some(key) {
            return true;
        }
        let subscribed = self.streams.borrow().contains_key(&key);
        if subscribed {
            self.subscribed_root.set(Some(key));
        }
        subscribed
    }
    /// Whether `document` has ElementInternals anchor edges that the
    /// collector's graph does not hold exactly (see `published_anchors`).
    fn AnchorReferencesChanged(
        &self,
        document: &dom::persistent_document::PersistentDocument,
    ) -> bool {
        document.HasElementInternalsAnchorReferences()
            && self.published_anchors.get()
                != Some((
                    document.RootHandle(),
                    document.ElementInternalsAnchorGeneration(),
                ))
    }
    pub(super) fn SetRoot(&self, id: HostObjectId, reason: u64, rooted: bool) {
        if id != WINDOW {
            self.pending
                .borrow_mut()
                .push(C::Root { id, reason, rooted });
        }
    }
    /// ActiveScriptWrappableBase::ActiveScriptWrappableBase: the store bound
    /// an [ActiveScriptWrappable] native object at wrapper `id`; from now on
    /// the registry's poll asks it HasPendingActivity, first at the next
    /// synchronization (a Worker is active from construction).
    pub(super) fn RegisterActiveScriptWrappable(&self, id: HostObjectId) {
        if id != WINDOW {
            self.active_wrappables.borrow_mut().entry(id).or_insert(false);
            self.active_wrappables_registered.set(true);
        }
    }
    /// ScriptWrappable::HasPendingActivity of wrapper `id`, gated on its
    /// execution context (ActiveScriptWrappableBase::IsContextDestroyed):
    /// None once the store no longer binds the object.
    fn PendingActivity(&self, id: HostObjectId) -> Option<bool> {
        let store = self.window_store.get()?;
        let object = store.BoundNativeObject(id)?;
        Some(!store.ExecutionContextDestroyed() && object.HasPendingActivity())
    }
    /// Whether the registry must be asked again before QuickJS can next
    /// collect: an object registered, an input of some HasPendingActivity
    /// changed (interaction::script::PendingActivityMayHaveChanged), or the
    /// periodic re-poll is due. Otherwise every answer is the one already
    /// published, and a synchronization asks no object (Blink asks only at
    /// GC; see PendingActivityMayHaveChanged).
    fn ActiveScriptWrappablePollDue(&self) -> bool {
        let Ok(active) = self.active_wrappables.try_borrow() else {
            return false;
        };
        if active.is_empty() {
            return false;
        }
        self.active_wrappables_registered.get()
            || self.active_wrappables_epoch.get() != interaction::script::PendingActivityEpoch()
            || self.syncs_since_active_poll.get() >= ACTIVE_SCRIPT_WRAPPABLE_REPOLL_INTERVAL
    }
    /// The marking step of ActiveScriptWrappableManager: a wrapper whose
    /// object HasPendingActivity is a root, and stops being one (so it is
    /// collectable again, with its listeners) once the activity ends. A
    /// wrapper the store no longer binds leaves the registry. Runs only when
    /// [Self::ActiveScriptWrappablePollDue].
    fn UpdateActiveScriptWrappableRoots(&self) {
        if !self.ActiveScriptWrappablePollDue() {
            return;
        }
        let Ok(mut active) = self.active_wrappables.try_borrow_mut() else {
            return;
        };
        // HasPendingActivity runs no script and registers nothing, so the
        // epoch read before the poll is the one its answers reflect.
        self.active_wrappables_epoch
            .set(interaction::script::PendingActivityEpoch());
        self.active_wrappables_registered.set(false);
        self.syncs_since_active_poll.set(0);
        let mut pending = self.pending.borrow_mut();
        active.retain(|&id, rooted| {
            let activity = self.PendingActivity(id);
            let wanted = activity.unwrap_or(false);
            if wanted != *rooted {
                *rooted = wanted;
                pending.push(C::Root {
                    id,
                    reason: ACTIVE_SCRIPT_WRAPPABLE_ROOT,
                    rooted: wanted,
                });
            }
            activity.is_some()
        });
    }
    pub(super) fn ListenerReference(
        &self,
        owner: HostObjectId,
        slot: u64,
        function: Option<JavaScriptFunction>,
    ) {
        let present = function.is_some();
        let mut changes = self.pending.borrow_mut();
        if present {
            changes.extend([
                C::Object { id: slot },
                C::FunctionReference {
                    owner: slot,
                    slot: 0,
                    function,
                },
            ]);
        }
        let owner = if owner == WINDOW {
            let id = 1 << 60;
            changes.extend([
                C::Object { id },
                C::Root {
                    id,
                    reason: 8,
                    rooted: true,
                },
            ]);
            id
        } else {
            owner
        };
        changes.push(C::Reference {
            owner,
            slot,
            target: present.then_some(slot),
        });
    }
    pub(super) fn ClearListenerReferences(&self, owner: u64) {
        self.Publish([C::ClearReferenceRange {
            owner: if owner == WINDOW { 1 << 60 } else { owner },
            first_slot: 1 << 61,
            end_slot: 1 << 62,
        }]);
    }
    pub(super) fn Publish(&self, changes: impl IntoIterator<Item = C>) {
        self.pending.borrow_mut().extend(changes);
    }
    pub(super) fn KeepListenerCells(self: &Rc<Self>, cells: Vec<u64>) -> ListenerCellRoots {
        let mut counts = self.listener_roots.borrow_mut();
        for &id in &cells {
            let count = counts.entry(id).or_insert(0);
            if *count == 0 {
                self.pending.borrow_mut().push(C::Root {
                    id,
                    reason: 9,
                    rooted: true,
                });
            }
            *count += 1;
        }
        ListenerCellRoots {
            graph: self.clone(),
            cells,
        }
    }
    /// ElementRareData holds the NamedNodeMap and materialized Attr nodes
    /// (element.cc:1773-1782,12236-12268). Both trace the element back
    /// (named_node_map.cc:131-134, attr.cc:125-128). Use the member's id
    /// as the element slot, as for live collections. Neither end is a root.
    pub(super) fn AttributeReference(&self, element: u64, id: HostObjectId, attached: bool) {
        self.Publish([
            C::Reference { owner: element, slot: id, target: attached.then_some(id) },
            C::Reference { owner: id, slot: COLLECTION_OWNER, target: attached.then_some(element) },
        ]);
    }
    pub(super) fn Collection(&self, id: HostObjectId, collection: &NodeCollection) {
        let mut pending = self.pending.borrow_mut();
        pending.push(C::Object { id });
        if collection.kind == "snapshot" {
            // StaticNodeList::Trace visits its HeapVector directly. Preserve
            // that native vector instead of expanding it into keyed writes.
            pending.push(C::ReferenceList {
                owner: id,
                targets: collection.snapshot.clone().into(),
            });
        } else {
            pending.push(C::Reference {
                owner: id,
                slot: COLLECTION_OWNER,
                target: Some(collection.root),
            });
            pending.push(C::Reference {
                owner: collection.root,
                slot: id,
                target: Some(id),
            });
        }
    }
    pub(super) fn Record(&self, id: HostObjectId, fields: &HashMap<String, HostValue>) {
        let mut pending = self.pending.borrow_mut();
        pending.push(C::Object { id });
        for (index, value) in fields.values().enumerate() {
            if let HostValue::Object(object) = value {
                if object.id != WINDOW {
                    pending.push(C::Reference {
                        owner: id,
                        slot: index as u64,
                        target: Some(object.id),
                    });
                }
            }
        }
    }
    fn RetireRecords(&self) {
        if self.retire.borrow().is_empty() {
            return;
        }
        let (
            Ok(mut collections),
            Ok(mut live_ids),
            Ok(mut records),
            Ok(mut listeners),
            Ok(mut events),
        ) = (
            self.collections.try_borrow_mut(),
            self.live_ids.try_borrow_mut(),
            self.records.try_borrow_mut(),
            self.listeners.try_borrow_mut(),
            self.events.try_borrow_mut(),
        )
        else {
            return;
        };
        for id in self.retire.borrow_mut().drain(..) {
            // The Retire below drops every edge of `id` in the collector's
            // graph; an ElementInternals anchor edge it owned is republished
            // after it in this same drain (see published_anchors).
            self.published_anchors.set(None);
            debug_assert_ne!(id, WINDOW, "the Window's listeners outlive wrapper GC");
            if let Some(abort) = self.window_store.get() {
                // A detached subtree and its attributes can be collected
                // together. Do not leave an element slot naming a retired id.
                if let Some(element) = abort.BoundNativeObject(id).and_then(|object| {
                    webapi_dom::script_wrappers::AttributeOwner(&*object)
                }) {
                    self.AttributeReference(element, id, false);
                }
                abort.Retire(id);
            }
            if let Some(target) = listeners.remove(&id) {
                target.RemoveAllEventListeners();
            }
            if let Some(collection) = collections.remove(&id) {
                if collection.kind != "snapshot" {
                    self.pending.borrow_mut().push(C::Reference {
                        owner: collection.root,
                        slot: id,
                        target: None,
                    });
                    if let Some(kinds) = live_ids.get_mut(&collection.root) {
                        if let Some(queries) = kinds.get_mut(&collection.kind) {
                            queries.remove(&collection.query);
                            if queries.is_empty() {
                                kinds.remove(&collection.kind);
                            }
                        }
                        if kinds.is_empty() {
                            live_ids.remove(&collection.root);
                        }
                    }
                }
            }
            events.Retire(id);
            self.active_wrappables.borrow_mut().remove(&id);
            records.remove(&id);
            self.native_record_classes.borrow_mut().remove(&id);
            self.pending.borrow_mut().push(C::Retire { id });
        }
    }
}
pub(super) struct ListenerCellRoots {
    graph: Rc<DOMHostGraph>,
    cells: Vec<u64>,
}
impl Drop for ListenerCellRoots {
    fn drop(&mut self) {
        let mut counts = self.graph.listener_roots.borrow_mut();
        for &id in &self.cells {
            let count = counts.get_mut(&id).expect("live listener stack root");
            *count -= 1;
            if *count == 0 {
                counts.remove(&id);
                self.graph.pending.borrow_mut().push(C::Root {
                    id,
                    reason: 9,
                    rooted: false,
                });
            }
        }
    }
}
/// The DOM area's MutationRecord node roots enter the same wrapper graph.
impl webapi_dom::mutation_observers::HostObjectRooting for DOMHostGraph {
    fn SetRoot(&self, id: HostObjectId, reason: u64, rooted: bool) {
        DOMHostGraph::SetRoot(self, id, reason, rooted)
    }
}
impl HostObjectTraceSource for DOMHostGraph {
    // Mirrors every producer drained by TakeChanges, without allocating and
    // without asking any ActiveScriptWrappable (only whether a poll is due).
    // Called at every synchronization, so it is the clean sync's whole cost.
    fn HasChanges(&self) -> bool {
        self.syncs_since_active_poll
            .set(self.syncs_since_active_poll.get().saturating_add(1));
        if !self.retire.borrow().is_empty()
            || !self.pending.borrow().is_empty()
            || !self.reaction_roots.borrow().is_empty()
        {
            return true;
        }
        // TakeChanges reads Document facts only under a successful mutable
        // borrow; a borrowed Document contributes nothing to that drain.
        if let Ok(owner) = self.document.try_borrow_mut() {
            let document = owner.GetDocument();
            if self.AnchorReferencesChanged(document)
                || document.HasPendingCustomElementReferenceRoots()
                || !self.IsSubscribed(document.RootHandle())
            {
                return true;
            }
        }
        // `stream_queues` holds exactly the queues of `streams` (see its
        // invariant), and NodeReferenceQueue::HasChanges is a pure read.
        if self
            .stream_queues
            .borrow()
            .iter()
            .any(|stream| stream.HasChanges())
        {
            return true;
        }
        if self.ActiveScriptWrappablePollDue() {
            return true;
        }
        // TakeChanges borrows the events mutably; a held borrow is reported
        // as dirty so that drain observes it exactly as before.
        self.events
            .try_borrow()
            .map_or(true, |events| events.HasChanges())
    }
    fn TakeChanges(&self) -> Vec<C> {
        self.RetireRecords();
        self.UpdateActiveScriptWrappableRoots();
        // Parser swaps transfer the actual arena during a JS turn. Subscribe
        // once per arena; its stream moves with the document while parsing.
        if let Ok(mut owner) = self.document.try_borrow_mut() {
            let document = owner.GetDocumentMut();
            if self.AnchorReferencesChanged(document) {
                for (owner, target) in document.ElementInternalsAnchorReferences() {
                    self.pending.borrow_mut().push(C::Reference {
                        owner,
                        slot: u64::MAX - 7,
                        target,
                    });
                }
                self.published_anchors.set(Some((
                    document.RootHandle(),
                    document.ElementInternalsAnchorGeneration(),
                )));
            }
            // Both sides empty (no custom element reaction queued now or at
            // the last drain): nothing to diff, and nothing to allocate.
            let mut roots = self.reaction_roots.borrow_mut();
            if !roots.is_empty() || document.HasPendingCustomElementReferenceRoots() {
                let pending = document
                    .PendingCustomElementReferenceRoots()
                    .into_iter()
                    .collect::<std::collections::HashSet<_>>();
                for &id in roots.difference(&pending) {
                    self.SetRoot(id, 4, false);
                }
                for &id in pending.difference(&roots) {
                    self.SetRoot(id, 4, true);
                }
                *roots = pending;
            }
            drop(roots);
            let key = document.RootHandle();
            if !self.IsSubscribed(key) {
                let stream = document.SubscribeNodeReferences();
                self.stream_queues.borrow_mut().push(stream.clone());
                self.streams.borrow_mut().insert(key, stream);
                self.subscribed_root.set(Some(key));
            }
        }
        let mut changes = Vec::new();
        for stream in self.streams.borrow().values() {
            for change in stream.TakeChanges() {
                use dom::node_references::NodeReferenceChange as N;
                match change {
                    N::Object { id, document_root } => {
                        changes.push(C::Object { id });
                        if document_root {
                            changes.push(C::Root {
                                id,
                                reason: 0,
                                rooted: true,
                            });
                        }
                    }
                    // HTMLImageElement is an ActiveScriptWrappable. Its
                    // loader reports the activity of this node, independently
                    // of whether it has been inserted in the document.
                    N::ImageActivity { id, pending } => changes.push(C::Root {
                        id,
                        reason: ACTIVE_SCRIPT_WRAPPABLE_ROOT,
                        rooted: pending,
                    }),
                    N::OwnerDocument { node, document } => changes.push(C::Reference {
                        owner: node,
                        slot: OWNER_DOCUMENT,
                        target: Some(document),
                    }),
                    N::Attr { element, attr, attached } => {
                        // NativeDOMObject::ScriptIdentity is the address of
                        // the native. The weak handle prevents address reuse
                        // while queued. Never create a wrapper for tracing.
                        use webapi_bindings::wrapper_store::NativeObjectStore;
                        if let Some(id) = self.window_store.get()
                            .and_then(|store| store.WrapperId(attr.as_ptr() as usize))
                        {
                            self.AttributeReference(element, id, attached);
                        }
                    }
                    N::Child {
                        parent,
                        child,
                        attached,
                    } => {
                        changes.push(C::Reference {
                            owner: parent,
                            slot: child,
                            target: attached.then_some(child),
                        });
                        changes.push(C::Reference {
                            owner: child,
                            slot: PARENT,
                            target: attached.then_some(parent),
                        });
                    }
                    N::Shadow { host, root } => {
                        changes.push(C::Reference {
                            owner: host,
                            slot: SHADOW_ROOT,
                            target: Some(root),
                        });
                        changes.push(C::Reference {
                            owner: root,
                            slot: SHADOW_HOST,
                            target: Some(host),
                        });
                    }
                    N::Template { owner, content } => changes.push(C::Reference {
                        owner,
                        slot: TEMPLATE_CONTENT,
                        target: Some(content),
                    }),
                }
            }
        }
        changes.extend(self.events.borrow_mut().TakeChanges());
        changes.extend(self.pending.borrow_mut().drain(..));
        changes
    }
    fn Released(&self, ids: &[HostObjectId]) {
        if let Some(abort) = self.window_store.get() {
            abort.WeakKeysReleased(ids);
        }
        // The runtime filters stale generations and live wrappers before
        // calling Released, outside GC. Detached nodes reachable through
        // e.g. MutationRecord::removedNodes still have a traced cell.
        if let Ok(mut owner) = self.document.try_borrow_mut() {
            let document = owner.GetDocumentMut();
            if let Some(stream) = self.streams.borrow().get(&document.RootHandle()) {
                for &id in ids {
                    if document.ReleaseTextContentChild(stream, id) {
                        self.pending.borrow_mut().push(C::Retire { id });
                    }
                }
            }
        }
        // DOM storage stays with DOM. Binding records and listener metadata
        // can retire after their owner cell dies, outside collector callbacks.
        // The Window is never collected while its realm lives: its listeners
        // are cleared only when its Document is replaced or its frame
        // detaches (LocalDOMWindow::FrameDestroyed / RemoveAllEventListeners
        // from DocumentLoader::CommitNavigation), never by wrapper GC.
        self.retire.borrow_mut().extend(ids.iter().copied().filter(|&id| {
            id != WINDOW && ((id >= 1 << 61) || self.listeners.borrow().contains_key(&id))
        }));
    }
}
