// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! ContainerNode removal transactions across the shared canonical arena borrow.
//! Source: container_node.cc:995-1032,1105-1155,1408-1423. Source class
//! callbacks finish synchronously before the unlink commit, with no DOM borrow
//! across native event-target/task/platform entry. Page does no tree traversal.
use crate::{
    dom_mutation::{
        DOMMutation, DOMMutationError, DOMMutationType, DOMNodeInsertion, DOMNodeOrString,
        ValidateDOMMutation,
    },
    node_removal_observer::MutationFocusTurn,
    persistent_document::{DOMNodeType, PersistentDocument},
    DOM,
};
use std::{cell::RefCell, rc::Rc};

/// Same source algorithms support an exclusively borrowed parser arena and
/// the script-visible shared arena; only the primitive borrow boundary differs.
pub(crate) trait TreeMutation {
    fn Read<R>(&self, read: impl FnOnce(&PersistentDocument) -> R) -> R;
    fn Write<R>(&mut self, write: impl FnOnce(&mut PersistentDocument) -> R) -> R;
    /// Document::RemoveFocusedElementOfSubtree, with no document borrow held.
    fn RemoveFocusedElementOfSubtree(&mut self, node: usize, among_children_only: bool);
    /// ContainerNode::RemoveChild (container_node.cc:968-1032): the focus
    /// step, then the parent re-check, then the removal. False when blur or
    /// focusout listeners moved `node` out of its parent (the source's
    /// NotFoundError, container_node.cc:984-993); nothing was removed then.
    fn RemoveNode(&mut self, node: usize) -> bool {
        let Some(parent) = self.Read(|d| d.Node(node).Parent()) else {
            return true;
        };
        self.RemoveFocusedElementOfSubtree(node, false);
        if self.Read(|d| d.Node(node).Parent()) != Some(parent) {
            return false;
        }
        self.DetachChild(node);
        true
    }
    /// The removal of one child after its focus step: RemoveChild from
    /// WillRemoveChild on, and each child of RemoveChildren, whose focus step
    /// ran once for the container (container_node.cc:1105-1125).
    fn DetachChild(&mut self, node: usize);
}
impl TreeMutation for PersistentDocument {
    fn Read<R>(&self, read: impl FnOnce(&PersistentDocument) -> R) -> R {
        read(self)
    }
    fn Write<R>(&mut self, write: impl FnOnce(&mut PersistentDocument) -> R) -> R {
        write(self)
    }
    // An exclusively borrowed arena (the parser's) has no frame whose focus
    // listeners could run during the borrow.
    fn RemoveFocusedElementOfSubtree(&mut self, _node: usize, _among_children_only: bool) {}
    fn DetachChild(&mut self, node: usize) {
        self.Remove(node);
    }
}
/// The script-visible shared arena, with the turn that applies the mutation
/// (`MutationFocusTurn`) when its caller has one.
pub(crate) struct SharedTree<'a, 't>(
    pub &'a Rc<RefCell<DOM>>,
    pub Option<&'t mut (dyn MutationFocusTurn + 't)>,
);
impl TreeMutation for SharedTree<'_, '_> {
    fn Read<R>(&self, read: impl FnOnce(&PersistentDocument) -> R) -> R {
        read(self.0.borrow().GetDocument())
    }
    fn Write<R>(&mut self, write: impl FnOnce(&mut PersistentDocument) -> R) -> R {
        write(self.0.borrow_mut().GetDocumentMut())
    }
    // Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822) belongs
    // to the frame's focus owner; the document hands it the node with no
    // borrow held, so blur/focusout listeners can reenter the tree. Only a
    // Document observed by a frame has a focus owner. The step runs in the
    // caller's turn when the mutation carries one (blur and focusout reach
    // the turn's JavaScript listeners, nested in removeChild() as in Blink);
    // otherwise the frame's observer runs it outside any script turn.
    fn RemoveFocusedElementOfSubtree(&mut self, node: usize, among_children_only: bool) {
        let (observer, id) = self.Read(|d| (d.NodeRemovalObserver(), d.Node(node).Id()));
        let Some(observer) = observer else {
            return;
        };
        match self.1.as_deref_mut() {
            Some(turn) => turn.RemoveFocusedElementOfSubtree(id, among_children_only),
            None => observer.RemoveFocusedElementOfSubtree(id, among_children_only),
        }
    }
    fn DetachChild(&mut self, node: usize) {
        let preparation = self.Read(|d| {
            let parent = d.Node(node).Parent()?;
            Some((
                d.RootHandle(),
                parent,
                d.RemovalDescendants(node),
                d.AttributeLifecycle().clone(),
                d.TrackChildRemoval(node),
            ))
        });
        let Some((document, parent, descendants, lifecycle, _removal)) = preparation else {
            return;
        };
        // This is the removal walk's existing source identity list, also used
        // by the commit. It is not another tree model or a document-wide scan.
        for &element in &descendants {
            let id = self.Read(|d| {
                assert_eq!(
                    d.RootHandle(),
                    document,
                    "removal keeps the same document arena"
                );
                d.Node(element).Id()
            });
            lifecycle.WillRemove(id);
        }
        self.Write(|d| {
            assert_eq!(
                d.RootHandle(),
                document,
                "removal keeps the same document arena"
            );
            d.RemoveWithDescendants(node, parent, descendants);
        });
    }
}

