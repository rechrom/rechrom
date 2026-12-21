//! Blink core/xml/xpath_step.cc: Step, its NodeTest, the axes, predicate
//! merging (Step::Optimize) and the `//` optimization (OptimizeStepPair).

use super::xpath_expression_node::EvaluationContext;
use super::xpath_node_set::NodeSet;
use super::xpath_predicate::Predicate;
use super::xpath_util::{
    kCdataSectionNode, kCommentNode, kProcessingInstructionNode, kTextNode, IsRootDomNode,
    XPathNode, XPathTree, XMLNS_NAMESPACE_URI,
};

/// Step::Axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    kAncestorAxis,
    kAncestorOrSelfAxis,
    kAttributeAxis,
    kChildAxis,
    kDescendantAxis,
    kDescendantOrSelfAxis,
    kFollowingAxis,
    kFollowingSiblingAxis,
    kNamespaceAxis,
    kParentAxis,
    kPrecedingAxis,
    kPrecedingSiblingAxis,
    kSelfAxis,
}

/// Step::NodeTest::Kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeTestKind {
    kTextNodeTest,
    kCommentNodeTest,
    kProcessingInstructionNodeTest,
    kAnyNodeTest,
    kNameTest,
}

/// Step::NodeTest. `data` is the name test's local name ("*" for any) or
/// the processing-instruction() literal; `namespace_uri` is `None` for the
/// null namespace.
pub struct NodeTest {
    kind: NodeTestKind,
    data: String,
    namespace_uri: Option<String>,
    /// When possible, we merge some or all predicates with node test for
    /// better performance.
    merged_predicates: Vec<Predicate>,
}

impl NodeTest {
    pub fn new(kind: NodeTestKind) -> Self {
        Self::WithName(kind, String::new(), None)
    }

    pub fn WithData(kind: NodeTestKind, data: String) -> Self {
        Self::WithName(kind, data, None)
    }

    pub fn WithName(kind: NodeTestKind, data: String, namespace_uri: Option<String>) -> Self {
        Self {
            kind,
            data,
            namespace_uri,
            merged_predicates: Vec::new(),
        }
    }

    pub fn GetKind(&self) -> NodeTestKind {
        self.kind
    }
    pub fn Data(&self) -> &str {
        &self.data
    }
    pub fn NamespaceURI(&self) -> Option<&str> {
        self.namespace_uri.as_deref()
    }
    pub fn MergedPredicates(&self) -> &[Predicate] {
        &self.merged_predicates
    }
}

/// xpath::Step.
pub struct Step {
    axis: Axis,
    node_test: NodeTest,
    predicates: Vec<Predicate>,
}

impl Step {
    pub fn new(axis: Axis, node_test: NodeTest, predicates: Vec<Predicate>) -> Self {
        Self {
            axis,
            node_test,
            predicates,
        }
    }

    pub fn GetAxis(&self) -> Axis {
        self.axis
    }

    pub fn GetNodeTest(&self) -> &NodeTest {
        &self.node_test
    }

    // cpp: xpath_step.cc Step::Optimize. Evaluate predicates as part of the
    // node test if possible to avoid building unnecessary NodeSets (no need
    // to build a set of all "foo" nodes to evaluate "foo[@bar]"). This
    // applies to predicates that are not context node list sensitive, or to
    // the first predicate that is only context position sensitive, e.g.
    // foo[position() mod 2 = 0].
    pub fn Optimize(&mut self) {
        let mut remaining_predicates = Vec::new();
        for predicate in std::mem::take(&mut self.predicates) {
            if (!predicate.IsContextPositionSensitive() || self.node_test.merged_predicates.is_empty())
                && !predicate.IsContextSizeSensitive()
                && remaining_predicates.is_empty()
            {
                self.node_test.merged_predicates.push(predicate);
            } else {
                remaining_predicates.push(predicate);
            }
        }
        self.predicates = remaining_predicates;
    }

