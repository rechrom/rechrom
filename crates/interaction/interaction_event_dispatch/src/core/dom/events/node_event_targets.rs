// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/node.h:1392 (Node::ToNode: a
// Node is its own EventTarget); core/dom/events/event_target.h:145-148 and
// event_target.cc:394-408 (EventTarget::ToNode / ToLocalDOMWindow return
// null for any other target).
// Rechrom glue, not a Chromium class: Blink's Node and LocalDOMWindow are
// EventTargets directly. Rechrom's EventTarget is an `Rc<dyn EventTarget>`,
// so this registry keeps the one target object of each `dom::Node` (the one
// node handle) and of each Document's Window, and projects the DOM's own
// event-path values (dom::DOMEventPath, event_path.cc:42-231) into the
// dispatch EventPath without building a second tree.

//! Node and Window EventTargets of the live DOM owner, and canonical DOM
//! event-path projections.
//!
//! A node target IS its `dom::Node` (`EventTarget::ToNode`); the registry
//! only gives each node one target object, so targets compare by pointer as
//! Blink's `Node*` does. DOM freezes tree/slot/scope facts; the projection
//! names their nodes with `dom::Node` and keeps that snapshot alive during
//! reentry.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

use dom::{
    persistent_document::{DOMNamespace, DOMNodeType},
    DOMEventPath, Document,
};
use crate::core::dom::events::{
    event::{
        Event, EventPathRef, EventRef, EventTarget, EventTargetKind,
        EventTargetRef,
    },
    event_dispatcher::DispatchPathRef,
    event_path::{
        DOMEventPathSnapshotRef,
        DocumentIdentityRef, EventPath as DispatchEventPath, EventPathEntry, EventPathNodeFacts,
        EventPathScope, TreeScopeRef,
    },
};

/// The live DOM owner the targets and paths borrow.
pub type InteractionDocument = Rc<RefCell<dom::DOM>>;

// Node::ToNode (node.h:1392). A retained node still owns its original
// arena after a Window replacement. Only pseudo lookup needs the registry.
struct NodeEventTarget {
    document: InteractionDocument,
    node: dom::Node,
    registry: Weak<DomEventTargets>,
}

impl EventTarget for NodeEventTarget {
    fn SecurityOriginOwner(&self) -> Option<Rc<dyn weborigin::security::SecurityOriginOwner>> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        (document.ArenaId() == self.node.ArenaId()).then(|| {
            document.SecurityContext().Origin().clone()
                as Rc<dyn weborigin::security::SecurityOriginOwner>
        })
    }
    fn ToNode(&self) -> Option<dom::Node> {
        Some(self.node)
    }
    fn Kind(&self) -> EventTargetKind {
        EventTargetKind::Node
    }
    fn IsPseudoElement(&self) -> bool {
        self.pseudo_facts().is_some()
    }
    fn IsConnected(&self) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        self.node.Index(document)
            .is_some_and(|index| document.IsConnectedToDocument(index))
    }
    fn HasActivationBehavior(&self) -> bool {
        self.pseudo_facts()
            .is_some_and(|facts| facts.HasActivationBehavior())
    }
    fn CorrespondingElement(&self) -> Option<EventTargetRef> {
        let element = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = self.node.Index(document)?;
            document
                .PseudoElementFacts(index)
                .map(|p| document.NodeHandle(p.originating_element))?
        };
        Some(self.registry.upgrade()?.Target(element))
    }
}
impl NodeEventTarget {
    fn pseudo_facts(&self) -> Option<dom::persistent_document::DOMPseudoElementFacts> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.PseudoElementFacts(self.node.Index(document)?)
    }
}

// The Document and the registry that exposes its Window must change
// together, and only when the replacement is published.
struct WindowBinding {
    document: InteractionDocument,
    registry: Weak<DomEventTargets>,
}

/// LocalDOMWindow is both the Window EventTarget and UIEvent.view. Reuse
/// keeps this allocation, its capabilities and its attachment state.
pub struct WindowDocumentOwner {
    self_: Weak<Self>,
    binding: RefCell<WindowBinding>,
    capabilities: crate::core::input::input_device_capabilities::InputDeviceCapabilitiesConstants,
    attached: Cell<bool>,
}