/// The canonical mutation entry used by DocumentEngine. Fragment parsing only
/// allocates the fragment; replacement/removal uses this same transaction.
/// `turn` is the caller's script turn, lent for this one mutation
/// (`MutationFocusTurn`) and never retained.
pub fn ApplyMutation(
    owner: &Rc<RefCell<DOM>>,
    mutation: &DOMMutation,
    parse_fragment: impl FnOnce(
        &mut PersistentDocument,
        &DOMMutation,
    ) -> Result<crate::Node, DOMMutationError>,
    turn: Option<&mut dyn MutationFocusTurn>,
) -> Result<(), DOMMutationError> {
    ApplyToTree(&mut SharedTree(owner, turn), mutation, parse_fragment)
}

/// A standalone host already has exclusive access to its arena. It uses
/// the same validation, parser dispatch and replace steps as a Window.
pub(crate) fn ApplyToTree(
    tree: &mut impl TreeMutation,
    mutation: &DOMMutation,
    parse_fragment: impl FnOnce(
        &mut PersistentDocument,
        &DOMMutation,
    ) -> Result<crate::Node, DOMMutationError>,
) -> Result<(), DOMMutationError> {
    tree.Read(|d| ValidateDOMMutation(d, mutation, true))?;
    let target = tree.Read(|d| {
        d.FindNodeById(mutation.target_node_id)
            .expect("validated target")
    });
    // Keep the parser's handle until the DOM transaction resolves it. No
    // removal, focus callback or insertion runs on an invalid result.
    let parse = |document: &mut PersistentDocument, request: &DOMMutation| {
        let parsed = parse_fragment(document, request)?;
        request.ParsedNodeIndex(document, parsed)
    };
    match mutation.mutation_type {
        DOMMutationType::kSetPopoverOpen => {
            let lifecycle = tree.Read(|d| d.AttributeLifecycle().clone());
            lifecycle.SetPopoverOpen(
                mutation.target_node_id,
                mutation.bool_value,
                (mutation.source_node_id != 0).then_some(mutation.source_node_id),
            )?;
        }
        DOMMutationType::kSetDialogModal => {
            let lifecycle = tree.Read(|d| d.AttributeLifecycle().clone());
            lifecycle.SetDialogModal(
                mutation.target_node_id,
                mutation.bool_value,
                mutation.utf16_value.as_deref(),
            )?;
        }
        DOMMutationType::kRemoveChild => {
            let child = tree.Read(|d| d.FindNodeById(mutation.child_node_id).unwrap());
            if !tree.RemoveNode(child) {
                return Err(MovedByFocusListener());
            }
        }
        // Document::adoptNode (document.cc:1819-1837): the parent's
        // RemoveChild (its focus step may run blur / focusout listeners; a
        // node they moved is the RemoveChild's NotFoundError), then
        // AdoptIfNeeded into the receiving Document.
        // A node of another Document arena: its own Document already ran
        // the RemoveChild; AdoptIfNeeded moves it here
        // (PersistentDocument::AdoptNodeFromDocument).
        DOMMutationType::kAdoptNode if mutation.import_source.is_some() => {
            let source = mutation.import_source.as_ref().expect("cross-arena adoption");
            tree.Write(|d| {
                let original = source.0.borrow();
                let original = original.GetDocument();
                let node = original
                    .FindNodeById(mutation.source_node_id)
                    .expect("validated adopted node must exist");
                d.AdoptNodeFromDocument(original, node, target);
            });
        }
        DOMMutationType::kAdoptNode => {
            let source = tree.Read(|d| d.FindNodeById(mutation.child_node_id).unwrap());
            if !tree.RemoveNode(source) {
                return Err(MovedByFocusListener());
            }
            tree.Write(|d| d.AdoptNode(source, target));
        }
        DOMMutationType::kAppendChild | DOMMutationType::kInsertBefore => {
            let (children, before) = tree.Read(|d| {
                let child = d.FindNodeById(mutation.child_node_id).unwrap();
                (
                    if d.Node(child).Type() == DOMNodeType::kDocumentFragment {
                        d.Node(child).Children().to_vec()
                    } else {
                        vec![child]
                    },
                    d.FindNodeById(mutation.before_node_id),
                )
            });
            for child in children {
                if Some(child) == before {
                    continue;
                }
                // CollectChildrenAndRemoveFromOldParent (container_node.cc:
                // 168-184): node.remove() is the old parent's RemoveChild.
                if !tree.RemoveNode(child) {
                    return Err(MovedByFocusListener());
                }
                tree.Write(|d| {
                    if let Some(before) = before {
                        d.InsertBefore(target, child, before);
                    } else {
                        d.AppendChild(target, child);
                    }
                });
            }
        }
        DOMMutationType::kSetTextContent => {
            if let Some(units) = &mutation.utf16_value {
                SetTextContent(tree, target, units);
            } else {
                let units = mutation.value.encode_utf16().collect::<Vec<_>>();
                SetTextContent(tree, target, &units);
            }
        }
        DOMMutationType::kSetInnerHTML => {
            // Element::SetInnerHTMLInternal (element.cc:9654-9690) chooses
            // the template's content after parsing, never a parser-supplied target.
            let fragment = tree.Write(|d| parse(d, mutation))?;
            let target = tree.Read(|d| d.TemplateContents(target).unwrap_or(target));
            // ReplaceChildrenWithFragment → ContainerNode::RemoveChildren
            // (container_node.cc:1105-1125): one focus step, children only.
            tree.RemoveFocusedElementOfSubtree(target, true);
            loop {
                let child = tree.Read(|d| d.Node(target).Children().last().copied());
                let Some(child) = child else {
                    break;
                };
                tree.DetachChild(child);
            }
            // The parser fragment is disconnected. Its ordinary source
            // insertion performs no connected removal lifecycle.
            tree.Write(|d| d.TakeAllChildren(fragment, target));
        }
        DOMMutationType::kReplaceChild => ReplaceChild(tree, target, mutation)?,
        DOMMutationType::kInsertNodes => InsertNodes(tree, target, mutation)?,
        DOMMutationType::kNormalize => Normalize(tree, target)?,
        DOMMutationType::kSetOuterHTML => {
            // Element::setOuterHTML (element.cc): parse with the parent as
            // context, then ReplaceChild(fragment, this).
            let Some(parent) = tree.Read(|d| d.Node(target).Parent()) else {
                return Ok(());
            };
            let request = DOMMutation {
                mutation_type: DOMMutationType::kSetInnerHTML,
                target_node_id: tree.Read(|d| d.Node(parent).Id()),
                value: mutation.value.clone(),
                utf16_value: mutation.utf16_value.clone(),
                ..Default::default()
            };
            let fragment = tree.Write(|d| parse(d, &request))?;
            let nodes = tree.Read(|d| d.Node(fragment).Children().to_vec());
            // The parser fragment is disconnected: moving its children out
            // runs no connected removal lifecycle.
            tree.Write(|d| {
                for node in nodes {
                    d.Remove(node);
                    d.InsertBefore(parent, node, target);
                }
            });
            if !tree.RemoveNode(target) {
                return Err(MovedByFocusListener());
            }
        }
        DOMMutationType::kInsertAdjacentHTML => {
            // Element::InsertAdjacentHTMLInternal (element.cc:10016-10066):
            // ParseHTMLFragment with the context element, then
            // Element::InsertAdjacent (element.cc:9817-9853) inserts the
            // fragment before this (beforebegin), before the first child
            // (afterbegin), at the end (beforeend) or before the next
            // sibling (afterend).
            let request = DOMMutation {
                mutation_type: DOMMutationType::kSetInnerHTML,
                target_node_id: mutation.source_node_id,
                value: mutation.value.clone(),
                utf16_value: mutation.utf16_value.clone(),
                ..Default::default()
            };
            let fragment = tree.Write(|d| parse(d, &request))?;
            let placement = tree.Read(|d| {
                let node = d.Node(target);
                match mutation.insertion {
                    DOMNodeInsertion::Before => node.Parent().map(|parent| (parent, Some(target))),
                    DOMNodeInsertion::After => node.Parent().map(|parent| {
                        let children = d.Node(parent).Children();
                        let next = children
                            .iter()
                            .position(|&child| child == target)
                            .and_then(|index| children.get(index + 1).copied());
                        (parent, next)
                    }),
                    DOMNodeInsertion::Prepend => Some((target, node.Children().first().copied())),
                    _ => Some((target, None)),
                }
            });
            let Some((container, before)) = placement else {
                return Ok(());
            };
            let nodes = tree.Read(|d| d.Node(fragment).Children().to_vec());
            // The parser fragment is disconnected: moving its children out
            // runs no connected removal lifecycle.
            tree.Write(|d| {
                for node in nodes {
                    d.Remove(node);
                    match before {
                        Some(before) => {
                            d.InsertBefore(container, node, before);
                        }
                        None => {
                            d.AppendChild(container, node);
                        }
                    }
                }
            });
        }
        DOMMutationType::kDeleteRangeContents => {
            crate::range::DeleteContents(tree, mutation.range.as_ref().unwrap())?;
        }
        // DOMParser::ParseFromStringWithoutTrustedTypes (dom_parser.cc:34-61):
        // the lent parser service creates the Document and builds its tree
        // (Document::SetContent); the new Document is detached, so nothing
        // else happens to the tree.
        DOMMutationType::kParseFromString => {
            tree.Write(|d| parse(d, mutation))?;
        }
        DOMMutationType::kInsertRangeNode => {
            crate::range::InsertNode(
                tree,
                mutation.range.as_ref().unwrap(),
                mutation.child_node_id,
            )?;
        }
        _ => tree.Write(|d| {
            crate::dom_mutation::TryApplyDOMMutations(d, std::slice::from_ref(mutation))
        })?,
    }
    Ok(())
}
/// ContainerNode::ReplaceChild (container_node.cc, DOM "replace a child"):
/// the reference child is the old child's next sibling (skipping the new
/// node), the old child is removed, then the new node (or a fragment's
/// children) is inserted before the reference.
pub(crate) fn ReplaceChild<T: TreeMutation>(
    tree: &mut T,
    target: usize,
    mutation: &DOMMutation,
) -> Result<(), DOMMutationError> {
    let (node, old) = tree.Read(|d| {
        (
            d.FindNodeById(mutation.child_node_id).unwrap(),
            d.FindNodeById(mutation.before_node_id).unwrap(),
        )
    });
    if node == old {
        return Ok(());
    }
    let sibling = |d: &PersistentDocument, n: usize| {
        let parent = d.Node(n).Parent()?;
        let children = d.Node(parent).Children();
        let index = children.iter().position(|&c| c == n)?;
        children.get(index + 1).copied()
    };
    let mut reference = tree.Read(|d| sibling(d, old));
    if reference == Some(node) {
        reference = tree.Read(|d| sibling(d, node));
    }
    let nodes = tree.Read(|d| {
        if d.Node(node).Type() == DOMNodeType::kDocumentFragment {
            d.Node(node).Children().to_vec()
        } else {
            vec![node]
        }
    });
    if !tree.RemoveNode(old) {
        return Err(MovedByFocusListener());
    }
    for child in nodes {
        if !tree.RemoveNode(child) {
            return Err(MovedByFocusListener());
        }
        tree.Write(|d| match reference.filter(|&r| d.Node(r).Parent() == Some(target)) {
            Some(reference) => d.InsertBefore(target, child, reference),
            None => d.AppendChild(target, child),
        });
    }
    Ok(())
}