    // cpp: xpath_step.cc Step::PredicatesAreContextListInsensitive.
    fn PredicatesAreContextListInsensitive(&self) -> bool {
        self.predicates
            .iter()
            .chain(self.node_test.merged_predicates.iter())
            .all(|predicate| !predicate.IsContextPositionSensitive() && !predicate.IsContextSizeSensitive())
    }

    // cpp: xpath_step.cc Step::Evaluate.
    pub fn Evaluate(&self, evaluation_context: &mut EvaluationContext<'_>, context: XPathNode, nodes: &mut NodeSet) {
        evaluation_context.position = 0;

        self.NodesInAxis(evaluation_context, context, nodes);

        // Check predicates that couldn't be merged into node test.
        for predicate in &self.predicates {
            let mut new_nodes = NodeSet::new();
            if !nodes.IsSorted() {
                new_nodes.MarkSorted(false);
            }
            let size = nodes.size();
            for j in 0..size {
                let node = nodes.Get(j);
                evaluation_context.node = node;
                evaluation_context.size = size;
                evaluation_context.position = j + 1;
                if predicate.Evaluate(evaluation_context) {
                    new_nodes.Append(node);
                }
            }
            nodes.Swap(&mut new_nodes);
        }
    }

    // cpp: xpath_step.cc Step::NodesInAxis. Result nodes are ordered in axis
    // order. The node test (including merged predicates) is applied.
    fn NodesInAxis(&self, evaluation_context: &mut EvaluationContext<'_>, context: XPathNode, nodes: &mut NodeSet) {
        debug_assert!(nodes.IsEmpty());
        let tree = evaluation_context.tree;
        let test = &self.node_test;
        match self.axis {
            Axis::kChildAxis => {
                // In XPath model, attribute nodes do not have children.
                let XPathNode::Node(index) = context else {
                    return;
                };
                let mut n = tree.FirstChild(index);
                while let Some(child) = n {
                    if NodeMatches(evaluation_context, XPathNode::Node(child), Axis::kChildAxis, test) {
                        nodes.Append(XPathNode::Node(child));
                    }
                    n = tree.NextSibling(child);
                }
            }
            Axis::kDescendantAxis => {
                // In XPath model, attribute nodes do not have children.
                let XPathNode::Node(index) = context else {
                    return;
                };
                for n in tree.Descendants(index) {
                    if NodeMatches(evaluation_context, XPathNode::Node(n), Axis::kDescendantAxis, test) {
                        nodes.Append(XPathNode::Node(n));
                    }
                }
            }
            Axis::kParentAxis => {
                let parent = if tree.IsAttributeNode(context) {
                    tree.OwnerElement(context)
                } else {
                    tree.ParentNode(context)
                };
                if let Some(n) = parent {
                    if NodeMatches(evaluation_context, XPathNode::Node(n), Axis::kParentAxis, test) {
                        nodes.Append(XPathNode::Node(n));
                    }
                }
            }
            Axis::kAncestorAxis => {
                let mut n = context;
                if let Some(owner) = tree.OwnerElement(context) {
                    n = XPathNode::Node(owner);
                    if NodeMatches(evaluation_context, n, Axis::kAncestorAxis, test) {
                        nodes.Append(n);
                    }
                }
                let mut parent = tree.ParentNode(n);
                while let Some(p) = parent {
                    if NodeMatches(evaluation_context, XPathNode::Node(p), Axis::kAncestorAxis, test) {
                        nodes.Append(XPathNode::Node(p));
                    }
                    parent = tree.ParentNode(XPathNode::Node(p));
                }
                nodes.MarkSorted(false);
            }
            Axis::kFollowingSiblingAxis => {
                let XPathNode::Node(index) = context else {
                    return;
                };
                let mut n = tree.NextSibling(index);
                while let Some(sibling) = n {
                    if NodeMatches(evaluation_context, XPathNode::Node(sibling), Axis::kFollowingSiblingAxis, test) {
                        nodes.Append(XPathNode::Node(sibling));
                    }
                    n = tree.NextSibling(sibling);
                }
            }
            Axis::kPrecedingSiblingAxis => {
                let XPathNode::Node(index) = context else {
                    return;
                };
                let mut n = tree.PreviousSibling(index);
                while let Some(sibling) = n {
                    if NodeMatches(evaluation_context, XPathNode::Node(sibling), Axis::kPrecedingSiblingAxis, test) {
                        nodes.Append(XPathNode::Node(sibling));
                    }
                    n = tree.PreviousSibling(sibling);
                }
                nodes.MarkSorted(false);
            }
            Axis::kFollowingAxis => {
                if let Some(owner) = tree.OwnerElement(context) {
                    // NodeTraversal::StartsAfter(owner element).
                    let mut p = tree.NextWithin(owner, None);
                    while let Some(node) = p {
                        if NodeMatches(evaluation_context, XPathNode::Node(node), Axis::kFollowingAxis, test) {
                            nodes.Append(XPathNode::Node(node));
                        }
                        p = tree.NextWithin(node, None);
                    }
                } else {
                    let mut p = context;
                    while !IsRootDomNode(&tree, p) {
                        let XPathNode::Node(index) = p else {
                            break;
                        };
                        let mut n = tree.NextSibling(index);
                        while let Some(sibling) = n {
                            if NodeMatches(evaluation_context, XPathNode::Node(sibling), Axis::kFollowingAxis, test) {
                                nodes.Append(XPathNode::Node(sibling));
                            }
                            for c in tree.Descendants(sibling) {
                                if NodeMatches(evaluation_context, XPathNode::Node(c), Axis::kFollowingAxis, test) {
                                    nodes.Append(XPathNode::Node(c));
                                }
                            }
                            n = tree.NextSibling(sibling);
                        }
                        match tree.ParentNode(p) {
                            Some(parent) => p = XPathNode::Node(parent),
                            None => break,
                        }
                    }
                }
            }
            Axis::kPrecedingAxis => {
                let start = match tree.OwnerElement(context) {
                    Some(owner) => XPathNode::Node(owner),
                    None => context,
                };
                if let XPathNode::Node(mut n) = start {
                    while let Some(parent) = tree.ParentNode(XPathNode::Node(n)) {
                        let mut previous = tree.Previous(n);
                        while let Some(p) = previous {
                            if p == parent {
                                break;
                            }
                            if NodeMatches(evaluation_context, XPathNode::Node(p), Axis::kPrecedingAxis, test) {
                                nodes.Append(XPathNode::Node(p));
                            }
                            previous = tree.Previous(p);
                        }
                        n = parent;
                    }
                }
                nodes.MarkSorted(false);
            }
            Axis::kAttributeAxis => {
                let Some(element) = tree.AsElement(context) else {
                    return;
                };
                let attributes = tree.Attributes(element);
                // Avoid lazily creating attribute nodes for attributes that
                // we do not need anyway.
                if test.GetKind() == NodeTestKind::kNameTest && test.Data() != "*" {
                    // We need this branch because getAttributeNodeNS()
                    // doesn't do ignore-case matching even for an HTML
                    // element in an HTML document.
                    let index = match test.NamespaceURI() {
                        None => {
                            // Element::getAttributeNode: the qualified name,
                            // lowercased for an HTML element in an HTML
                            // document (WeakLowercaseIfNecessary).
                            let name = if tree.IsHTMLElement(element)
                                && tree.IsHTMLDocument(XPathNode::Node(element))
                            {
                                test.Data().to_ascii_lowercase()
                            } else {
                                test.Data().to_owned()
                            };
                            attributes.iter().position(|attribute| {
                                if attribute.prefix.is_empty() {
                                    attribute.local_name == name
                                } else {
                                    format!("{}:{}", attribute.prefix, attribute.local_name) == name
                                }
                            })
                        }
                        // Element::getAttributeNodeNS.
                        Some(namespace) => attributes.iter().position(|attribute| {
                            attribute.namespace_uri == namespace && attribute.local_name == test.Data()
                        }),
                    };
                    // In XPath land, namespace nodes are not accessible on
                    // the attribute axis.
                    if let Some(index) = index {
                        if attributes[index].namespace_uri != XMLNS_NAMESPACE_URI {
                            // Still need to check merged predicates.
                            let attr = XPathNode::Attribute { element, index };
                            if NodeMatches(evaluation_context, attr, Axis::kAttributeAxis, test) {
                                nodes.Append(attr);
                            }
                        }
                    }
                    return;
                }
                for index in 0..attributes.len() {
                    let attr = XPathNode::Attribute { element, index };
                    if NodeMatches(evaluation_context, attr, Axis::kAttributeAxis, test) {
                        nodes.Append(attr);
                    }
                }
            }
            // XPath namespace nodes are not implemented.
            Axis::kNamespaceAxis => {}
            Axis::kSelfAxis => {
                if NodeMatches(evaluation_context, context, Axis::kSelfAxis, test) {
                    nodes.Append(context);
                }
            }
            Axis::kDescendantOrSelfAxis => {
                if NodeMatches(evaluation_context, context, Axis::kDescendantOrSelfAxis, test) {
                    nodes.Append(context);
                }
                // In XPath model, attribute nodes do not have children.
                let XPathNode::Node(index) = context else {
                    return;
                };
                for n in tree.Descendants(index) {
                    if NodeMatches(evaluation_context, XPathNode::Node(n), Axis::kDescendantOrSelfAxis, test) {
                        nodes.Append(XPathNode::Node(n));
                    }
                }
            }
            Axis::kAncestorOrSelfAxis => {
                if NodeMatches(evaluation_context, context, Axis::kAncestorOrSelfAxis, test) {
                    nodes.Append(context);
                }
                let mut n = context;
                if let Some(owner) = tree.OwnerElement(context) {
                    n = XPathNode::Node(owner);
                    if NodeMatches(evaluation_context, n, Axis::kAncestorOrSelfAxis, test) {
                        nodes.Append(n);
                    }
                }
                let mut parent = tree.ParentNode(n);
                while let Some(p) = parent {
                    if NodeMatches(evaluation_context, XPathNode::Node(p), Axis::kAncestorOrSelfAxis, test) {
                        nodes.Append(XPathNode::Node(p));
                    }
                    parent = tree.ParentNode(XPathNode::Node(p));
                }
                nodes.MarkSorted(false);
            }
        }
    }
}

