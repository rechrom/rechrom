//! MutationObserverAgentData: native delegates and script observers share one
//! record owner, creation priority and notify microtask on the JS Agent queue.
//! Chromium 6c1d401fcca5: mutation_observer.cc:60-147,248-310,355-395.
//! Moved from crates/script/webapi/webapi/src/dom_bindings/native_mutation_observers.rs;
//! the facade keeps the `__mutationObserver*` host-call dispatch and roots
//! record nodes in its wrapper graph through `HostObjectRooting`.
use dom::mutation_observers::{
    CapturedMutationData, CapturedMutationRecord, MutationObserverId, MutationObserverOptions,
    MutationRecordSink,
};
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostResult, HostValue, JavaScriptAgentMicrotasks,
    JavaScriptFunction,
    JavaScriptHostObjectNamespace, JavaScriptHostRuntime, JavaScriptNull, JavaScriptRealm,
    WeakJavaScriptFunction, WeakJavaScriptHostObjectNamespace,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::{collections::BTreeSet, rc::Weak};

/// The wrapper graph's root registry: pending MutationRecords keep their
/// nodes' wrappers alive (Blink traces them from MutationRecord). The facade
/// implements it for its host graph.
pub trait HostObjectRooting {
    fn SetRoot(&self, id: HostObjectId, reason: u64, rooted: bool);
}

// Existing root reasons 3/4/5 are focused/active-event/currentScript. This
// document's pending MutationRecords use their own counted activity reason.
pub struct NativeMutationObserverOptions {
    pub attributes: bool,
    pub attribute_old_value: bool,
    pub attribute_filter: Option<Vec<&'static str>>,
    pub character_data: bool,
    pub character_data_old_value: bool,
    pub child_list: bool,
    pub subtree: bool,
}
pub enum NativeMutationData {
    Attributes {
        name: String,
        namespace: String,
        old_value: Option<Rc<[u16]>>,
    },
    CharacterData {
        old_value: Option<Rc<[u16]>>,
    },
    ChildList {
        added_nodes: Vec<u64>,
        removed_nodes: Vec<u64>,
    },
}
pub struct NativeMutationRecord {
    pub target: u64,
    pub data: NativeMutationData,
}
pub trait NativeMutationObserverDelegate {
    fn Deliver(&self, records: &[NativeMutationRecord]);
}
pub trait NativeMutationObserver {
    fn Observe(&self, target: u64, options: NativeMutationObserverOptions);
    fn Disconnect(&self);
}
/// This capability must be the canonical document/agent observer owner. The
/// native widget host cannot implement it with a task or another record FIFO.
pub trait NativeMutationObserverFactory {
    fn Create(
        &self,
        delegate: Weak<dyn NativeMutationObserverDelegate>,
    ) -> Rc<dyn NativeMutationObserver>;
}

const MUTATION_RECORD_ROOT: u64 = 6;
const TRANSIENT_REGISTRATION_ROOT: u64 = 15;
struct MutationRoots {
    // A delivered record can itself live in the graph's Window wrapper
    // store. Keep its nodes rooted while that graph exists, without making
    // the record lease own the entire execution context.
    graph: Option<Weak<dyn HostObjectRooting>>,
    counts: RefCell<HashMap<u64, usize>>,
}
struct RecordRootLease {
    roots: Rc<MutationRoots>,
    nodes: Vec<u64>,
}
impl Drop for RecordRootLease {
    fn drop(&mut self) {
        let mut counts = self.roots.counts.borrow_mut();
        for &node in &self.nodes {
            let count = counts.get_mut(&node).expect("balanced mutation node root");
            *count -= 1;
            if *count == 0 {
                counts.remove(&node);
                if let Some(graph) = self.roots.graph.as_ref().and_then(Weak::upgrade) {
                    graph.SetRoot(node, MUTATION_RECORD_ROOT, false);
                }
            }
        }
    }
}
impl MutationRoots {
    fn Retain(self: &Rc<Self>, target: u64, data: &CapturedMutationData) -> Rc<RecordRootLease> {
        let mut nodes = vec![target];
        if let CapturedMutationData::ChildList {
            added_nodes,
            removed_nodes,
            previous_sibling,
            next_sibling,
        } = data
        {
            nodes.extend(added_nodes);
            nodes.extend(removed_nodes);
            nodes.extend(previous_sibling);
            nodes.extend(next_sibling);
        }
        nodes.sort_unstable();
        nodes.dedup();
        let mut counts = self.counts.borrow_mut();
        for &node in &nodes {
            let count = counts.entry(node).or_default();
            if *count == 0 {
                if let Some(graph) = self.graph.as_ref().and_then(Weak::upgrade) {
                    graph.SetRoot(node, MUTATION_RECORD_ROOT, true);
                }
            }
            *count += 1;
        }
        Rc::new(RecordRootLease {
            roots: self.clone(),
            nodes,
        })
    }
}
#[derive(Clone)]
struct ObserverRecord {
    target: u64,
    data: Rc<CapturedMutationData>,
    old_value: bool,
    _roots: Rc<RecordRootLease>,
}