impl WindowDocumentOwner {
    fn new(binding: WindowBinding) -> Rc<Self> {
        Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            binding: RefCell::new(binding),
            capabilities: Default::default(),
            attached: Cell::new(true),
        })
    }

    pub fn Document(&self) -> InteractionDocument {
        self.binding.borrow().document.clone()
    }
    pub fn IsAttached(&self) -> bool {
        self.attached.get()
    }
    pub fn DetachFrame(&self) {
        self.attached.set(false);
    }
}

impl crate::core::events::ui_event::AbstractView for WindowDocumentOwner {}

impl EventTarget for WindowDocumentOwner {
    fn Kind(&self) -> EventTargetKind {
        EventTargetKind::Window
    }
    fn AsAbstractView(&self) -> Option<crate::core::events::ui_event::AbstractViewRef> {
        self.binding.borrow().registry.upgrade()?;
        Some(self.self_.upgrade()?)
    }
}

// Only a live root has a Window. Parser handoff can temporarily expose
// another arena on the same owner. Keep the report supplement with that
// root, even when two registries share a Window during replacement.
struct WindowEntry {
    root: dom::Node,
    window: Rc<WindowDocumentOwner>,
    reports: std::cell::OnceCell<Rc<crate::core::frame::reporting_context::ReportingContext>>,
}

impl WindowEntry {
    fn new(root: dom::Node, window: Rc<WindowDocumentOwner>) -> Self {
        Self { root, window, reports: Default::default() }
    }

    fn matches(&self, target: &dyn EventTarget) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.window), target)
    }
}

/// The EventTarget objects of the live DOM owner: one per `dom::Node` and
/// one Window per Document (keyed by its Document node). `dom::Node` already
/// names its arena, so equal node ids in other documents never alias.
/// Detached targets retain the same object.
pub struct DomEventTargets {
    self_: Weak<Self>,
    document: InteractionDocument,
    nodes: RefCell<HashMap<dom::Node, Rc<NodeEventTarget>>>,
    scopes: RefCell<HashMap<dom::Node, TreeScopeRef>>,
    documents: RefCell<HashMap<dom::Node, DocumentIdentityRef>>,
    windows: RefCell<Vec<WindowEntry>>,
    console_storage:
        Rc<crate::core::frame::reporting_context::ConsoleMessageStorage>,
}

/// The one seam back to `u64` targets, inverse of
/// [`DomEventTargets::ResolveTarget`]: the WebAPI host id of a Node or
/// Window target (the node id, 0 for a Window), for the interfaces still
/// keyed by `u64` (focus/default-action state until round B2, editing until
/// C1, WebAPI listener and wrapper keys). Code that wants the node calls
/// `EventTarget::ToNode`.
pub fn HostTargetId(target: &EventTargetRef) -> Option<u64> {
    match target.Kind() {
        EventTargetKind::Window => Some(0),
        _ => target.ToNode().map(|node| node.Id()),
    }
}

