//! TreeWalker, NodeIterator and NodeFilter (idl/tree_walker.idl,
//! node_iterator.idl, node_filter.idl): Blink core/dom tree_walker.cc,
//! node_iterator.cc and node_iterator_base.cc at 6c1d401fcca5.
//!
//! The owners live in the facade's wrapper store (`DOMWrapperStore`). The
//! NodeIterator's reference and candidate pointers are the DOM-owned
//! `dom::DOMNodeIteratorHandle`, which the Document moves out from under a
//! removed node (Document::NodeWillBeRemoved); the TreeWalker keeps only
//! its root and current node. The filter is the callback interface's
//! function (`idlCallbackInterface`); `NodeFilterHost` calls it with no
//! Document borrow held, so each step borrows the shared DOM owner only
//! while it reads the tree.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::{DOMNodeIteratorHandle, Document, DOM};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptFunction};
use webapi_bindings::idl::{
    FromIDLValue, IDLContext, IDLException, IDLOperation, IDLResult,
};

use crate::idl::*;
use crate::wrappers::{DOMWrapperStore, NativeOf};

/// node_filter.idl's acceptNode results (V8NodeFilter::FILTER_*).
pub const FILTER_ACCEPT: u16 = 1;
pub const FILTER_REJECT: u16 = 2;
pub const FILTER_SKIP: u16 = 3;

/// V8NodeFilter::acceptNode: the facade calls the filter (a callable
/// object itself, or the object's `acceptNode`, as `idlCallbackInterface`
/// resolved it) with the node's wrapper in the current script invocation
/// and returns its result, or the thrown exception as
/// `IDLException::Script`. The caller holds no Document borrow.
pub trait NodeFilterHost {
    fn CallFilter(&mut self, filter: &JavaScriptFunction, node: HostObjectRef) -> IDLResult<HostValue>;
}

/// Node::getNodeType (node.h) of node `index`.
pub(crate) fn NodeType(document: &Document, index: usize) -> u16 {
    let node = document.Node(index);
    match node.Type() {
        DOMNodeType::kElement => 1,
        DOMNodeType::kText if node.IsCDATASection() => 4,
        DOMNodeType::kText => 3,
        DOMNodeType::kProcessingInstruction => 7,
        DOMNodeType::kComment => 8,
        DOMNodeType::kDocument => 9,
        DOMNodeType::kDocumentType => 10,
        DOMNodeType::kDocumentFragment => 11,
    }
}

/// NodeIteratorBase (node_iterator_base.h): root, whatToShow, filter and
/// the active flag that rejects a recursive filter call.
pub struct NodeIteratorBase {
    root: u64,
    what_to_show: u32,
    filter: Option<JavaScriptFunction>,
    active: Cell<bool>,
}

/// Unsets the active flag when AcceptNode returns or throws
/// (base::AutoReset in NodeIteratorBase::AcceptNode).
struct ActiveScope<'a>(&'a Cell<bool>);

impl Drop for ActiveScope<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl NodeIteratorBase {
    fn new(root: u64, what_to_show: u32, filter: Option<JavaScriptFunction>) -> Self {
        Self {
            root,
            what_to_show,
            filter,
            active: Cell::new(false),
        }
    }

    // cpp: node_iterator_base.cc:42-88 NodeIteratorBase::AcceptNode.
    fn AcceptNode(
        &self,
        owner: &RefCell<DOM>,
        host: &mut dyn NodeFilterHost,
        node: u64,
    ) -> IDLResult<u16> {
        // 1. If the active flag is set, throw an "InvalidStateError".
        if self.active.get() {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "Filter function can't be recursive",
            ));
        }
        // 2-3. The (nodeType - 1)th bit of whatToShow.
        let node_type = {
            let owner = owner.borrow();
            let document = owner.GetDocument();
            let index = document
                .FindNodeById(node)
                .ok_or_else(|| IDLException::TypeError("The node no longer exists.".into()))?;
            NodeType(document, index)
        };
        if (1u32 << (node_type - 1)) & self.what_to_show == 0 {
            return Ok(FILTER_SKIP);
        }
        // 4. If filter is null, return FILTER_ACCEPT.
        let Some(filter) = &self.filter else {
            return Ok(FILTER_ACCEPT);
        };
        // 5-7. Set the active flag, call acceptNode, rethrow, unset.
        self.active.set(true);
        let _scope = ActiveScope(&self.active);
        let result = host.CallFilter(filter, HostObjectRef { id: node })?;
        <u16 as FromIDLValue>::FromIDLValue(
            &result,
            &IDLContext {
                interface: "NodeFilter",
                member: "acceptNode",
                operation: IDLOperation::Call,
                argument: 0,
                type_name: "unsigned short",
            },
        )
    }

    /// The nodes the owner keeps alive (Blink traces root_).
    fn Root(&self) -> u64 {
        self.root
    }
}

