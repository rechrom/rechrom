// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! The same Range::ProcessContents algorithms, parameterized only by the
//! canonical arena's primitive borrow/removal transaction.
//! Source: range.cc:529-823,858-1022.
use super::*;
use crate::tree_mutation::TreeMutation;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Delete,
    Extract,
    Clone,
}

// Range::ProcessNodes. Extract moves the original nodes, retaining their
// script wrappers, listeners and custom element state.
fn ProcessNodes<T: TreeMutation>(
    tree: &mut T,
    action: Action,
    parent: usize,
    nodes: Vec<usize>,
    destination: Option<usize>,
    forward: bool,
) {
    for node in nodes {
        if action != Action::Clone
            && (!tree.Read(|d| d.Node(node).Parent() == Some(parent)) || !tree.RemoveNode(node))
        {
            continue;
        }
        if let Some(target) = destination {
            tree.Write(|d| {
                let child = if action == Action::Clone {
                    d.CloneNode(node, true)
                } else {
                    node
                };
                if !forward {
                    if let Some(&first) = d.Node(target).Children().first() {
                        d.InsertBefore(target, child, first);
                        return;
                    }
                }
                d.AppendChild(target, child);
            });
        }
    }
}

fn ProcessContentsBetweenOffsets<T: TreeMutation>(
    tree: &mut T,
    action: Action,
    fragment: Option<usize>,
    node: usize,
    start: usize,
    end: usize,
) -> Result<Option<usize>, DOMRangeError> {
    if tree.Read(|d| d.RangeIsCharacterData(node)) {
        return tree.Write(|d| {
            let end = end.min(d.RangeContentsLength(node));
            let result = if action == Action::Delete {
                None
            } else {
                let clone = d.RangeCloneCharacterData(node, start, end);
                if let Some(target) = fragment {
                    d.AppendChild(target, clone);
                }
                fragment.or(Some(clone))
            };
            if action != Action::Clone {
                d.ReplaceData(node, start, end - start, "")?;
            }
            Ok(result)
        });
    }
    let target = fragment
        .or_else(|| (action != Action::Delete).then(|| tree.Write(|d| d.CloneNode(node, false))));
    let children = tree.Read(|d| d.Node(node).Children()[start..end].to_vec());
    ProcessNodes(tree, action, node, children, target, true);
    Ok(target)
}

fn ProcessAncestorsAndTheirSiblings<T: TreeMutation>(
    tree: &mut T,
    action: Action,
    container: usize,
    common: usize,
    forward: bool,
    mut contents: Option<usize>,
) -> Option<usize> {
    let ancestors = tree.Read(|d| {
        let mut ancestors = Vec::new();
        let mut current = d.Node(container).Parent();
        while let Some(ancestor) = current {
            if ancestor == common {
                break;
            }
            ancestors.push(ancestor);
            current = d.Node(ancestor).Parent();
        }
        ancestors
    });
    // Clone outermost first, then assemble from the boundary outwards.
    let mut clones = Vec::new();
    if action != Action::Delete {
        tree.Write(|d| {
            clones.extend(ancestors.iter().rev().map(|&node| d.CloneNode(node, false)));
        });
    }
    let mut descendant = container;
    for ancestor in ancestors {
        if let (Some(parent), Some(child)) = (clones.pop(), contents) {
            tree.Write(|d| d.AppendChild(parent, child));
            contents = Some(parent);
        }
        let mut siblings = tree.Read(|d| {
            let index = d.RangeNodeIndex(descendant);
            let children = d.Node(ancestor).Children();
            if forward {
                children[index + 1..].to_vec()
            } else {
                children[..index].to_vec()
            }
        });
        if !forward {
            siblings.reverse();
        }
        ProcessNodes(tree, action, ancestor, siblings, contents, forward);
        descendant = ancestor;
    }
    contents
}