/// MutationRecord's native owner (mutation_record.cc): one delivered
/// record, the lease that keeps its nodes' wrappers rooted (Blink traces
/// them from the record) and its [SameObject] addedNodes / removedNodes
/// NodeLists, created on first read.
pub struct MutationRecordOwner {
    pub(crate) target: u64,
    pub(crate) data: Rc<CapturedMutationData>,
    pub(crate) old_value: bool,
    _roots: Rc<RecordRootLease>,
    pub(crate) added_nodes: Cell<Option<HostObjectRef>>,
    pub(crate) removed_nodes: Cell<Option<HostObjectRef>>,
}

impl From<ObserverRecord> for MutationRecordOwner {
    fn from(record: ObserverRecord) -> Self {
        Self {
            target: record.target,
            data: record.data,
            old_value: record.old_value,
            _roots: record._roots,
            added_nodes: Cell::new(None),
            removed_nodes: Cell::new(None),
        }
    }
}

/// A script MutationObserver (mutation_observer.cc V8DelegateImpl): its
/// callback and wrapper. Its native owner lives in the facade's wrapper
/// store; the observers owner keeps only a weak reference by id.
pub struct ScriptMutationObserver {
    pub(crate) id: MutationObserverId,
    pub(crate) callback: JavaScriptFunction,
    pub(crate) wrapper: Cell<u64>,
    pub(crate) owner: Weak<DOMNativeMutationObservers>,
}

impl Drop for ScriptMutationObserver {
    fn drop(&mut self) {
        // A collected observer's registrations go with it (Blink's
        // registrations hold the observer weakly).
        if let Some(owner) = self.owner.upgrade() {
            owner.script_observers.borrow_mut().remove(&self.id);
            owner.Disconnect(self.id);
        }
    }
}

/// The facade's half of script MutationObserver delivery
/// (MutationObserver::Deliver, mutation_observer.cc): a wrapper for each
/// delivered MutationRecord, and the report of an exception the callback
/// threw (V8MutationCallback::InvokeAndReportException).
pub trait ScriptMutationObserverHost {
    fn WrapRecord(&self, record: MutationRecordOwner) -> HostObjectRef;
    fn ReportException(&self, runtime: &mut dyn JavaScriptHostRuntime, result: HostResult);
}
pub struct DOMNativeMutationObservers {
    self_: Weak<Self>,
    document: Weak<RefCell<DOM>>,
    document_identity: dom::Node,
    queue: RefCell<Option<Rc<dyn JavaScriptAgentMicrotasks>>>,
    script_delivery: RefCell<WeakJavaScriptFunction>,
    object_namespace: RefCell<WeakJavaScriptHostObjectNamespace>,
    queued: Cell<bool>,
    pending: RefCell<BTreeSet<MutationObserverId>>,
    records: RefCell<HashMap<MutationObserverId, Vec<ObserverRecord>>>,
    delegates: RefCell<HashMap<MutationObserverId, Weak<dyn NativeMutationObserverDelegate>>>,
    /// The generated MutationObserver's script observers by id; delivered
    /// through `script_host` instead of the bootstrap's delivery wrapper.
    script_observers: RefCell<HashMap<MutationObserverId, Weak<ScriptMutationObserver>>>,
    script_host: RefCell<Option<Weak<dyn ScriptMutationObserverHost>>>,
    roots: Rc<MutationRoots>,
}
impl DOMNativeMutationObservers {
    /// Alias the existing Agent queue. Native clients must enqueue on this
    /// exact source owner, including scripted realms' native microtasks.
    pub fn AgentMicrotasks(&self) -> Option<Rc<dyn JavaScriptAgentMicrotasks>> {
        self.queue.borrow().clone()
    }