/// The two namespaces are the same AtomicString (null differs from "").
fn SameNamespace(node: Option<&str>, test: Option<&str>) -> bool {
    node == test
}

/// An attribute's namespace (`None` for the null namespace).
fn AttributeNamespace(namespace_uri: &str) -> Option<&str> {
    (!namespace_uri.is_empty()).then_some(namespace_uri)
}

// cpp: xpath_step.cc NodeMatchesBasicTest: the NodeTest without its merged
// predicates.
fn NodeMatchesBasicTest(tree: &XPathTree<'_>, node: XPathNode, axis: Axis, node_test: &NodeTest) -> bool {
    match node_test.GetKind() {
        NodeTestKind::kTextNodeTest => {
            let node_type = tree.NodeType(node);
            node_type == kTextNode || node_type == kCdataSectionNode
        }
        NodeTestKind::kCommentNodeTest => tree.NodeType(node) == kCommentNode,
        NodeTestKind::kProcessingInstructionNodeTest => {
            let name = node_test.Data();
            tree.NodeType(node) == kProcessingInstructionNode
                && (name.is_empty() || tree.NodeName(node) == name)
        }
        NodeTestKind::kAnyNodeTest => true,
        NodeTestKind::kNameTest => {
            let name = node_test.Data();
            let namespace_uri = node_test.NamespaceURI();

            if axis == Axis::kAttributeAxis {
                let Some(attr) = tree.Attribute(node) else {
                    return false;
                };
                let attr_namespace = AttributeNamespace(&attr.namespace_uri);

                // In XPath land, namespace nodes are not accessible on the
                // attribute axis.
                if attr_namespace == Some(XMLNS_NAMESPACE_URI) {
                    return false;
                }

                if name == "*" {
                    return namespace_uri.is_none_or(str::is_empty)
                        || SameNamespace(attr_namespace, namespace_uri);
                }

                if let Some(owner) = tree.OwnerElement(node) {
                    if tree.IsHTMLDocument(node)
                        && tree.IsHTMLElement(owner)
                        && namespace_uri.is_none()
                        && attr_namespace.is_none()
                    {
                        return attr.local_name.eq_ignore_ascii_case(name);
                    }
                }

                return attr.local_name == name && SameNamespace(attr_namespace, namespace_uri);
            }

            // Node test on the namespace axis is not implemented yet, the
            // caller has a check for it. For other axes, the principal node
            // type is element.
            let Some(element) = tree.AsElement(node) else {
                return false;
            };
            let element_namespace = tree.ElementNamespaceURI(element);

            if name == "*" {
                return namespace_uri.is_none_or(str::is_empty)
                    || SameNamespace(element_namespace.as_deref(), namespace_uri);
            }

            let local_name = tree.ElementLocalName(element);
            if tree.IsHTMLDocument(node) {
                if tree.IsHTMLElement(element) {
                    // Paths without namespaces should match HTML elements in
                    // HTML documents despite those having an XHTML
                    // namespace. Names are compared case-insensitively.
                    return local_name.eq_ignore_ascii_case(name)
                        && (namespace_uri.is_none()
                            || SameNamespace(element_namespace.as_deref(), namespace_uri));
                }
                // An expression without any prefix shouldn't match
                // no-namespace nodes (because HTML5 says so).
                return local_name == name
                    && SameNamespace(element_namespace.as_deref(), namespace_uri)
                    && namespace_uri.is_some();
            }
            local_name == name && SameNamespace(element_namespace.as_deref(), namespace_uri)
        }
    }
}