fn HierarchyRequestError(message: &'static str) -> DOMMutationError {
    crate::error::DOMException {
        kind: crate::error::DOMExceptionKind::HierarchyRequestError,
        message,
    }
}

/// Insert `node` (a DocumentFragment's children, or the node itself) into
/// `parent` before `reference` (append when `None`): the insertion steps of
/// ContainerNode::InsertBefore / AppendChild (container_node.cc), each
/// child removed from its old parent first (CollectChildrenAndRemoveFromOldParent).
fn InsertChildBefore<T: TreeMutation>(
    tree: &mut T,
    parent: usize,
    node: usize,
    reference: Option<usize>,
) -> Result<(), DOMMutationError> {
    let children = tree.Read(|d| {
        if d.Node(node).Type() == DOMNodeType::kDocumentFragment {
            d.Node(node).Children().to_vec()
        } else {
            vec![node]
        }
    });
    for child in children {
        if Some(child) == reference {
            continue;
        }
        if !tree.RemoveNode(child) {
            return Err(MovedByFocusListener());
        }
        tree.Write(|d| match reference.filter(|&r| d.Node(r).Parent() == Some(parent)) {
            Some(reference) => d.InsertBefore(parent, child, reference),
            None => d.AppendChild(parent, child),
        });
    }
    Ok(())
}