pub(crate) fn DeleteContents<T: TreeMutation>(
    tree: &mut T,
    range: &DOMRangeHandle,
) -> Result<(), DOMRangeError> {
    ProcessContents(tree, range, Action::Delete).map(|_| ())
}

pub(super) fn ProcessContents<T: TreeMutation>(
    tree: &mut T,
    range: &DOMRangeHandle,
    action: Action,
) -> Result<Option<usize>, DOMRangeError> {
    let snapshot = tree
        .Read(|d| d.Range(range))
        .ok_or(DOMRangeError::WrongDocument)?;
    let (start, end) = tree.Read(|d| {
        Ok::<_, DOMRangeError>((
            d.FindNodeById(snapshot.start.node_id)
                .ok_or(DOMRangeError::MissingNode)?,
            d.FindNodeById(snapshot.end.node_id)
                .ok_or(DOMRangeError::MissingNode)?,
        ))
    })?;
    let (common, partial_start, partial_end, from, to) = tree.Read(|d| {
        let mut common = start;
        while !d.RangeContainsNode(common, end) {
            common = d
                .Node(common)
                .Parent()
                .ok_or(DOMRangeError::WrongDocument)?;
        }
        let highest = |mut node| {
            if node == common {
                return None;
            }
            while d.Node(node).Parent() != Some(common) {
                node = d.Node(node).Parent().unwrap();
            }
            Some(node)
        };
        let partial_start = highest(start);
        let partial_end = highest(end);
        let from = partial_start.map_or(snapshot.start.offset, |n| d.RangeNodeIndex(n) + 1);
        let to = partial_end.map_or(snapshot.end.offset, |n| d.RangeNodeIndex(n));
        // Range::CheckExtractPrecondition. A doctype can only be a direct
        // child of a Document. Check before touching either boundary.
        if action != Action::Delete
            && d.Node(common).Type() == DOMNodeType::kDocument
            && d.Node(common).Children()[from..to]
                .iter()
                .any(|&n| d.Node(n).Type() == DOMNodeType::kDocumentType)
        {
            return Err(DOMRangeError::HierarchyRequest);
        }
        Ok((common, partial_start, partial_end, from, to))
    })?;
    let fragment = (action != Action::Delete).then(|| {
        tree.Write(|d| {
            let fragment = d.CreateDocumentFragment();
            if d.Node(start).Type() == DOMNodeType::kDocument {
                d.AdoptNode(fragment, start);
            } else if let Some(owner) = d.Node(start).OwnerDocumentNode() {
                if d.Node(fragment).OwnerDocumentNode() != Some(owner) {
                    d.AdoptNodeByHandle(fragment, owner);
                }
            }
            fragment
        })
    });
    if snapshot.Collapsed() {
        return Ok(fragment);
    }
    if start == end {
        return ProcessContentsBetweenOffsets(tree, action, fragment, start, from, to);
    }
    let nodes = tree.Read(|d| d.Node(common).Children()[from..to].to_vec());
    let mut left = None;
    let mut right = None;
    if start != common && tree.Read(|d| d.RangeContainsNode(common, start)) {
        let length = tree.Read(|d| d.RangeContentsLength(start));
        let part = ProcessContentsBetweenOffsets(
            tree,
            action,
            None,
            start,
            snapshot.start.offset,
            length,
        )?;
        left = ProcessAncestorsAndTheirSiblings(tree, action, start, common, true, part);
    }
    if end != common && tree.Read(|d| d.RangeContainsNode(common, end)) {
        let part = ProcessContentsBetweenOffsets(tree, action, None, end, 0, snapshot.end.offset)?;
        right = ProcessAncestorsAndTheirSiblings(tree, action, end, common, false, part);
    }
    if action != Action::Clone {
        tree.Write(|d| {
            if let Some(partial) = partial_start.filter(|&node| d.RangeContainsNode(common, node)) {
                d.SetRangeStart(
                    range,
                    DOMBoundaryPoint {
                        node_id: d.Node(common).Id(),
                        offset: d.RangeNodeIndex(partial) + 1,
                    },
                )?;
            } else if let Some(partial) =
                partial_end.filter(|&node| d.RangeContainsNode(common, node))
            {
                d.SetRangeStart(
                    range,
                    DOMBoundaryPoint {
                        node_id: d.Node(common).Id(),
                        offset: d.RangeNodeIndex(partial),
                    },
                )?;
            }
            let mut data = range.data.borrow_mut();
            data.end = data.start;
            Ok::<_, DOMRangeError>(())
        })?;
    }
    if let (Some(target), Some(node)) = (fragment, left) {
        tree.Write(|d| d.AppendChild(target, node));
    }
    ProcessNodes(tree, action, common, nodes, fragment, true);
    if let (Some(target), Some(node)) = (fragment, right) {
        tree.Write(|d| d.AppendChild(target, node));
    }
    Ok(fragment)
}