/// Document::createTreeWalker / createNodeIterator: the root must be a
/// node of this document's arena.
fn RootIndex(document: &Document, root: HostObjectRef) -> IDLResult<usize> {
    document
        .FindNodeById(root.id)
        .ok_or_else(|| IDLException::TypeError("parameter 1 is not of type 'Node'.".into()))
}

// ------------------------------------------------------------ TreeWalker

/// TreeWalker (tree_walker.h): NodeIteratorBase plus current_.
pub struct TreeWalkerOwner {
    base: NodeIteratorBase,
    current: Cell<u64>,
}

impl TreeWalkerOwner {
    /// The node wrappers this walker keeps alive (TreeWalker::Trace:
    /// current_ and root_); the facade roots them in its wrapper graph.
    pub fn TracedNodes(&self) -> [u64; 2] {
        [self.base.Root(), self.current.get()]
    }
}

/// Document::createTreeWalker (document.cc): a new TreeWalker whose
/// currentNode is root. Called by the facade's host member, which owns the
/// wrapper store.
pub fn CreateTreeWalker(
    store: &dyn DOMWrapperStore,
    document: &Document,
    root: HostObjectRef,
    what_to_show: u32,
    filter: Option<JavaScriptFunction>,
) -> IDLResult<HostObjectRef> {
    RootIndex(document, root)?;
    let walker = Rc::new(TreeWalkerOwner {
        base: NodeIteratorBase::new(root.id, what_to_show, filter),
        current: Cell::new(root.id),
    });
    let wrapper = store.Wrap("TreeWalker", walker.clone());
    store.TraceNodes(wrapper.id, &walker.TracedNodes());
    Ok(wrapper)
}

/// One generated TreeWalker member on wrapper `receiver`.
pub struct TreeWalkerBinding<'a> {
    pub owner: &'a RefCell<DOM>,
    pub walker: Rc<TreeWalkerOwner>,
    pub filter: &'a mut dyn NodeFilterHost,
}

/// A tree step of node `node`, read under a short Document borrow.
fn Step(owner: &RefCell<DOM>, node: u64, step: impl FnOnce(&Document, usize) -> Option<usize>) -> Option<u64> {
    let owner = owner.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(node)?;
    step(document, index).map(|next| document.Node(next).Id())
}

fn ParentNode(owner: &RefCell<DOM>, node: u64) -> Option<u64> {
    Step(owner, node, |document, index| document.Node(index).Parent())
}

fn FirstChild(owner: &RefCell<DOM>, node: u64) -> Option<u64> {
    Step(owner, node, |document, index| document.Node(index).Children().first().copied())
}

fn LastChild(owner: &RefCell<DOM>, node: u64) -> Option<u64> {
    Step(owner, node, |document, index| document.Node(index).Children().last().copied())
}

fn NextSibling(owner: &RefCell<DOM>, node: u64) -> Option<u64> {
    Step(owner, node, |document, index| document.Node(index).NextSibling())
}

fn PreviousSibling(owner: &RefCell<DOM>, node: u64) -> Option<u64> {
    Step(owner, node, |document, index| document.Node(index).PreviousSibling())
}

