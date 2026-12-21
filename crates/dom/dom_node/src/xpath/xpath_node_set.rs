//! Blink core/xml/xpath_node_set.cc: NodeSet and its document-order sort
//! (the parent-matrix SortBlock, or a document traversal for large sets).

use std::collections::HashSet;

use super::xpath_util::{XPathNode, XPathTree};

// cpp: xpath_node_set.cc:37-40. When a node set is large, sorting it by
// traversing the whole document is better.
const kTraversalSortCutoff: usize = 10000;

/// NodeSet (xpath_node_set.h).
#[derive(Clone, Debug)]
pub struct NodeSet {
    is_sorted: bool,
    subtrees_are_disjoint: bool,
    nodes: Vec<XPathNode>,
}

impl Default for NodeSet {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeSet {
    pub const fn new() -> Self {
        Self {
            is_sorted: true,
            subtrees_are_disjoint: false,
            nodes: Vec::new(),
        }
    }

    pub fn size(&self) -> usize {
        self.nodes.len()
    }

    pub fn IsEmpty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn Get(&self, index: usize) -> XPathNode {
        self.nodes[index]
    }

    pub fn iter(&self) -> std::slice::Iter<'_, XPathNode> {
        self.nodes.iter()
    }

    pub fn Nodes(&self) -> &[XPathNode] {
        &self.nodes
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    pub fn Swap(&mut self, other: &mut NodeSet) {
        std::mem::swap(self, other);
    }

    /// NodeSet itself does not verify that nodes in it are unique.
    pub fn Append(&mut self, node: XPathNode) {
        self.nodes.push(node);
    }

    pub fn MarkSorted(&mut self, is_sorted: bool) {
        self.is_sorted = is_sorted;
    }

    pub fn IsSorted(&self) -> bool {
        self.is_sorted || self.nodes.len() < 2
    }

    /// No node in the set is ancestor of another. Unlike is_sorted, this is
    /// assumed to be false unless the caller sets it.
    pub fn MarkSubtreesDisjoint(&mut self, disjoint: bool) {
        self.subtrees_are_disjoint = disjoint;
    }

    pub fn SubtreesAreDisjoint(&self) -> bool {
        self.subtrees_are_disjoint || self.nodes.len() < 2
    }

    pub fn Reverse(&mut self) {
        self.nodes.reverse();
    }

    // cpp: xpath_node_set.cc NodeSet::Sort.
    pub fn Sort(&mut self, tree: &XPathTree<'_>) {
        if self.is_sorted {
            return;
        }
        let node_count = self.nodes.len();
        if node_count < 2 {
            self.is_sorted = true;
            return;
        }
        if node_count > kTraversalSortCutoff {
            self.TraversalSort(tree);
            return;
        }
        let mut contains_attribute_nodes = false;
        let mut parent_matrix: Vec<Vec<XPathNode>> = Vec::with_capacity(node_count);
        for &node in &self.nodes {
            let mut parents = vec![node];
            let mut current = node;
            if tree.IsAttributeNode(node) {
                contains_attribute_nodes = true;
                // A detached Attr has no owner element: its chain ends here.
                match tree.OwnerElement(node) {
                    Some(element) => {
                        current = XPathNode::Node(element);
                        parents.push(current);
                    }
                    None => {
                        parent_matrix.push(parents);
                        continue;
                    }
                }
            }
            while let Some(parent) = tree.ParentNode(current) {
                current = XPathNode::Node(parent);
                parents.push(current);
            }
            parent_matrix.push(parents);
        }
        SortBlock(tree, 0, node_count, &mut parent_matrix, contains_attribute_nodes);
        // Blink keeps `is_sorted_` as it was (the caller marks it).
        self.nodes = parent_matrix.into_iter().map(|parents| parents[0]).collect();
    }

    // cpp: xpath_node_set.cc NodeSet::TraversalSort.
    fn TraversalSort(&mut self, tree: &XPathTree<'_>) {
        let nodes: HashSet<XPathNode> = self.nodes.iter().copied().collect();
        let contains_attribute_nodes = self.nodes.iter().any(|&node| tree.IsAttributeNode(node));
        let mut sorted_nodes = Vec::with_capacity(self.nodes.len());
        let root = FindRootNode(tree, self.nodes[0]);
        let mut next = Some(root);
        while let Some(node) = next {
            if nodes.contains(&XPathNode::Node(node)) {
                sorted_nodes.push(XPathNode::Node(node));
            }
            if contains_attribute_nodes && tree.AsElement(XPathNode::Node(node)).is_some() {
                for index in 0..tree.Attributes(node).len() {
                    let attr = XPathNode::Attribute { element: node, index };
                    if nodes.contains(&attr) {
                        sorted_nodes.push(attr);
                    }
                }
            }
            next = tree.NextWithin(node, Some(root));
        }
        // Nodes outside the root's tree (Blink DCHECKs there are none) keep
        // their relative order after the sorted ones.
        if sorted_nodes.len() != self.nodes.len() {
            let placed: HashSet<XPathNode> = sorted_nodes.iter().copied().collect();
            sorted_nodes.extend(self.nodes.iter().copied().filter(|node| !placed.contains(node)));
        }
        self.nodes = sorted_nodes;
    }

    /// The set's first node in document order (sorting a copy of an unsorted
    /// set, where Blink sorts the set itself), or `None` when it is empty.
    pub fn FirstNode(&self, tree: &XPathTree<'_>) -> Option<XPathNode> {
        if self.IsEmpty() {
            return None;
        }
        if self.IsSorted() {
            return Some(self.nodes[0]);
        }
        let mut sorted = self.clone();
        sorted.Sort(tree);
        Some(sorted.nodes[0])
    }

    /// Any node of the set (its first in set order), or `None`.
    pub fn AnyNode(&self) -> Option<XPathNode> {
        self.nodes.first().copied()
    }
}

impl<'s> IntoIterator for &'s NodeSet {
    type Item = &'s XPathNode;
    type IntoIter = std::slice::Iter<'s, XPathNode>;
    fn into_iter(self) -> Self::IntoIter {
        self.nodes.iter()
    }
}

// cpp: xpath_node_set.cc ParentWithDepth (None where Blink DCHECKs).
fn ParentWithDepth(depth: usize, parents: &[XPathNode]) -> Option<XPathNode> {
    if parents.len() < depth + 1 {
        return None;
    }
    Some(parents[parents.len() - 1 - depth])
}

// cpp: xpath_node_set.cc SortBlock.
fn SortBlock(
    tree: &XPathTree<'_>,
    from: usize,
    to: usize,
    parent_matrix: &mut [Vec<XPathNode>],
    may_contain_attribute_nodes: bool,
) {
    debug_assert!(from + 1 < to);
    let mut min_depth = usize::MAX;
    for parents in &parent_matrix[from..to] {
        min_depth = min_depth.min(parents.len() - 1);
    }

    // Find the common ancestor.
    let mut common_ancestor_depth = min_depth;
    let common_ancestor;
    loop {
        let candidate = ParentWithDepth(common_ancestor_depth, &parent_matrix[from]);
        if common_ancestor_depth == 0 {
            common_ancestor = candidate;
            break;
        }
        let all_equal = parent_matrix[from + 1..to]
            .iter()
            .all(|parents| ParentWithDepth(common_ancestor_depth, parents) == candidate);
        if all_equal {
            common_ancestor = candidate;
            break;
        }
        common_ancestor_depth -= 1;
    }
    let Some(common_ancestor) = common_ancestor else {
        return;
    };

    if common_ancestor_depth == min_depth {
        // One of the nodes is the common ancestor => it is the first in
        // document order. Find it and move it to the beginning.
        for i in from..to {
            if parent_matrix[i][0] == common_ancestor {
                parent_matrix.swap(i, from);
                if from + 2 < to {
                    SortBlock(tree, from + 1, to, parent_matrix, may_contain_attribute_nodes);
                }
                return;
            }
        }
    }

    if may_contain_attribute_nodes && tree.AsElement(common_ancestor).is_some() {
        // The attribute nodes and namespace nodes of an element occur before
        // the children of the element. The relative order of attribute nodes
        // is implementation-dependent.
        let element = tree.AsElement(common_ancestor);
        let mut sorted_end = from;
        for i in sorted_end..to {
            let node = parent_matrix[i][0];
            if tree.IsAttributeNode(node) && tree.OwnerElement(node) == element {
                parent_matrix.swap(i, sorted_end);
                sorted_end += 1;
            }
        }
        if sorted_end != from {
            if to - sorted_end > 1 {
                SortBlock(tree, sorted_end, to, parent_matrix, may_contain_attribute_nodes);
            }
            return;
        }
    }

    // Children nodes of the common ancestor induce a subdivision of our
    // node-set. Sort it according to this subdivision, and recursively sort
    // each group.
    let XPathNode::Node(common_index) = common_ancestor else {
        return;
    };
    let parent_nodes: HashSet<XPathNode> = parent_matrix[from..to]
        .iter()
        .filter_map(|parents| ParentWithDepth(common_ancestor_depth + 1, parents))
        .collect();

    let mut previous_group_end = from;
    let mut group_end = from;
    let mut child = tree.FirstChild(common_index);
    while let Some(n) = child {
        let n_node = XPathNode::Node(n);
        // If parent_nodes contains the node, move its children in the
        // node-set to the beginning.
        if parent_nodes.contains(&n_node) {
            for i in group_end..to {
                if ParentWithDepth(common_ancestor_depth + 1, &parent_matrix[i]) == Some(n_node) {
                    parent_matrix.swap(i, group_end);
                    group_end += 1;
                }
            }
            if group_end - previous_group_end > 1 {
                SortBlock(tree, previous_group_end, group_end, parent_matrix, may_contain_attribute_nodes);
            }
            previous_group_end = group_end;
        }
        child = tree.NextSibling(n);
    }
}

// cpp: xpath_node_set.cc FindRootNode.
fn FindRootNode(tree: &XPathTree<'_>, node: XPathNode) -> usize {
    let index = match node {
        XPathNode::Node(index) => index,
        XPathNode::Attribute { element, .. } => element,
        XPathNode::StandaloneAttribute => return tree.standalone_document,
    };
    if tree.IsConnected(XPathNode::Node(index)) {
        tree.DocumentOf(XPathNode::Node(index))
    } else {
        tree.HighestAncestorOrSelf(index)
    }
}