impl DomEventTargets {
    /// The EventTarget a Node is (node.h:1392: Blink's Node is its own
    /// EventTarget). One object per node, so targets compare by pointer as
    /// `Node*` does. Reads no DOM state, so it is safe while the Document
    /// is borrowed.
    pub fn Target(&self, node: dom::Node) -> EventTargetRef {
        self.nodes
            .borrow_mut()
            .entry(node)
            .or_insert_with(|| Rc::new(NodeEventTarget {
                document: self.document.clone(),
                node,
                registry: self.self_.clone(),
            }))
            .clone()
    }
    /// The EventTarget of `node` while it is a live node of the current
    /// Document, else None (a removed or other-Document node). Code holding
    /// a `dom::Node` that the Document may have dropped calls this instead
    /// of [`Self::Target`].
    pub fn LiveTarget(&self, node: dom::Node) -> Option<EventTargetRef> {
        let live = node.Index(self.document.borrow().GetDocument()).is_some();
        live.then(|| self.Target(node))
    }
    /// Seam for node ids still held as `u64` by the focus, hit-testing and
    /// default-action state (round B2), editing (C1) and WebAPI host ids:
    /// the EventTarget of node `node_id` of the current document (0 names
    /// the Window), or None when the node is gone. Code holding a
    /// `dom::Node` calls [`Self::Target`].
    pub fn ResolveTarget(&self, node_id: u64) -> Option<EventTargetRef> {
        let node = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if node_id == 0 {
                let window: EventTargetRef = self.window(document.RootHandle());
                return Some(window);
            }
            document.NodeHandle(document.FindNodeById(node_id)?)
        };
        Some(self.Target(node))
    }
    /// Document::domWindow(): the current Document's LocalDOMWindow.
    pub fn DomWindow(&self) -> EventTargetRef {
        self.WindowDocument()
    }
    pub fn new(document: InteractionDocument) -> Rc<Self> {
        Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            document,
            nodes: RefCell::new(HashMap::new()),
            scopes: RefCell::new(HashMap::new()),
            documents: RefCell::new(HashMap::new()),
            windows: RefCell::new(Vec::new()),
            console_storage: Rc::new(Default::default()),
        })
    }

    /// LocalDOMWindow::ClearForReuse keeps the Window and gives the new
    /// Document a fresh node/scope registry. No listener or node table is copied.
    pub fn ForWindowReuse(document: InteractionDocument, previous: &Rc<Self>) -> Rc<Self> {
        let previous_document = previous.document.borrow().GetDocument().RootHandle();
        let window = previous.window(previous_document);
        let current = Self::new(document);
        let current_document = current.document.borrow().GetDocument().RootHandle();
        current.windows.borrow_mut().push(WindowEntry::new(current_document, window));
        current
    }

    /// The registry's original Document, including an unpublished replacement.
    pub fn DocumentOwner(&self) -> InteractionDocument {
        self.document.clone()
    }

    /// document.cc:8913-8926. Keyboard and editing commands share this exact
    /// target selection, without a visible-selection query or layout barrier.
    /// `focused` is the Document's focused_element_.
    pub fn EventTargetNodeForDocument(
        &self,
        focused: Option<dom::Element>,
    ) -> Option<EventTargetRef> {
        // PluginDocument is absent from the embedding's document kinds.
        let node = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if let Some(focused) = focused.filter(|focused| focused.Index(document).is_some()) {
                // Target reads no DOM state, so the borrow may stay live.
                return Some(self.Target(focused.AsNode()));
            }
            let body = (document.DocumentType(document.Root())
                == dom::persistent_document::DOMDocumentType::kHTML)
                .then(|| document.BodyElement())
                .flatten();
            document.NodeHandle(body.or_else(|| document.DocumentElement())?)
        };
        Some(self.Target(node))
    }

    fn window_binding(&self) -> WindowBinding {
        WindowBinding {
            document: self.document.clone(),
            registry: self.self_.clone(),
        }
    }

    /// Publish only after the source Window choice and graph preparation.
    pub fn PublishWindowDocument(&self) {
        let holder = self.WindowDocument();
        let previous = holder.binding.replace(self.window_binding());
        holder.attached.set(true);
        drop(previous);
    }

    pub fn WindowDocument(&self) -> Rc<WindowDocumentOwner> {
        let document = self.document.borrow().GetDocument().RootHandle();
        self.window(document)
    }

    fn window(&self, document: dom::Node) -> Rc<WindowDocumentOwner> {
        let mut windows = self.windows.borrow_mut();
        if let Some(entry) = windows.iter().find(|entry| entry.root == document) {
            return entry.window.clone();
        }
        let window = WindowDocumentOwner::new(self.window_binding());
        windows.push(WindowEntry::new(document, window.clone()));
        window
    }

    /// LocalDOMWindow::document(): the Document node of `target` when it is
    /// a Window of this registry, else None.
    pub fn WindowDocumentNode(&self, target: &EventTargetRef) -> Option<dom::Node> {
        self.windows
            .borrow()
            .iter()
            .find(|entry| entry.matches(target.as_ref()))
            .map(|entry| entry.root)
    }

    /// The arena of the Document `target` belongs to (Node::GetDocument, or
    /// LocalDOMWindow::document() for a Window of this registry); compare
    /// with `Document::ArenaId`. Reads no DOM state.
    pub fn DocumentArenaId(&self, target: &EventTargetRef) -> Option<u64> {
        match target.ToNode() {
            Some(node) => Some(node.ArenaId()),
            None => self
                .WindowDocumentNode(target)
                .map(|document| document.ArenaId()),
        }
    }

    /// Reads the registry's live Document for one query (Blink reads its
    /// Document directly); no borrow survives the call.
    pub fn ReadDocument<T>(&self, read: impl FnOnce(&Document) -> T) -> T {
        read(self.document.borrow().GetDocument())
    }

    /// Reads the live Node `target` is (EventTarget::ToNode) in the
    /// registry's Document: None for a node of another Document, a removed
    /// node or a non-node target. A Window of this registry reads its
    /// Document node (LocalDOMWindow::document()).
    pub fn ReadNode<T>(
        &self,
        target: &EventTargetRef,
        read: impl FnOnce(&Document, usize) -> T,
    ) -> Option<T> {
        let node = target.ToNode();
        let window_document = match node {
            Some(_) => None,
            None => Some(self.WindowDocumentNode(target)?),
        };
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = match (node, window_document) {
            (Some(node), _) => node.Index(document)?,
            (None, Some(window_document)) => {
                if window_document.ArenaId() != document.ArenaId() {
                    return None;
                }
                document.Root()
            }
            (None, None) => return None,
        };
        Some(read(document, index))
    }

    /// The EventTarget of the Node `read` relates to `target`'s Node (a
    /// parent, shadow host, flat-tree parent ...), in the same Document.
    pub fn RelatedNode(
        &self,
        target: &EventTargetRef,
        read: impl FnOnce(&Document, usize) -> Option<usize>,
    ) -> Option<EventTargetRef> {
        let related = self.ReadNode(target, |document, index| {
            read(document, index).map(|related| document.NodeHandle(related))
        })??;
        Some(self.Target(related))
    }

    /// Node::parentNode.
    pub fn ParentNode(&self, target: &EventTargetRef) -> Option<EventTargetRef> {
        self.RelatedNode(target, |document, index| document.Node(index).Parent())
    }

    /// Node::IsElementNode.
    pub fn IsElement(&self, target: &EventTargetRef) -> bool {
        self.ReadNode(target, |document, index| {
            document.Node(index).Type() == DOMNodeType::kElement
        })
        .unwrap_or(false)
    }

    /// Node::IsTextNode.
    pub fn IsTextNode(&self, target: &EventTargetRef) -> bool {
        self.ReadNode(target, |document, index| {
            document.Node(index).Type() == DOMNodeType::kText
        })
        .unwrap_or(false)
    }

    /// Node::IsPseudoElement.
    pub fn IsPseudoElement(&self, target: &EventTargetRef) -> bool {
        self.ReadNode(target, |document, index| {
            document.PseudoElementFacts(index).is_some()
        })
        .unwrap_or(false)
    }

    /// FlatTreeTraversal::Parent.
    pub fn FlatTreeParent(&self, target: &EventTargetRef) -> Option<EventTargetRef> {
        self.RelatedNode(target, |document, index| document.FlatTreeParent(index))
    }

    /// Node::ParentOrShadowHostElement.
    pub fn ParentOrShadowHostElement(&self, target: &EventTargetRef) -> Option<EventTargetRef> {
        self.RelatedNode(target, |document, index| {
            document.ParentOrShadowHostElement(index)
        })
    }

    /// Node::IsShadowIncludingInclusiveAncestorOf.
    pub fn IsShadowIncludingInclusiveAncestorOf(
        &self,
        ancestor: &EventTargetRef,
        node: &EventTargetRef,
    ) -> bool {
        let Some(ancestor) = self.ReadNode(ancestor, |_, index| index) else {
            return false;
        };
        self.ReadNode(node, |document, index| {
            document.IsShadowIncludingInclusiveAncestor(ancestor, index)
        })
        .unwrap_or(false)
    }

    /// TreeScope::Retarget (tree_scope.cc:662-689) of `node` against the
    /// tree scope of `current`'s Node, or against `node`'s Document
    /// (Document::Retarget) when there is no Node current target
    /// (event.cc:280-291). A non-node or detached target is returned as is.
    pub fn Retarget(
        &self,
        node: &EventTargetRef,
        current: Option<&EventTargetRef>,
    ) -> EventTargetRef {
        let retargeted = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let Some(index) = node.ToNode().and_then(|node| node.Index(document)) else {
                return node.clone();
            };
            let context = current
                .and_then(|current| current.ToNode())
                .and_then(|current| current.Index(document))
                .unwrap_or_else(|| document.Root());
            document.NodeHandle(document.RetargetEventSource(index, context))
        };
        self.Target(retargeted)
    }

    pub fn InputDeviceCapabilities(
        &self,
        fires_touch: bool,
    ) -> crate::core::events::ui_event::InputDeviceCapabilitiesRef {
        self.WindowDocument().capabilities.FiresTouchEvents(fires_touch)
    }

    /// UIEvent.view is the same Window allocation used as dispatch target.
    pub fn WindowView(&self) -> crate::core::events::ui_event::AbstractViewRef {
        self.WindowDocument()
    }

    /// The original Window supplement, keyed by its immutable Document owner.
    /// Event and observer projections retain this same ReportingContext Rc.
    pub fn ReportingContextForView(
        &self,
        view: &crate::core::events::ui_event::AbstractViewRef,
    ) -> Option<Rc<crate::core::frame::reporting_context::ReportingContext>> {
        let windows = self.windows.borrow();
        let entry = windows.iter().find(|entry| entry.matches(view.as_ref()))?;
        Some(entry.reports.get_or_init(Default::default).clone())
    }
    pub fn ConsoleMessageStorage(
        &self,
    ) -> Rc<crate::core::frame::reporting_context::ConsoleMessageStorage> {
        self.console_storage.clone()
    }

    /// Node::ownerDocument() as its EventTarget. Document derives from Node
    /// in Blink, so this is the Document node's own target rather than a
    /// synthetic target kind or sentinel identity. A Window names its
    /// Document (LocalDOMWindow::document()).
    pub fn OwnerDocumentTarget(&self, target: &EventTargetRef) -> Option<EventTargetRef> {
        let document = match target.ToNode() {
            Some(_) => self.ReadNode(target, |document, _| document.RootHandle())?,
            None => self.WindowDocumentNode(target)?,
        };
        Some(self.Target(document))
    }

    fn scope(&self, root: dom::Node) -> TreeScopeRef {
        self.scopes
            .borrow_mut()
            .entry(root)
            .or_insert_with(|| Rc::new(root))
            .clone()
    }

    fn document_identity(&self, owner: dom::Node) -> DocumentIdentityRef {
        self.documents
            .borrow_mut()
            .entry(owner)
            .or_insert_with(|| Rc::new(owner))
            .clone()
    }
}