impl TreeWalkerBinding<'_> {
    fn Accept(&mut self, node: u64) -> IDLResult<u16> {
        self.walker.base.AcceptNode(self.owner, self.filter, node)
    }

    fn Root(&self) -> u64 {
        self.walker.base.root
    }

    fn SetCurrent(&self, node: u64) -> Option<HostObjectRef> {
        self.walker.current.set(node);
        Some(HostObjectRef { id: node })
    }

    // cpp: tree_walker.cc:65-95 (firstChild) / 97-127 (lastChild).
    fn FirstOrLastChild(&mut self, last: bool) -> IDLResult<Option<HostObjectRef>> {
        let current = self.walker.current.get();
        let child = |owner: &RefCell<DOM>, node| {
            if last {
                LastChild(owner, node)
            } else {
                FirstChild(owner, node)
            }
        };
        let sibling = |owner: &RefCell<DOM>, node| {
            if last {
                PreviousSibling(owner, node)
            } else {
                NextSibling(owner, node)
            }
        };
        let mut node = child(self.owner, current);
        while let Some(mut n) = node {
            match self.Accept(n)? {
                FILTER_ACCEPT => return Ok(self.SetCurrent(n)),
                FILTER_SKIP => {
                    if let Some(c) = child(self.owner, n) {
                        node = Some(c);
                        continue;
                    }
                }
                _ => {}
            }
            loop {
                if let Some(s) = sibling(self.owner, n) {
                    node = Some(s);
                    break;
                }
                let parent = ParentNode(self.owner, n);
                match parent {
                    None => return Ok(None),
                    Some(p) if p == self.Root() || p == self.walker.current.get() => return Ok(None),
                    Some(p) => n = p,
                }
            }
        }
        Ok(None)
    }

    // cpp: tree_walker.cc:129-176 TraverseSiblings<Strategy>.
    fn TraverseSiblings(&mut self, next: bool) -> IDLResult<Option<HostObjectRef>> {
        let sibling_of = |owner: &RefCell<DOM>, node| {
            if next {
                NextSibling(owner, node)
            } else {
                PreviousSibling(owner, node)
            }
        };
        let start_of = |owner: &RefCell<DOM>, node| {
            if next {
                FirstChild(owner, node)
            } else {
                LastChild(owner, node)
            }
        };
        // 1-2. node = currentNode; if node is root, return null.
        let mut node = self.walker.current.get();
        if node == self.Root() {
            return Ok(None);
        }
        // 3. While true:
        loop {
            let mut sibling = sibling_of(self.owner, node);
            while let Some(s) = sibling {
                node = s;
                let result = self.Accept(node)?;
                if result == FILTER_ACCEPT {
                    return Ok(self.SetCurrent(node));
                }
                sibling = start_of(self.owner, s);
                if result == FILTER_REJECT || sibling.is_none() {
                    sibling = sibling_of(self.owner, node);
                }
            }
            match ParentNode(self.owner, node) {
                None => return Ok(None),
                Some(parent) if parent == self.Root() => return Ok(None),
                Some(parent) => node = parent,
            }
            if self.Accept(node)? == FILTER_ACCEPT {
                return Ok(None);
            }
        }
    }
}