/// ContainerNode::EnsurePreInsertionValidity (container_node.cc), the
/// checks the parent can make: it holds children, `node` is not a
/// host-including inclusive ancestor of it, and no Document is inserted.
fn EnsurePreInsertionValidity<T: TreeMutation>(
    tree: &T,
    parent: usize,
    node: usize,
) -> Result<(), DOMMutationError> {
    tree.Read(|d| {
        if !matches!(
            d.Node(parent).Type(),
            DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
        ) {
            return Err(HierarchyRequestError(
                "This node type does not support this method.",
            ));
        }
        if d.IsShadowIncludingInclusiveAncestor(node, parent) {
            return Err(HierarchyRequestError("The new child element contains the parent."));
        }
        if d.Node(node).Type() == DOMNodeType::kDocument {
            return Err(HierarchyRequestError(
                "Nodes of type '#document' may not be inserted inside nodes of this type.",
            ));
        }
        Ok(())
    })
}

/// Node::ConvertNodeUnionsIntoNode (node.cc): one argument is the node
/// itself, or a new Text node of `document`; several become a new
/// DocumentFragment of `document` the nodes are appended to (moved out of
/// their old parents) in order.
fn ConvertNodesIntoNode<T: TreeMutation>(
    tree: &mut T,
    document: usize,
    items: &[DOMNodeOrString],
) -> Result<usize, DOMMutationError> {
    let convert = |tree: &mut T, item: &DOMNodeOrString| match item {
        DOMNodeOrString::Node(id) => tree.Read(|d| d.FindNodeById(*id).unwrap()),
        DOMNodeOrString::String(units) => tree.Write(|d| {
            let text = d.CreateTextUTF16(units);
            d.AdoptNode(text, document);
            text
        }),
    };
    if let [item] = items {
        return Ok(convert(tree, item));
    }
    let fragment = tree.Write(|d| {
        let fragment = d.CreateDocumentFragment();
        d.AdoptNode(fragment, document);
        fragment
    });
    for item in items {
        let node = convert(tree, item);
        EnsurePreInsertionValidity(tree, fragment, node)?;
        InsertChildBefore(tree, fragment, node, None)?;
    }
    Ok(fragment)
}

