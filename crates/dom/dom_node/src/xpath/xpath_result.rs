//! Blink core/xml/xpath_result.cc: XPathResult over the evaluated value.
//!
//! The result names its nodes by id (`XPathResultNode`): an Attr by its
//! element and qualified name, so the bindings can hand out the element's
//! one Attr node. The DOM tree version is the arena's
//! (PersistentDocument::DomTreeVersion), which every Document of the arena
//! advances.

use crate::persistent_document::PersistentDocument;

use super::xpath_expression_node::EvaluationContext;
use super::xpath_node_set::NodeSet;
use super::xpath_util::{XPathException, XPathExceptionCode, XPathNode, XPathTree};
use super::xpath_value::Value;

// XPathResult::XPathResultType (xpath_result.h).
pub const kAnyType: u16 = 0;
pub const kNumberType: u16 = 1;
pub const kStringType: u16 = 2;
pub const kBooleanType: u16 = 3;
pub const kUnorderedNodeIteratorType: u16 = 4;
pub const kOrderedNodeIteratorType: u16 = 5;
pub const kUnorderedNodeSnapshotType: u16 = 6;
pub const kOrderedNodeSnapshotType: u16 = 7;
pub const kAnyUnorderedNodeType: u16 = 8;
pub const kFirstOrderedNodeType: u16 = 9;

/// A node of a finished result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XPathResultNode {
    /// A node of the arena, by id.
    Node(u64),
    /// The Attr of element `element` (by id) with this name.
    Attribute {
        element: u64,
        prefix: String,
        local_name: String,
        namespace_uri: String,
    },
    /// The detached Attr that was the context node.
    ContextAttribute,
}

/// The result's value (xpath::Value) once its node-sets name nodes by id.
#[derive(Clone, Debug)]
enum ResultValue {
    NodeSet(Vec<XPathResultNode>),
    Boolean(bool),
    Number(f64),
    String(String),
}

/// XPathResult (xpath_result.h).
#[derive(Clone, Debug)]
pub struct XPathResult {
    value: ResultValue,
    node_set_position: usize,
    /// node_set_: the iterator's own copy of the node-set.
    node_set: Vec<XPathResultNode>,
    result_type: u16,
    dom_tree_version: u64,
}

/// XPathResult while XPathExpression::evaluate still converts it, over the
/// evaluated xpath::Value.
pub(crate) struct PendingResult {
    value: Value,
    node_set: NodeSet,
    result_type: u16,
    dom_tree_version: u64,
}

impl PendingResult {
    // cpp: xpath_result.cc XPathResult::XPathResult.
    pub(crate) fn new(context: &EvaluationContext<'_>, value: Value) -> Self {
        let (result_type, node_set) = match &value {
            Value::Boolean(_) => (kBooleanType, NodeSet::new()),
            Value::Number(_) => (kNumberType, NodeSet::new()),
            Value::String(_) => (kStringType, NodeSet::new()),
            Value::NodeSet(nodes) => (kUnorderedNodeIteratorType, nodes.clone()),
        };
        Self {
            value,
            node_set,
            result_type,
            dom_tree_version: context.tree.document.DomTreeVersion(),
        }
    }

    // cpp: xpath_result.cc XPathResult::ConvertTo.
    pub(crate) fn ConvertTo(&mut self, r#type: u16, tree: &XPathTree<'_>) -> Result<(), XPathException> {
        let not_a_node_set = || {
            XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result is not a node set, and therefore cannot be converted to the desired type.",
            )
        };
        match r#type {
            kAnyType => {}
            kNumberType => {
                self.result_type = r#type;
                self.value = Value::Number(self.value.ToNumber(tree));
            }
            kStringType => {
                self.result_type = r#type;
                self.value = Value::String(self.value.ToString(tree));
            }
            kBooleanType => {
                self.result_type = r#type;
                self.value = Value::Boolean(self.value.ToBoolean());
            }
            // This is correct - singleNodeValue() will take care of ordering.
            kUnorderedNodeIteratorType
            | kUnorderedNodeSnapshotType
            | kAnyUnorderedNodeType
            | kFirstOrderedNodeType => {
                if !self.value.IsNodeSet() {
                    return Err(not_a_node_set());
                }
                self.result_type = r#type;
            }
            kOrderedNodeIteratorType => {
                if !self.value.IsNodeSet() {
                    return Err(not_a_node_set());
                }
                self.node_set.Sort(tree);
                self.result_type = r#type;
            }
            kOrderedNodeSnapshotType => {
                if !self.value.IsNodeSet() {
                    return Err(not_a_node_set());
                }
                if let Value::NodeSet(nodes) = &mut self.value {
                    nodes.Sort(tree);
                }
                self.result_type = r#type;
            }
            // Another type leaves the result as it is.
            _ => {}
        }
        Ok(())
    }

    /// The finished XPathResult. singleNodeValue's FirstNode sorts the
    /// value's node-set when it is read; here it is sorted now.
    pub(crate) fn Finish(mut self, tree: &XPathTree<'_>) -> XPathResult {
        if self.result_type == kFirstOrderedNodeType {
            if let Value::NodeSet(nodes) = &mut self.value {
                nodes.Sort(tree);
            }
        }
        let convert = |nodes: &NodeSet| -> Vec<XPathResultNode> {
            nodes.iter().map(|&node| ResultNode(tree, node)).collect()
        };
        let value = match &self.value {
            Value::NodeSet(nodes) => ResultValue::NodeSet(convert(nodes)),
            Value::Boolean(value) => ResultValue::Boolean(*value),
            Value::Number(value) => ResultValue::Number(*value),
            Value::String(value) => ResultValue::String(value.clone()),
        };
        XPathResult {
            value,
            node_set_position: 0,
            node_set: convert(&self.node_set),
            result_type: self.result_type,
            dom_tree_version: self.dom_tree_version,
        }
    }
}

