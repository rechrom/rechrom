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
pub(super) type LiveCollectionIds =
    HashMap<HostObjectId, HashMap<String, HashMap<String, HostObjectId>>>;
pub(super) struct DOMHostGraph {
    document: Rc<RefCell<DOM>>,
    streams: RefCell<
        HashMap<
            dom::Node,
            Rc<dom::node_references::NodeReferenceQueue>,
        >,
    >,
    pending: RefCell<Vec<C>>,
    collections: Rc<RefCell<HashMap<HostObjectId, NodeCollection>>>,
    live_ids: Rc<RefCell<LiveCollectionIds>>,
    records: Rc<RefCell<HashMap<HostObjectId, HashMap<String, HostValue>>>>,
    native_record_classes: Rc<RefCell<HashMap<HostObjectId, &'static str>>>,
    listeners: ListenerTargets,
    events: Rc<RefCell<doors::BoundEvents>>,
    retire: RefCell<Vec<HostObjectId>>,
    reaction_roots: RefCell<std::collections::HashSet<HostObjectId>>,
    listener_roots: RefCell<HashMap<HostObjectId, usize>>,
    /// The Window store's [ActiveScriptWrappable] objects by wrapper id, each
    /// with whether its wrapper is currently rooted for pending activity
    /// (Blink's ActiveScriptWrappableManager, asked at each graph sync).
    active_wrappables: RefCell<HashMap<HostObjectId, bool>>,
    pub(super) window_store: std::cell::OnceCell<Rc<super::window_store::WindowWrapperStore>>,
}
impl DOMHostGraph {
    pub(super) fn new(
        document: Rc<RefCell<DOM>>,
        collections: Rc<RefCell<HashMap<HostObjectId, NodeCollection>>>,
        live_ids: Rc<RefCell<LiveCollectionIds>>,
        records: Rc<RefCell<HashMap<HostObjectId, HashMap<String, HostValue>>>>,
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
            streams: Default::default(),
            pending: Default::default(),
            retire: Default::default(),
            reaction_roots: Default::default(),
            listener_roots: Default::default(),
            active_wrappables: Default::default(),
            window_store: Default::default(),
        }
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
    /// each synchronization asks it HasPendingActivity.
    pub(super) fn RegisterActiveScriptWrappable(&self, id: HostObjectId) {
        if id != WINDOW {
            self.active_wrappables.borrow_mut().entry(id).or_insert(false);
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
    /// Whether some registered wrapper's pending activity differs from its
    /// published root (mirrors UpdateActiveScriptWrappableRoots).
    fn ActiveScriptWrappableRootsChanged(&self) -> bool {
        let Ok(active) = self.active_wrappables.try_borrow() else {
            return false;
        };
        active
            .iter()
            .any(|(&id, &rooted)| self.PendingActivity(id).unwrap_or(false) != rooted)
    }
    /// The marking step of ActiveScriptWrappableManager: a wrapper whose
    /// object HasPendingActivity is a root, and stops being one (so it is
    /// collectable again, with its listeners) once the activity ends. A
    /// wrapper the store no longer binds leaves the registry.
    fn UpdateActiveScriptWrappableRoots(&self) {
        let Ok(mut active) = self.active_wrappables.try_borrow_mut() else {
            return;
        };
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
            let count = counts.entry(id).or_default();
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
            debug_assert_ne!(id, WINDOW, "the Window's listeners outlive wrapper GC");
            if let Some(abort) = self.window_store.get() {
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
    // Mirrors every producer drained by TakeChanges, without allocating.
    fn HasChanges(&self) -> bool {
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
            if document.HasElementInternalsAnchorReferences()
                || document.HasPendingCustomElementReferenceRoots()
                || !self.streams.borrow().contains_key(&document.RootHandle())
            {
                return true;
            }
        }
        if self
            .streams
            .borrow()
            .values()
            .any(|stream| stream.HasChanges())
        {
            return true;
        }
        if self.ActiveScriptWrappableRootsChanged() {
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
            for (owner, target) in document.ElementInternalsAnchorReferences() {
                self.pending.borrow_mut().push(C::Reference {
                    owner,
                    slot: u64::MAX - 7,
                    target,
                });
            }
            let pending = document
                .PendingCustomElementReferenceRoots()
                .into_iter()
                .collect::<std::collections::HashSet<_>>();
            let mut roots = self.reaction_roots.borrow_mut();
            for &id in roots.difference(&pending) {
                self.SetRoot(id, 4, false);
            }
            for &id in pending.difference(&roots) {
                self.SetRoot(id, 4, true);
            }
            *roots = pending;
            let key = document.RootHandle();
            if !self.streams.borrow().contains_key(&key) {
                let stream = document.SubscribeNodeReferences();
                self.streams.borrow_mut().insert(key, stream);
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
                    N::OwnerDocument { node, document } => changes.push(C::Reference {
                        owner: node,
                        slot: OWNER_DOCUMENT,
                        target: Some(document),
                    }),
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