pub type DomEventListenerQuery = Rc<dyn Fn(u64, &str) -> bool>;

struct DomEventPathsState {
    targets: Rc<DomEventTargets>,
    listeners: DomEventListenerQuery,
}

#[derive(Clone)]
pub struct DomEventPaths(Rc<DomEventPathsState>);

impl DomEventPaths {
    pub fn new(targets: Rc<DomEventTargets>, listeners: DomEventListenerQuery) -> Self {
        Self(Rc::new(DomEventPathsState {
            targets,
            listeners,
        }))
    }


    fn concrete_path(&self, path: &EventPathRef) -> DispatchPathRef {
        path.clone()
    }

    /// The EventTarget `node` is (Blink's implicit Node* -> EventTarget*).
    pub fn Target(&self, node: dom::Node) -> EventTargetRef {
        self.0.targets.Target(node)
    }
}

impl DomEventPaths {
    /// EventPath::EventPath(node, event): the dispatch path for `node`.
    pub fn Create(&self, node: &EventTargetRef, event: &Event) -> EventPathRef {
        let snapshot = self.Snapshot(node, Some(event));
        Rc::new(RefCell::new(DispatchEventPath::new(
            snapshot,
            self.clone(),
            Some(event),
            true,
        )))
    }
}

// EventDispatcher reaches the path factory directly (event_dispatcher.cc:82-93,
// 253, 380).
impl DomEventPaths {
    pub fn InitEventPath(&self, node: &EventTargetRef, event: &EventRef) -> DispatchPathRef {
        let interface = {
            let mut event = event.borrow_mut();
            let base = event.BaseEventMut();
            base.InitEventPath(node, self);
            base.GetEventPath()
        };
        let path = self.concrete_path(&interface);
        let effect = path.borrow_mut().TakeInitializationEffect();
        if let Some(pseudo) = effect.pseudo_element_target {
            // CSSPseudoElementInterface is stable in the source revision.
            event
                .borrow_mut()
                .BaseEventMut()
                .SetPseudoElementTarget(&pseudo, true);
        }
        path
    }