/// The ParentNode prepend / append / replaceChildren and ChildNode
/// before / after / replaceWith methods (node.cc Node::prepend, append,
/// replaceChildren, before, after, replaceWith; container_node.cc
/// ReplaceChildren). The viable siblings are found before the arguments
/// are converted (which moves them), the reference child after.
pub(crate) fn InsertNodes<T: TreeMutation>(
    tree: &mut T,
    target: usize,
    mutation: &DOMMutation,
) -> Result<(), DOMMutationError> {
    let document = tree.Read(|d| d.FindNodeById(mutation.source_node_id).unwrap());
    let (child, arguments) = tree.Read(|d| {
        let arguments: Vec<usize> = mutation
            .nodes
            .iter()
            .filter_map(|item| match item {
                DOMNodeOrString::Node(id) => d.FindNodeById(*id),
                DOMNodeOrString::String(_) => None,
            })
            .collect();
        (d.FindNodeById(mutation.child_node_id), arguments)
    });
    let siblings = |d: &PersistentDocument, node: usize| {
        let parent = d.Node(node).Parent()?;
        let children = d.Node(parent).Children().to_vec();
        let index = children.iter().position(|&c| c == node)?;
        Some((children, index))
    };
    // Node::FindViablePreviousSibling / FindViableNextSibling.
    let viable = tree.Read(|d| {
        let child = child?;
        let (children, index) = siblings(d, child)?;
        match mutation.insertion {
            DOMNodeInsertion::Before => children[..index]
                .iter()
                .rev()
                .copied()
                .find(|c| !arguments.contains(c)),
            DOMNodeInsertion::After | DOMNodeInsertion::ReplaceWith => children[index + 1..]
                .iter()
                .copied()
                .find(|c| !arguments.contains(c)),
            _ => None,
        }
    });
    let node = ConvertNodesIntoNode(tree, document, &mutation.nodes)?;
    let first_child = |d: &PersistentDocument| d.Node(target).Children().first().copied();
    match mutation.insertion {
        DOMNodeInsertion::Append => {
            EnsurePreInsertionValidity(tree, target, node)?;
            InsertChildBefore(tree, target, node, None)
        }
        DOMNodeInsertion::Prepend => {
            EnsurePreInsertionValidity(tree, target, node)?;
            let reference = tree.Read(first_child);
            InsertChildBefore(tree, target, node, reference)
        }
        // ContainerNode::ReplaceChildren: validity, then remove every
        // child (one focus step for the container), then insert.
        DOMNodeInsertion::ReplaceChildren => {
            EnsurePreInsertionValidity(tree, target, node)?;
            tree.RemoveFocusedElementOfSubtree(target, true);
            loop {
                let Some(child) = tree.Read(|d| d.Node(target).Children().last().copied()) else {
                    break;
                };
                tree.DetachChild(child);
            }
            InsertChildBefore(tree, target, node, None)
        }
        DOMNodeInsertion::Before => {
            EnsurePreInsertionValidity(tree, target, node)?;
            let reference = tree.Read(|d| match viable {
                Some(previous) => siblings(d, previous)
                    .and_then(|(children, index)| children.get(index + 1).copied()),
                None => first_child(d),
            });
            InsertChildBefore(tree, target, node, reference)
        }
        DOMNodeInsertion::After => {
            EnsurePreInsertionValidity(tree, target, node)?;
            InsertChildBefore(tree, target, node, viable)
        }
        // Node::replaceWith: ReplaceChild when this is still the
        // parent's child, else InsertBefore the viable next sibling.
        DOMNodeInsertion::ReplaceWith => {
            EnsurePreInsertionValidity(tree, target, node)?;
            let child = child.expect("validated ChildNode receiver");
            if tree.Read(|d| d.Node(child).Parent()) == Some(target) {
                let replace = DOMMutation {
                    mutation_type: DOMMutationType::kReplaceChild,
                    target_node_id: mutation.target_node_id,
                    child_node_id: tree.Read(|d| d.Node(node).Id()),
                    before_node_id: mutation.child_node_id,
                    ..Default::default()
                };
                ReplaceChild(tree, target, &replace)
            } else {
                InsertChildBefore(tree, target, node, viable)
            }
        }
    }
}