pub(crate) fn InsertNode<T: TreeMutation>(
    tree: &mut T,
    range: &DOMRangeHandle,
    node_id: u64,
) -> Result<(), DOMRangeError> {
    tree.Read(|d| d.ValidateRangeInsertion(range, node_id))?;
    let (node, parent, mut reference) = tree.Write(|d| {
        let snapshot = d.Range(range).unwrap();
        let start = d.FindNodeById(snapshot.start.node_id).unwrap();
        let node = d.FindNodeById(node_id).unwrap();
        let is_text = d.Node(start).Type() == DOMNodeType::kText;
        let parent = if is_text {
            d.Node(start).Parent().unwrap()
        } else {
            start
        };
        let reference = if is_text {
            Some(d.SplitText(start, snapshot.start.offset)?)
        } else {
            d.Node(start).Children().get(snapshot.start.offset).copied()
        };
        Ok::<_, DOMRangeError>((node, parent, reference))
    })?;
    if reference == Some(node) {
        reference = tree.Read(|d| d.RangeNextSibling(node));
    }
    tree.RemoveNode(node);
    let (fragment, children, new_offset) = tree.Read(|d| {
        let fragment = d.Node(node).Type() == DOMNodeType::kDocumentFragment;
        let children = if fragment {
            d.Node(node).Children().to_vec()
        } else {
            vec![node]
        };
        let offset = reference
            .map(|node| d.RangeNodeIndex(node))
            .unwrap_or(d.Node(parent).Children().len())
            + children.len();
        (fragment, children, offset)
    });
    if fragment {
        let removal_scope = tree.Write(|d| {
            if !children.is_empty() {
                d.CaptureChildListMutation(node, &[], &children, None, None);
            }
            d.SuppressCapturedChildListMutations(node)
        });
        for &child in &children {
            tree.RemoveNode(child);
        }
        drop(removal_scope);
        let insertion_scope = tree.Write(|d| {
            let index = reference
                .map(|child| d.RangeNodeIndex(child))
                .unwrap_or(d.Node(parent).Children().len());
            let previous = index
                .checked_sub(1)
                .map(|index| d.Node(parent).Children()[index]);
            if !children.is_empty() {
                d.CaptureChildListMutation(parent, &children, &[], previous, reference);
            }
            d.SuppressCapturedChildListMutations(parent)
        });
        for child in children {
            tree.Write(|d| {
                if let Some(reference) = reference {
                    d.InsertBefore(parent, child, reference);
                } else {
                    d.AppendChild(parent, child);
                }
            });
        }
        drop(insertion_scope);
    } else {
        for child in children {
            tree.Write(|d| {
                if let Some(reference) = reference {
                    d.InsertBefore(parent, child, reference);
                } else {
                    d.AppendChild(parent, child);
                }
            });
        }
    }
    tree.Write(|d| {
        if d.Range(range).unwrap().Collapsed() {
            d.SetRangeEnd(
                range,
                DOMBoundaryPoint {
                    node_id: d.Node(parent).Id(),
                    offset: new_offset,
                },
            )?;
        }
        Ok(())
    })
}