    pub fn EventTargetRespectingTargetRules(&self, node: &EventTargetRef) -> EventTargetRef {
        if node.IsPseudoElement() && !node.HasActivationBehavior() && node.IsConnected() {
            node.CorrespondingElement()
                .expect("pseudo target has an originating element")
        } else {
            node.clone()
        }
    }
}

/// One dispatch's projection of the DOM's event-path values (the snapshot
/// EventPath reads while listeners mutate the live DOM). Its nodes are
/// `dom::Node`s of the Document `document` names.
pub struct DomEventPathProjection {
    canonical: DOMEventPath,
    // The Document node of the arena the path was built in.
    document: dom::Node,
    target: dom::Node,
    pseudo_element_target: Option<dom::Node>,
    paths: DomEventPaths,
    entries: Vec<EventPathEntry>,
    scopes: Vec<EventPathScope>,
}

impl DomEventPaths {
    /// The DOM's immutable path values for `node` (event_path.cc:42-151).
    pub fn Snapshot(&self, node: &EventTargetRef, event: Option<&Event>) -> DOMEventPathSnapshotRef {
        let node = node
            .ToNode()
            .expect("dispatch target is a Node of the DOM owner");
        let owner = self.0.targets.document.borrow();
        let document = owner.GetDocument();
        assert_eq!(
            node.ArenaId(),
            document.ArenaId(),
            "target arena is current"
        );
        let index = node
            .Index(document)
            .expect("dispatch node remains retained by DOM");
        // Related-target paths use EventPath(node, nullptr), which crosses the
        // original shadow root. DOM alone owns assigned-slot/host traversal.
        let canonical = DOMEventPath::ForEvent(
            document,
            index,
            event.is_none_or(Event::composed),
            event.map(|event| dom::event_path::DOMEventPathEvent {
                name: event.r#type(),
                class: match event.EventPathClass() {
                    crate::core::dom::events::event::EventPathClass::Other => {
                        dom::event_path::DOMEventPathClass::Other
                    }
                    crate::core::dom::events::event::EventPathClass::Keyboard => {
                        dom::event_path::DOMEventPathClass::Keyboard
                    }
                    crate::core::dom::events::event::EventPathClass::Touch => {
                        dom::event_path::DOMEventPathClass::Touch
                    }
                },
            }),
        );
        // The DOM path names nodes of this same arena by id.
        let handle = |id: u64| {
            document.NodeHandle(
                document
                    .FindNodeById(id)
                    .expect("event path node belongs to the DOM arena"),
            )
        };
        let targets = &self.0.targets;
        let scopes = canonical
            .TreeScopes()
            .iter()
            .map(|scope| EventPathScope {
                identity: targets.scope(handle(scope.root_node_id)),
                root_node: handle(scope.root_node_id),
                parent: scope.parent.map(|parent| {
                    targets.scope(handle(canonical.TreeScopes()[parent].root_node_id))
                }),
                target: scope.target.map(|id| targets.Target(handle(id))),
                is_closed_shadow_root: scope.closed,
                containing_closed_shadow_tree: scope.containing_closed_tree.map(|closed| {
                    targets.scope(handle(canonical.TreeScopes()[closed].root_node_id))
                }),
                pre_order: i32::try_from(scope.pre_order).expect("scope order fits i32"),
                post_order: i32::try_from(scope.post_order).expect("scope order fits i32"),
            })
            .collect();
        let entries = canonical
            .Entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let facts = canonical.EntryFacts(index);
                let scope = &canonical.TreeScopes()[canonical.EntryTreeScope(index)];
                let node = handle(entry.invocation_target);
                EventPathEntry {
                    node,
                    current_target: targets.Target(node),
                    tree_scope: targets.scope(handle(scope.root_node_id)),
                    invocation_target_in_shadow_tree: facts.in_shadow_tree,
                    is_document: facts.is_document,
                    // Only DOM's active document supplies this environment's
                    // Window. Detached documents have no Window.
                    dom_window: (canonical.DocumentTarget() == Some(entry.invocation_target))
                        .then(|| {
                            let window: EventTargetRef = targets.window(document.RootHandle());
                            window
                        }),
                    is_disabled_form_control: facts.is_disabled_form_control,
                }
            })
            .collect();
        let target = handle(canonical.Target());
        let pseudo_element_target = canonical.PseudoElementTarget().map(|id| handle(id));
        Rc::new(DomEventPathProjection {
            document: document.RootHandle(),
            target,
            pseudo_element_target,
            canonical,
            paths: self.clone(),
            entries,
            scopes,
        })
        // `owner` and every arena reference are released here, before any
        // translated context or listener can invoke script.
    }
}