/// Node::normalize (node.cc) with Text::MergeNextSiblingNodesIfPossible
/// (text.cc): from the first post-order node of the subtree, an empty Text
/// node is removed and a non-empty one absorbs the data of the Text
/// siblings after it (appendData, then the sibling's removal).
pub(crate) fn Normalize<T: TreeMutation>(tree: &mut T, root: usize) -> Result<(), DOMMutationError> {
    // NodeTraversal::NextPostOrder within `root`.
    let next_post_order = |d: &PersistentDocument, node: usize| -> Option<usize> {
        if node == root {
            return None;
        }
        let parent = d.Node(node).Parent()?;
        let children = d.Node(parent).Children();
        let index = children.iter().position(|&c| c == node)?;
        match children.get(index + 1) {
            Some(&sibling) => {
                let mut current = sibling;
                while let Some(&first) = d.Node(current).Children().first() {
                    current = first;
                }
                Some(current)
            }
            None => Some(parent),
        }
    };
    let mut node = tree.Read(|d| {
        let mut current = root;
        while let Some(&first) = d.Node(current).Children().first() {
            current = first;
        }
        current
    });
    loop {
        if node == root {
            return Ok(());
        }
        let is_text = |d: &PersistentDocument, n: usize| d.Node(n).Type() == DOMNodeType::kText;
        if !tree.Read(|d| is_text(d, node)) {
            match tree.Read(|d| next_post_order(d, node)) {
                Some(next) => node = next,
                None => return Ok(()),
            }
            continue;
        }
        let length = |d: &PersistentDocument, n: usize| {
            let units = d.CharacterDataUTF16Slice(n);
            if units.is_empty() {
                d.Node(n).Data().encode_utf16().count()
            } else {
                units.len()
            }
        };
        if tree.Read(|d| length(d, node)) == 0 {
            let next = tree.Read(|d| next_post_order(d, node));
            if !tree.RemoveNode(node) {
                return Err(MovedByFocusListener());
            }
            match next {
                Some(next) => node = next,
                None => return Ok(()),
            }
            continue;
        }
        loop {
            let next = tree.Read(|d| {
                let (children, index) = {
                    let parent = d.Node(node).Parent()?;
                    let children = d.Node(parent).Children();
                    (children, children.iter().position(|&c| c == node)?)
                };
                children.get(index + 1).copied().filter(|&n| is_text(d, n))
            });
            let Some(next) = next else {
                break;
            };
            let data = tree.Read(|d| {
                let units = d.CharacterDataUTF16(next);
                if units.is_empty() {
                    d.Node(next).Data().encode_utf16().collect::<Vec<_>>()
                } else {
                    units.to_vec()
                }
            });
            if !data.is_empty() {
                tree.Write(|d| {
                    let offset = length(d, node);
                    d.ReplaceDataUTF16(node, offset, 0, &data)?;
                    // Document::DidMergeTextNodes(*this, *next_text, offset)
                    // before next_text->remove() (text.cc).
                    d.NotifyMergeTextNodes(node, next, offset);
                    Ok::<(), crate::range::DOMRangeError>(())
                })?;
            }
            if !tree.RemoveNode(next) {
                return Err(MovedByFocusListener());
            }
        }
        match tree.Read(|d| next_post_order(d, node)) {
            Some(next) => node = next,
            None => return Ok(()),
        }
    }
}