fn ResultNode(tree: &XPathTree<'_>, node: XPathNode) -> XPathResultNode {
    match node {
        XPathNode::Node(index) => XPathResultNode::Node(tree.document.Node(index).Id()),
        XPathNode::Attribute { element, index } => {
            let attribute = &tree.Attributes(element)[index];
            XPathResultNode::Attribute {
                element: tree.document.Node(element).Id(),
                prefix: attribute.prefix.clone(),
                local_name: attribute.local_name.clone(),
                namespace_uri: attribute.namespace_uri.clone(),
            }
        }
        XPathNode::StandaloneAttribute => XPathResultNode::ContextAttribute,
    }
}

impl XPathResult {
    fn NodeSet(&self) -> &[XPathResultNode] {
        match &self.value {
            ResultValue::NodeSet(nodes) => nodes,
            _ => &[],
        }
    }

    pub fn resultType(&self) -> u16 {
        self.result_type
    }

    // cpp: xpath_result.cc XPathResult::numberValue.
    pub fn numberValue(&self) -> Result<f64, XPathException> {
        match (&self.value, self.result_type) {
            (ResultValue::Number(number), kNumberType) => Ok(*number),
            _ => Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not a number.",
            )),
        }
    }

    // cpp: xpath_result.cc XPathResult::stringValue.
    pub fn stringValue(&self) -> Result<String, XPathException> {
        match (&self.value, self.result_type) {
            (ResultValue::String(string), kStringType) => Ok(string.clone()),
            _ => Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not a string.",
            )),
        }
    }

    // cpp: xpath_result.cc XPathResult::booleanValue.
    pub fn booleanValue(&self) -> Result<bool, XPathException> {
        match (&self.value, self.result_type) {
            (ResultValue::Boolean(value), kBooleanType) => Ok(*value),
            _ => Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not a boolean.",
            )),
        }
    }

    // cpp: xpath_result.cc XPathResult::singleNodeValue: FirstNode for
    // FIRST_ORDERED_NODE_TYPE, AnyNode for ANY_UNORDERED_NODE_TYPE.
    pub fn singleNodeValue(&self) -> Result<Option<XPathResultNode>, XPathException> {
        if self.result_type != kAnyUnorderedNodeType && self.result_type != kFirstOrderedNodeType {
            return Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not a single node.",
            ));
        }
        Ok(self.NodeSet().first().cloned())
    }

    // cpp: xpath_result.cc XPathResult::invalidIteratorState.
    pub fn invalidIteratorState(&self, document: &PersistentDocument) -> bool {
        if self.result_type != kUnorderedNodeIteratorType && self.result_type != kOrderedNodeIteratorType {
            return false;
        }
        document.DomTreeVersion() != self.dom_tree_version
    }

    // cpp: xpath_result.cc XPathResult::snapshotLength.
    pub fn snapshotLength(&self) -> Result<u32, XPathException> {
        if self.result_type != kUnorderedNodeSnapshotType && self.result_type != kOrderedNodeSnapshotType {
            return Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not a snapshot.",
            ));
        }
        Ok(self.NodeSet().len() as u32)
    }

    // cpp: xpath_result.cc XPathResult::iterateNext.
    pub fn iterateNext(&mut self, document: &PersistentDocument) -> Result<Option<XPathResultNode>, XPathException> {
        if self.result_type != kUnorderedNodeIteratorType && self.result_type != kOrderedNodeIteratorType {
            return Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not an iterator.",
            ));
        }
        if self.invalidIteratorState(document) {
            return Err(XPathException::new(
                XPathExceptionCode::kInvalidStateError,
                "The document has mutated since the result was returned.",
            ));
        }
        if self.node_set_position + 1 > self.node_set.len() {
            return Ok(None);
        }
        let node = self.node_set[self.node_set_position].clone();
        self.node_set_position += 1;
        Ok(Some(node))
    }

    // cpp: xpath_result.cc XPathResult::snapshotItem.
    pub fn snapshotItem(&self, index: u32) -> Result<Option<XPathResultNode>, XPathException> {
        if self.result_type != kUnorderedNodeSnapshotType && self.result_type != kOrderedNodeSnapshotType {
            return Err(XPathException::new(
                XPathExceptionCode::kTypeError,
                "The result type is not a snapshot.",
            ));
        }
        Ok(self.NodeSet().get(index as usize).cloned())
    }
}