impl TreeWalkerImpl for TreeWalkerBinding<'_> {
    fn root(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef { id: self.Root() })
    }

    fn whatToShow(&self) -> IDLResult<u32> {
        Ok(self.walker.base.what_to_show)
    }

    fn filter(&self) -> IDLResult<Option<JavaScriptFunction>> {
        Ok(self.walker.base.filter.clone())
    }

    fn currentNode(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.walker.current.get(),
        })
    }

    // cpp: tree_walker.cc:40-43 TreeWalker::setCurrentNode.
    fn setCurrentNode(&mut self, value: HostObjectRef) -> IDLResult<()> {
        self.walker.current.set(value.id);
        Ok(())
    }

    // cpp: tree_walker.cc:50-63 TreeWalker::parentNode.
    fn parentNode(&mut self) -> IDLResult<Option<HostObjectRef>> {
        let mut node = self.walker.current.get();
        while node != self.Root() {
            let Some(parent) = ParentNode(self.owner, node) else {
                return Ok(None);
            };
            node = parent;
            if self.Accept(node)? == FILTER_ACCEPT {
                return Ok(self.SetCurrent(node));
            }
        }
        Ok(None)
    }

    fn firstChild(&mut self) -> IDLResult<Option<HostObjectRef>> {
        self.FirstOrLastChild(false)
    }

    fn lastChild(&mut self) -> IDLResult<Option<HostObjectRef>> {
        self.FirstOrLastChild(true)
    }

    fn previousSibling(&mut self) -> IDLResult<Option<HostObjectRef>> {
        self.TraverseSiblings(false)
    }

    fn nextSibling(&mut self) -> IDLResult<Option<HostObjectRef>> {
        self.TraverseSiblings(true)
    }

    // cpp: tree_walker.cc:186-222 TreeWalker::previousNode.
    fn previousNode(&mut self) -> IDLResult<Option<HostObjectRef>> {
        let mut node = self.walker.current.get();
        while node != self.Root() {
            while let Some(previous) = PreviousSibling(self.owner, node) {
                node = previous;
                let mut result = self.Accept(node)?;
                if result == FILTER_REJECT {
                    continue;
                }
                while let Some(last) = LastChild(self.owner, node) {
                    node = last;
                    result = self.Accept(node)?;
                    if result == FILTER_REJECT {
                        break;
                    }
                }
                if result == FILTER_ACCEPT {
                    return Ok(self.SetCurrent(node));
                }
            }
            if node == self.Root() {
                return Ok(None);
            }
            let Some(parent) = ParentNode(self.owner, node) else {
                return Ok(None);
            };
            node = parent;
            if self.Accept(node)? == FILTER_ACCEPT {
                return Ok(self.SetCurrent(node));
            }
        }
        Ok(None)
    }

    // cpp: tree_walker.cc:224-249 TreeWalker::nextNode.
    fn nextNode(&mut self) -> IDLResult<Option<HostObjectRef>> {
        let root = self.Root();
        let mut node = self.walker.current.get();
        'children: loop {
            while let Some(first) = FirstChild(self.owner, node) {
                node = first;
                let result = self.Accept(node)?;
                if result == FILTER_ACCEPT {
                    return Ok(self.SetCurrent(node));
                }
                if result == FILTER_REJECT {
                    break;
                }
            }
            while let Some(next) = Step(self.owner, node, |document, index| {
                let root = document.FindNodeById(root)?;
                document.NodeTraversalNextSkippingChildren(index, root)
            }) {
                node = next;
                let result = self.Accept(node)?;
                if result == FILTER_ACCEPT {
                    return Ok(self.SetCurrent(node));
                }
                if result == FILTER_SKIP {
                    continue 'children;
                }
            }
            return Ok(None);
        }
    }
}

// ---------------------------------------------------------- NodeIterator

/// NodeIterator (node_iterator.h): NodeIteratorBase plus the DOM-owned
/// reference / candidate pointers.
pub struct NodeIteratorOwner {
    base: NodeIteratorBase,
    iterator: DOMNodeIteratorHandle,
}

impl NodeIteratorOwner {
    /// The node wrappers this iterator keeps alive (NodeIterator::Trace:
    /// root_ and the reference node).
    pub fn TracedNodes(&self, document: &Document) -> Vec<u64> {
        let mut nodes = vec![self.base.Root()];
        nodes.extend(document.NodeIteratorReference(&self.iterator).map(|(node, _)| node));
        nodes
    }
}

/// Document::createNodeIterator (document.cc): a new NodeIterator attached
/// to the document (Document::AttachNodeIterator), its reference pointer
/// before root.
pub fn CreateNodeIterator(
    store: &dyn DOMWrapperStore,
    document: &mut Document,
    root: HostObjectRef,
    what_to_show: u32,
    filter: Option<JavaScriptFunction>,
) -> IDLResult<HostObjectRef> {
    let index = RootIndex(document, root)?;
    let iterator = NodeIteratorOwner {
        base: NodeIteratorBase::new(root.id, what_to_show, filter),
        iterator: document.CreateNodeIterator(index),
    };
    let wrapper = store.Wrap("NodeIterator", Rc::new(iterator));
    // The reference and candidate stay in the root subtree:
    // NodeIterator::NodeWillBeRemoved adjusts both before unlinking
    // (node_iterator.cc:129-132,202-207).
    store.TraceNodes(wrapper.id, &[root.id]);
    Ok(wrapper)
}

/// One generated NodeIterator member on wrapper `receiver`.
pub struct NodeIteratorBinding<'a> {
    pub owner: &'a RefCell<DOM>,
    pub iterator: Rc<NodeIteratorOwner>,
    pub filter: &'a mut dyn NodeFilterHost,
}