/// ContainerNode::RemoveChild's NotFoundError after the focus step
/// (container_node.cc:984-993).
fn MovedByFocusListener() -> DOMMutationError {
    crate::error::DOMException {
        kind: crate::error::DOMExceptionKind::NotFoundError,
        message: "The node to be removed is no longer a child of this node. Perhaps it was \
                  moved in a 'blur' event handler?",
    }
}

/// Node::setTextContent (node.cc:2427-2459). Both native and shared
/// mutations must decide whether to replace before detaching any child.
pub(crate) fn SetTextContent(tree: &mut impl TreeMutation, target: usize, units: &[u16]) {
    match tree.Read(|d| d.Node(target).Type()) {
        DOMNodeType::kText | DOMNodeType::kComment | DOMNodeType::kProcessingInstruction => {
            tree.Write(|d| {
                let len = d.CharacterDataUTF16Slice(target).len();
                d.ReplaceDataUTF16(target, 0, len, units)
                    .expect("character data owner");
            });
            return;
        }
        DOMNodeType::kElement | DOMNodeType::kDocumentFragment => {}
        _ => panic!("text content requires a character or container node"),
    }
    if !units.is_empty() && tree.Read(|d| {
        let &[child] = d.Node(target).Children() else {
            return false;
        };
        !d.HasMutationObservers()
            && d.Node(child).Type() == DOMNodeType::kText
            && d.CharacterDataUTF16Slice(child) == units
    }) {
        return;
    }

    // ContainerNode::RemoveChildren (container_node.cc:1105-1125).
    // The focus step can re-enter script and change the children.
    tree.RemoveFocusedElementOfSubtree(target, true);
    let removed = tree.Read(|d| d.Node(target).Children().to_vec());
    if removed.is_empty() && units.is_empty() {
        return;
    }
    // One ChildListMutationScope covers both removal and insertion.
    let scope = tree.Read(|d| {
        d.HasMutationObserversOfType(crate::mutation_observers::MutationType::ChildList)
            .then(|| d.SuppressCapturedChildListMutations(target))
    });
    for &child in &removed {
        tree.DetachChild(child);
    }
    tree.Write(|d| {
        let added = (!units.is_empty()).then(|| d.AllocateTextUTF16(units, true));
        if let Some(child) = added {
            d.AppendChild(target, child);
        }
        if let Some(scope) = scope {
            drop(scope);
            d.CaptureChildListMutation(target, added.as_slice(), &removed, None, None);
        }
    });
}