impl DomEventPathProjection {
    pub fn Target(&self) -> dom::Node {
        self.target
    }

    pub fn Entries(&self) -> &[EventPathEntry] {
        &self.entries
    }

    pub fn TreeScopes(&self) -> &[EventPathScope] {
        &self.scopes
    }

    pub fn NodeFacts(&self, target: &EventTargetRef) -> Option<EventPathNodeFacts> {
        let targets = &self.paths.0.targets;
        let node = target.ToNode()?;
        if node.ArenaId() != self.document.ArenaId() {
            return None;
        }
        if let Some(index) = self
            .canonical
            .Entries()
            .iter()
            .position(|entry| entry.invocation_target == node.Id())
        {
            let facts = self.canonical.EntryFacts(index);
            return Some(EventPathNodeFacts {
                tree_scope: self.scopes[self.canonical.EntryTreeScope(index)]
                    .identity
                    .clone(),
                document: targets.document_identity(facts.document_owner),
                is_pseudo_element: facts.is_pseudo_element,
                has_parent_node: facts.has_parent,
                is_svg_element: facts.is_svg_element,
            });
        }
        // Related/touch adjustment asks for targets outside the invocation
        // path before dispatch. Read just those node facts from their owner;
        // the canonical related Snapshot supplies all scope traversal/order.
        let owner = targets.document.borrow();
        let document = owner.GetDocument();
        let index = node.Index(document)?;
        let dom_node = document.Node(index);
        Some(EventPathNodeFacts {
            tree_scope: targets.scope(document.NodeHandle(document.TreeScopeRoot(index))),
            document: targets.document_identity(document.NodeDocumentHandle(index)),
            is_pseudo_element: false, // DOM pseudos are not arena EventTargets.
            has_parent_node: dom_node.Parent().is_some(),
            is_svg_element: dom_node.Type() == DOMNodeType::kElement
                && dom_node.Namespace() == DOMNamespace::kSVG,
        })
    }