// cpp: xpath_step.cc NodeMatches.
fn NodeMatches(
    evaluation_context: &mut EvaluationContext<'_>,
    node: XPathNode,
    axis: Axis,
    node_test: &NodeTest,
) -> bool {
    if !NodeMatchesBasicTest(&evaluation_context.tree, node, axis, node_test) {
        return false;
    }

    // Only the first merged predicate may depend on position.
    evaluation_context.position += 1;

    for predicate in node_test.MergedPredicates() {
        evaluation_context.node = node;
        // No need to set context size - we only get here when evaluating
        // predicates that do not depend on it.
        if !predicate.Evaluate(evaluation_context) {
            return false;
        }
    }
    true
}

// cpp: xpath_step.cc OptimizeStepPair: the common case of "//" AKA
// /descendant-or-self::node()/child::NodeTest becomes /descendant::NodeTest.
pub fn OptimizeStepPair(first: &mut Step, second: &mut Step) -> bool {
    if first.axis == Axis::kDescendantOrSelfAxis
        && first.node_test.GetKind() == NodeTestKind::kAnyNodeTest
        && first.predicates.is_empty()
        && first.node_test.merged_predicates.is_empty()
    {
        debug_assert!(first.node_test.Data().is_empty());
        debug_assert!(first.node_test.NamespaceURI().is_none_or(str::is_empty));

        if second.axis == Axis::kChildAxis && second.PredicatesAreContextListInsensitive() {
            first.axis = Axis::kDescendantAxis;
            first.node_test = NodeTest::WithName(
                second.node_test.GetKind(),
                second.node_test.data.clone(),
                second.node_test.namespace_uri.clone(),
            );
            std::mem::swap(
                &mut second.node_test.merged_predicates,
                &mut first.node_test.merged_predicates,
            );
            std::mem::swap(&mut second.predicates, &mut first.predicates);
            first.Optimize();
            return true;
        }
    }
    false
}