#[cfg(test)]
mod text_content_tests {
    use super::*;
    use crate::persistent_document::DOMNamespace;

    #[test]
    fn collected_text_reuses_storage_but_never_identity() {
        let mut owner = DOM::new().WithoutEditingMutationQueue();
        let d = owner.GetDocumentMut();
        let stream = d.SubscribeNodeReferences();
        let parent = d.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        d.AppendChild(d.Root(), parent);
        d.SetTextContent(parent, "old".into());
        let slot = d.Node(parent).Children()[0];
        let old = d.NodeHandle(slot);
        stream.TakeChanges();
        assert!(!d.ReleaseTextContentChild(&stream, old.Id()));
        d.SetTextContent(parent, "new".into());
        stream.TakeChanges();
        assert_eq!(d.Node(slot).Data(), "old");
        let other = d.SubscribeNodeReferences();
        assert!(!d.ReleaseTextContentChild(&stream, old.Id()));
        drop(other);
        assert!(d.ReleaseTextContentChild(&stream, old.Id()));
        assert_eq!(old.Index(d), None);
        assert!(!d.StyleState().editing_input_nodes.contains(&old.Id()));

        let capacity = d.NodeCount();
        d.SetTextContent(parent, "third".into());
        assert_eq!(d.NodeCount(), capacity);
        assert_eq!(d.Node(parent).Children(), &[slot]);
        let current = d.NodeHandle(slot);
        assert_ne!(old, current);
        assert_eq!(current.Index(d), Some(slot));
        assert_eq!(old.Index(d), None);
        assert!(!d.ReleaseTextContentChild(&stream, old.Id()));

        // A subsequent ordinary allocation is displaced too. It must not
        // alias either the original or the recycled Text.
        let next = d.NextNodeId();
        let element = d.CreateElementDefault(DOMNamespace::kHTML, "span".into());
        assert_eq!(d.FindNodeById(next), Some(element));
        assert_eq!(d.FindNodeById(current.Id()), Some(slot));
        assert_eq!(d.FindNodeById(old.Id()), None);
    }

    #[test]
    fn text_content_compares_code_units_and_removes_empty_text() {
        let mut owner = DOM::new();
        let d = owner.GetDocumentMut();
        let parent = d.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        d.SetTextContentUTF16(parent, &[0xd800]);
        let first = d.Node(parent).Children()[0];
        d.SetTextContentUTF16(parent, &[0xd800]);
        assert_eq!(d.Node(parent).Children(), &[first]);
        d.SetTextContentUTF16(parent, &[0xd801]);
        let second = d.Node(parent).Children()[0];
        assert_ne!(first, second);
        assert_eq!(d.CharacterDataUTF16Slice(first), &[0xd800]);
        assert_eq!(d.CharacterDataUTF16Slice(second), &[0xd801]);
        d.SetTextContentUTF16(second, &[]);
        assert_eq!(d.Node(parent).Children(), &[second]);
        d.SetTextContent(parent, String::new());
        assert!(d.Node(parent).Children().is_empty());
    }
}