    pub fn new(document: &Rc<RefCell<DOM>>, graph: Rc<dyn HostObjectRooting>) -> Rc<Self> {
        Self::Create(document, Some(graph), None)
    }
    pub fn ForNativeDocument(
        document: &Rc<RefCell<DOM>>,
        queue: Rc<dyn JavaScriptAgentMicrotasks>,
    ) -> Rc<Self> {
        Self::Create(document, None, Some(queue))
    }
    fn Create(
        document: &Rc<RefCell<DOM>>,
        graph: Option<Rc<dyn HostObjectRooting>>,
        queue: Option<Rc<dyn JavaScriptAgentMicrotasks>>,
    ) -> Rc<Self> {
        let identity = document.borrow().GetDocument().RootHandle();
        let result = Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            document: Rc::downgrade(document),
            document_identity: identity,
            queue: RefCell::new(queue),
            script_delivery: RefCell::new(Default::default()),
            object_namespace: RefCell::new(Default::default()),
            queued: Cell::new(false),
            pending: RefCell::new(BTreeSet::new()),
            records: RefCell::new(HashMap::new()),
            delegates: RefCell::new(HashMap::new()),
            script_observers: RefCell::new(HashMap::new()),
            script_host: RefCell::new(None),
            roots: Rc::new(MutationRoots {
                graph: graph.as_ref().map(Rc::downgrade),
                counts: RefCell::new(HashMap::new()),
            }),
        });
        let sink: Rc<dyn MutationRecordSink> = result.clone();
        document
            .borrow_mut()
            .GetDocumentMut()
            .InstallMutationRecordSink(Rc::downgrade(&sink));
        result
    }
    pub fn BindRuntime(&self, realm: &JavaScriptRealm) {
        *self.queue.borrow_mut() = realm.NativeMicrotasks();
    }
    pub fn BindHostObjectNamespace(&self, namespace: &JavaScriptHostObjectNamespace) {
        *self.object_namespace.borrow_mut() = namespace.Downgrade();
    }
    pub fn BindScriptDelivery(&self, callback: &JavaScriptFunction) {
        *self.script_delivery.borrow_mut() = callback.Downgrade();
    }
    /// The facade's record wrapping and exception reporting for the
    /// generated MutationObserver's delivery.
    pub fn BindScriptObserverHost(&self, host: &Rc<dyn ScriptMutationObserverHost>) {
        *self.script_host.borrow_mut() = Some(Rc::downgrade(host));
    }
    /// MutationObserver::Create(ScriptState, V8MutationCallback)
    /// (mutation_observer.cc:185-194): a new observer id of this document
    /// whose delivery calls `callback`.
    pub fn CreateScriptObserver(&self, callback: JavaScriptFunction) -> Rc<ScriptMutationObserver> {
        let id = self
            .Document()
            .borrow_mut()
            .GetDocumentMut()
            .AllocateMutationObserverId();
        let observer = Rc::new(ScriptMutationObserver {
            id,
            callback,
            wrapper: Cell::new(0),
            owner: self.self_.clone(),
        });
        self.script_observers
            .borrow_mut()
            .insert(id, Rc::downgrade(&observer));
        observer
    }
    /// Node::RegisterMutationObserver for observer `id` on node `target`
    /// with the options MutationObserver::observe validated.
    pub fn Observe(&self, id: MutationObserverId, target: u64, options: MutationObserverOptions) -> bool {
        let Some(document) = self.CurrentDocument() else {
            return false;
        };
        let mut document = document.borrow_mut();
        let d = document.GetDocumentMut();
        let Some(target) = d.FindNodeById(target) else {
            return false;
        };
        d.RegisterMutationObserver(id, target, options)
    }
    /// MutationObserver::takeRecords (mutation_observer.cc:277-282): the
    /// observer's pending records, now owned by the caller.
    pub fn TakeRecordOwners(&self, id: MutationObserverId) -> Vec<MutationRecordOwner> {
        self.Take(id).into_iter().map(MutationRecordOwner::from).collect()
    }
    /// MutationObserver::Deliver (mutation_observer.cc:355-395) for a
    /// generated script observer: the records become MutationRecord
    /// wrappers and the callback runs with the observer as `this` and
    /// second argument. `false` when `id` is not a generated observer (the
    /// bootstrap's delivery wrapper answers it).
    fn DeliverScriptObserver(
        &self,
        id: MutationObserverId,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> bool {
        let Some(observer) = self.script_observers.borrow().get(&id).cloned() else {
            return false;
        };
        let host = self.script_host.borrow().as_ref().and_then(Weak::upgrade);
        let (Some(observer), Some(host)) = (observer.upgrade(), host) else {
            // A collected observer delivers nothing.
            self.Take(id);
            return true;
        };
        let records = self.TakeRecordOwners(id);
        if records.is_empty() {
            return true;
        }
        let records = records
            .into_iter()
            .map(|record| HostValue::Object(host.WrapRecord(record)))
            .collect::<Vec<_>>();
        let wrap = |value: HostValue| {
            self.object_namespace
                .borrow()
                .Upgrade()
                .map_or_else(|| value.clone(), |namespace| namespace.Wrap(value.clone()))
        };
        let this = wrap(HostValue::Object(HostObjectRef {
            id: observer.wrapper.get(),
        }));
        let result = runtime.CallValue(
            &HostValue::JavaScriptFunction(observer.callback.clone()),
            &this,
            &[wrap(HostValue::Array(records)), this.clone()],
        );
        if result.thrown.is_some() || result.exception.is_some() {
            host.ReportException(runtime, result);
        }
        true
    }
    fn CurrentDocument(&self) -> Option<Rc<RefCell<DOM>>> {
        let document = self.document.upgrade()?;
        let current = document.borrow().GetDocument().RootHandle() == self.document_identity;
        current.then_some(document)
    }
    fn Document(&self) -> Rc<RefCell<DOM>> {
        self.CurrentDocument()
            .expect("observer belongs to its original live document")
    }
    fn Queue(&self, id: MutationObserverId) {
        self.pending.borrow_mut().insert(id);
        if self.queued.replace(true) {
            return;
        }
        let owner = self.self_.clone();
        let queue = self
            .queue
            .borrow()
            .clone()
            .expect("bind the canonical Agent queue before observing mutations");
        queue
            .Enqueue(Box::new(move |runtime| {
                if let Some(owner) = owner.upgrade() {
                    owner.Notify(runtime)
                }
            }))
            .expect("enqueue MutationObserver notify microtask");
    }
    fn Notify(&self, mut runtime: Option<&mut dyn JavaScriptHostRuntime>) {
        self.queued.set(false);
        if self
            .CurrentDocument()
            .is_none_or(|document| document.borrow().GetDocument().IsContextDestroyed())
        {
            self.pending.borrow_mut().clear();
            self.records.borrow_mut().clear();
            return;
        }
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for id in pending {
            self.Document()
                .borrow_mut()
                .GetDocumentMut()
                .ClearTransientMutationObservers(id);
            if self.records.borrow().get(&id).is_none_or(Vec::is_empty) {
                continue;
            }
            let delegate = self.delegates.borrow().get(&id).cloned();
            if let Some(delegate) = delegate {
                let records = self.Take(id);
                if records.is_empty() {
                    continue;
                }
                if let Some(delegate) = delegate.upgrade() {
                    let projected = records
                        .iter()
                        .map(|record| NativeMutationRecord {
                            target: record.target,
                            data: match record.data.as_ref() {
                                CapturedMutationData::Attributes {
                                    name,
                                    namespace,
                                    old_value,
                                } => NativeMutationData::Attributes {
                                    name: name.clone(),
                                    namespace: namespace.clone(),
                                    old_value: record
                                        .old_value
                                        .then(|| old_value.clone())
                                        .flatten(),
                                },
                                CapturedMutationData::CharacterData { old_value } => {
                                    NativeMutationData::CharacterData {
                                        old_value: record
                                            .old_value
                                            .then(|| old_value.as_deref().map(Rc::from))
                                            .flatten(),
                                    }
                                }
                                CapturedMutationData::ChildList {
                                    added_nodes,
                                    removed_nodes,
                                    ..
                                } => NativeMutationData::ChildList {
                                    added_nodes: added_nodes.clone(),
                                    removed_nodes: removed_nodes.clone(),
                                },
                            },
                        })
                        .collect::<Vec<_>>();
                    delegate.Deliver(&projected);
                }
            } else {
                assert!(
                    runtime.is_some(),
                    "a native-only Agent cannot contain script observers"
                );
                // The generated MutationObserver delivers natively.
                if self.DeliverScriptObserver(
                    id,
                    runtime
                        .as_mut()
                        .map(|runtime| &mut **runtime)
                        .expect("a native-only Agent cannot contain script observers"),
                ) {
                    continue;
                }
                let callback = self
                    .script_delivery
                    .borrow()
                    .Upgrade()
                    .expect("installed script observer delivery wrapper");
                let document = self.Document();
                let owner = document.borrow();
                let document_id = owner.GetDocument().Node(owner.GetDocument().Root()).Id();
                drop(owner);
                let document_value = HostValue::Object(HostObjectRef { id: document_id });
                let document_value = self.object_namespace.borrow().Upgrade().map_or_else(
                    || document_value.clone(),
                    |namespace| namespace.Wrap(document_value.clone()),
                );
                // The wrapper takes records at this observer's turn, after
                // preceding observers have run, exactly as source Deliver.
                runtime
                    .as_mut()
                    .expect("a native-only Agent cannot contain script observers")
                    .Call(
                        &callback,
                        &HostValue::Undefined(Default::default()),
                        &[HostValue::String(id.0.to_string()), document_value],
                    );
            }
        }
    }
    fn Take(&self, id: MutationObserverId) -> Vec<ObserverRecord> {
        self.records.borrow_mut().remove(&id).unwrap_or_default()
    }
    pub fn Disconnect(&self, id: MutationObserverId) {
        if let Some(document) = self.CurrentDocument() {
            document
                .borrow_mut()
                .GetDocumentMut()
                .DisconnectMutationObserver(id);
        }
        self.records.borrow_mut().remove(&id);
    }
    pub fn TakeRecordsValue(
        &self,
        static_node_list: &dyn Fn(Vec<u64>) -> HostObjectRef,
        id: MutationObserverId,
    ) -> HostValue {
        let records = Rc::new(self.Take(id));
        let mut items = Vec::with_capacity(records.len() + 1);
        items.push(("length".into(), HostValue::Number(records.len() as f64)));
        let null = || HostValue::Null(JavaScriptNull);
        for (index, record) in records.iter().enumerate() {
            let (kind, name, namespace, old, added, removed, previous, next) =
                match record.data.as_ref() {
                    CapturedMutationData::Attributes {
                        name,
                        namespace,
                        old_value,
                    } => (
                        "attributes",
                        HostValue::String(name.clone()),
                        if namespace.is_empty() {
                            null()
                        } else {
                            HostValue::String(namespace.clone())
                        },
                        if record.old_value {
                            old_value
                                .clone()
                                .map(HostValue::String16)
                                .unwrap_or_else(null)
                        } else {
                            null()
                        },
                        null(),
                        null(),
                        null(),
                        null(),
                    ),
                    CapturedMutationData::CharacterData { old_value } => (
                        "characterData",
                        null(),
                        null(),
                        if record.old_value {
                            old_value
                                .as_deref()
                                .map(|units| HostValue::String16(Rc::from(units)))
                                .unwrap_or_else(null)
                        } else {
                            null()
                        },
                        null(),
                        null(),
                        null(),
                        null(),
                    ),
                    CapturedMutationData::ChildList {
                        added_nodes,
                        removed_nodes,
                        previous_sibling,
                        next_sibling,
                    } => (
                        "childList",
                        null(),
                        null(),
                        null(),
                        if added_nodes.is_empty() {
                            null()
                        } else {
                            HostValue::Object(static_node_list(added_nodes.clone()))
                        },
                        if removed_nodes.is_empty() {
                            null()
                        } else {
                            HostValue::Object(static_node_list(removed_nodes.clone()))
                        },
                        previous_sibling
                            .map(|id| HostValue::Object(HostObjectRef { id }))
                            .unwrap_or_else(null),
                        next_sibling
                            .map(|id| HostValue::Object(HostObjectRef { id }))
                            .unwrap_or_else(null),
                    ),
                };
            items.push((
                index.to_string(),
                HostValue::Record(vec![
                    (
                        "target".into(),
                        HostValue::Object(HostObjectRef { id: record.target }),
                    ),
                    ("type".into(), HostValue::String(kind.into())),
                    ("attributeName".into(), name),
                    ("attributeNamespace".into(), namespace),
                    ("oldValue".into(), old),
                    ("addedNodes".into(), added),
                    ("removedNodes".into(), removed),
                    ("previousSibling".into(), previous),
                    ("nextSibling".into(), next),
                ]),
            ));
        }
        // These original source roots live until the current engine has
        // converted every record/node list into its traced JS objects.
        HostValue::Retained(records, Box::new(HostValue::Record(items)))
    }
}
impl MutationRecordSink for DOMNativeMutationObservers {
    fn SetTransientNodeRoot(&self, node: u64, rooted: bool) {
        if let Some(graph) = self.roots.graph.as_ref().and_then(Weak::upgrade) {
            graph.SetRoot(node, TRANSIENT_REGISTRATION_ROOT, rooted);
        }
    }
    fn Activate(&self, id: MutationObserverId) {
        self.Queue(id);
    }
    fn Enqueue(&self, record: CapturedMutationRecord) {
        let roots = self.roots.Retain(record.target, &record.data);
        let data = Rc::new(record.data);
        let mut ids = Vec::with_capacity(record.recipients.len());
        {
            let mut records = self.records.borrow_mut();
            for recipient in record.recipients {
                records
                    .entry(recipient.observer)
                    .or_default()
                    .push(ObserverRecord {
                        target: record.target,
                        data: data.clone(),
                        old_value: recipient.old_value,
                        _roots: roots.clone(),
                    });
                ids.push(recipient.observer);
            }
        }
        for id in ids {
            self.Queue(id);
        }
    }
}
struct DOMNativeMutationObserver {
    owner: Weak<DOMNativeMutationObservers>,
    id: MutationObserverId,
}
impl NativeMutationObserver for DOMNativeMutationObserver {
    fn Observe(&self, target: u64, options: NativeMutationObserverOptions) {
        let owner = self.owner.upgrade().expect("canonical observer owner");
        let document = owner.Document();
        let mut document = document.borrow_mut();
        let d = document.GetDocumentMut();
        let target = d
            .FindNodeById(target)
            .expect("native observer target belongs to this document");
        assert!(d.RegisterMutationObserver(
            self.id,
            target,
            MutationObserverOptions {
                attributes: options.attributes,
                attribute_old_value: options.attribute_old_value,
                attribute_filter: options
                    .attribute_filter
                    .map(|names| names.into_iter().map(str::to_owned).collect()),
                character_data: options.character_data,
                character_data_old_value: options.character_data_old_value,
                child_list: options.child_list,
                subtree: options.subtree,
            }
        ));
    }
    fn Disconnect(&self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.Disconnect(self.id);
        }
    }
}
impl Drop for DOMNativeMutationObserver {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.Disconnect(self.id);
            owner.delegates.borrow_mut().remove(&self.id);
        }
    }
}
impl NativeMutationObserverFactory for DOMNativeMutationObservers {
    fn Create(
        &self,
        delegate: Weak<dyn NativeMutationObserverDelegate>,
    ) -> Rc<dyn NativeMutationObserver> {
        assert!(
            self.queue.borrow().is_some(),
            "bind the document Agent before native observer construction"
        );
        let id = self
            .Document()
            .borrow_mut()
            .GetDocumentMut()
            .AllocateMutationObserverId();
        self.delegates.borrow_mut().insert(id, delegate);
        Rc::new(DOMNativeMutationObserver {
            owner: self.self_.clone(),
            id,
        })
    }
}