    pub fn IsInclusiveAncestorTreeScopeOf(
        &self,
        ancestor: &TreeScopeRef,
        scope: &TreeScopeRef,
    ) -> bool {
        let index = |identity| {
            self.scopes
                .iter()
                .position(|scope| Rc::ptr_eq(&scope.identity, identity))
        };
        let (Some(ancestor), Some(scope)) = (index(ancestor), index(scope)) else {
            return false;
        };
        self.canonical
            .IsInclusiveAncestorTreeScopeOf(ancestor, scope)
    }

    pub fn HasEventListeners(&self, node: dom::Node, event_type: &str) -> bool {
        node.ArenaId() == self.document.ArenaId()
            && (self.paths.0.listeners)(node.Id(), event_type)
    }

    pub fn PseudoElementTarget(&self) -> Option<EventTargetRef> {
        self.pseudo_element_target
            .map(|node| self.paths.0.targets.Target(node))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_window_keeps_its_view_when_the_previous_registry_drops() {
        let old: InteractionDocument = Default::default();
        let old_arena = Rc::downgrade(&old);
        let previous = DomEventTargets::new(old);
        let window = previous.DomWindow();
        let view = window.AsAbstractView().unwrap();
        let holder = previous.WindowDocument();
        let reports = previous.ReportingContextForView(&view).unwrap();
        let touch = previous.InputDeviceCapabilities(true);
        let node = previous.OwnerDocumentTarget(&window).unwrap();
        assert!(node.AsAbstractView().is_none());

        let document: InteractionDocument = Default::default();
        let current = DomEventTargets::ForWindowReuse(document.clone(), &previous);
        assert!(Rc::ptr_eq(&holder.Document(), &previous.DocumentOwner()));
        assert!(Rc::ptr_eq(&window, &current.DomWindow()));
        assert!(Rc::ptr_eq(&holder, &current.WindowDocument()));
        assert!(!Rc::ptr_eq(&reports, &current.ReportingContextForView(&view).unwrap()));
        assert!(current.ReadNode(&node, |_, _| ()).is_none());

        holder.DetachFrame();
        assert!(!holder.IsAttached());
        current.PublishWindowDocument();
        drop(previous);
        assert!(holder.IsAttached());
        assert!(Rc::ptr_eq(&holder.Document(), &document));
        assert!(Rc::ptr_eq(&view, &window.AsAbstractView().unwrap()));
        assert!(Rc::ptr_eq(&touch, &current.InputDeviceCapabilities(true)));
        assert!(old_arena.upgrade().is_some());
        drop(node);
        assert!(old_arena.upgrade().is_none());
        drop(current);
        assert!(window.AsAbstractView().is_none());
    }

    #[test]
    fn parser_handoff_restores_the_original_root_window_and_reports() {
        let owner: InteractionDocument = Default::default();
        let targets = DomEventTargets::new(owner.clone());
        let first = targets.WindowView();
        let reports = targets.ReportingContextForView(&first).unwrap();
        let mut parser = dom::DOM::new();
        dom::DOM::WithDocument(&owner, parser.GetDocumentMut(), || {
            let other = targets.WindowView();
            assert!(!Rc::ptr_eq(&first, &other));
            assert!(!Rc::ptr_eq(&reports, &targets.ReportingContextForView(&other).unwrap()));
            assert!(Rc::ptr_eq(&other, &targets.WindowView()));
        });
        assert!(Rc::ptr_eq(&first, &targets.WindowView()));
        assert!(Rc::ptr_eq(&reports, &targets.ReportingContextForView(&first).unwrap()));
    }

    #[test]
    fn abandoning_a_replacement_preserves_the_live_window_binding() {
        let active = DomEventTargets::new(Default::default());
        let window = active.DomWindow();
        let view = active.WindowView();
        let reports = active.ReportingContextForView(&view).unwrap();
        let candidate = DomEventTargets::ForWindowReuse(Default::default(), &active);
        let discarded = Rc::downgrade(&candidate.DocumentOwner());
        drop(candidate);
        assert!(discarded.upgrade().is_none());
        assert!(Rc::ptr_eq(&active.WindowDocument().Document(), &active.DocumentOwner()));
        assert!(Rc::ptr_eq(&view, &window.AsAbstractView().unwrap()));
        assert!(Rc::ptr_eq(&reports, &active.ReportingContextForView(&view).unwrap()));

        let unrelated = DomEventTargets::new(Default::default());
        assert!(unrelated.WindowDocumentNode(&window).is_none());
        assert!(unrelated.ReportingContextForView(&view).is_none());
    }
}