impl NodeIteratorBinding<'_> {
    // cpp: node_iterator.cc:77-123 nextNode / previousNode: the candidate
    // walks the flat tree (kFilterReject is kFilterSkip here) and the
    // accepted candidate becomes the reference.
    fn Traverse(&mut self, forward: bool) -> IDLResult<Option<HostObjectRef>> {
        let handle = &self.iterator.iterator;
        self.owner.borrow().GetDocument().NodeIteratorBeginCandidate(handle);
        let mut result = Ok(None);
        loop {
            let candidate = self
                .owner
                .borrow()
                .GetDocument()
                .NodeIteratorMoveCandidate(handle, forward);
            let Some(candidate) = candidate else {
                break;
            };
            match self.iterator.base.AcceptNode(self.owner, self.filter, candidate) {
                Err(error) => {
                    result = Err(error);
                    break;
                }
                Ok(FILTER_ACCEPT) => {
                    self.owner
                        .borrow()
                        .GetDocument()
                        .NodeIteratorFinishCandidate(handle, true);
                    return Ok(Some(HostObjectRef { id: candidate }));
                }
                Ok(_) => {}
            }
        }
        self.owner
            .borrow()
            .GetDocument()
            .NodeIteratorFinishCandidate(handle, false);
        result
    }

    fn Reference(&self) -> IDLResult<(u64, bool)> {
        self.owner
            .borrow()
            .GetDocument()
            .NodeIteratorReference(&self.iterator.iterator)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
}

impl NodeIteratorImpl for NodeIteratorBinding<'_> {
    fn root(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.iterator.base.root,
        })
    }

    fn referenceNode(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Reference()?.0,
        })
    }

    fn pointerBeforeReferenceNode(&self) -> IDLResult<bool> {
        Ok(self.Reference()?.1)
    }

    fn whatToShow(&self) -> IDLResult<u32> {
        Ok(self.iterator.base.what_to_show)
    }

    fn filter(&self) -> IDLResult<Option<JavaScriptFunction>> {
        Ok(self.iterator.base.filter.clone())
    }

    fn nextNode(&mut self) -> IDLResult<Option<HostObjectRef>> {
        self.Traverse(true)
    }

    fn previousNode(&mut self) -> IDLResult<Option<HostObjectRef>> {
        self.Traverse(false)
    }

    // cpp: node_iterator.cc:125-127: a no-op per the DOM specification.
    fn detach(&mut self) -> IDLResult<()> {
        Ok(())
    }
}

/// Whether `interface` is TreeWalker or NodeIterator.
pub fn IsTraversal(interface: &str) -> bool {
    matches!(interface, "TreeWalker" | "NodeIterator")
}

/// Dispatch one generated TreeWalker / NodeIterator member on wrapper
/// `receiver`. The facade calls it with no Document borrow held (the
/// filter may run script) and lends the filter host of the current script
/// invocation. `None` when the interface binds no such member.
#[allow(clippy::too_many_arguments)]
pub fn DispatchTraversal(
    owner: &RefCell<DOM>,
    store: &dyn DOMWrapperStore,
    filter: &mut dyn NodeFilterHost,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "TreeWalker" => {
            let walker = match NativeOf::<TreeWalkerOwner>(store, receiver) {
                Ok(walker) => walker,
                Err(error) => return Some(error.IntoHostResult()),
            };
            let mut binding = TreeWalkerBinding {
                owner,
                walker,
                filter,
            };
            // TreeWalker::Trace (tree_walker.cc:251-255) retains current_
            // even after it leaves root_. Update the edge when it moves.
            let previous = binding.walker.current.get();
            let result = DispatchTreeWalker(&mut binding, operation, member, arguments);
            if binding.walker.current.get() != previous {
                store.TraceNodes(receiver, &binding.walker.TracedNodes());
            }
            result
        }
        "NodeIterator" => {
            let iterator = match NativeOf::<NodeIteratorOwner>(store, receiver) {
                Ok(iterator) => iterator,
                Err(error) => return Some(error.IntoHostResult()),
            };
            let mut binding = NodeIteratorBinding {
                owner,
                iterator,
                filter,
            };
            DispatchNodeIterator(&mut binding, operation, member, arguments)
        }
        _ => None,
    }
}
