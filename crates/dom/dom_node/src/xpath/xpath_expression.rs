//! Blink core/xml/xpath_expression.cc (XPathExpression::CreateExpression
//! and evaluate) with the context-node check of xpath_evaluator.cc.

use std::cell::Cell;

use crate::persistent_document::{DOMAttribute, PersistentDocument};

use super::xpath_expression_node::{EvaluationContext, Expression};
use super::xpath_parser::{NamespaceResolver, ParseStatement};
use super::xpath_result::{kAnyType, PendingResult, XPathResult};
use super::xpath_util::{IsValidContextNode, XPathException, XPathExceptionCode, XPathNode, XPathTree};

/// XPathExpression (xpath_expression.h): the parsed top expression.
pub struct XPathExpression {
    top_expression: Expression,
}

/// A context node of the XPath API: a node of the arena, an attached Attr
/// (its element and attribute index) or a detached Attr (its name and
/// standalone value).
#[derive(Clone, Copy)]
pub enum XPathContextNode<'a> {
    Node(usize),
    Attribute { element: usize, index: usize },
    StandaloneAttribute(&'a DOMAttribute),
}

impl XPathExpression {
    // cpp: xpath_expression.cc XPathExpression::CreateExpression: the
    // statement parsed with `resolver` (V8XPathNSResolver, null when none).
    pub fn CreateExpression(
        expression: &str,
        resolver: Option<NamespaceResolver<'_>>,
    ) -> Result<Self, XPathException> {
        Ok(Self {
            top_expression: ParseStatement(expression, resolver)?,
        })
    }

    /// The XPathTree and XPathNode of `context_node`.
    fn Tree<'a>(document: &'a PersistentDocument, context_node: XPathContextNode<'a>) -> (XPathTree<'a>, XPathNode) {
        let mut tree = XPathTree::new(document);
        let node = match context_node {
            XPathContextNode::Node(index) => XPathNode::Node(index),
            XPathContextNode::Attribute { element, index } => XPathNode::Attribute { element, index },
            XPathContextNode::StandaloneAttribute(attribute) => {
                tree.standalone = Some(attribute);
                XPathNode::StandaloneAttribute
            }
        };
        (tree, node)
    }

    /// xpath::IsValidContextNode with the NotSupportedError
    /// XPathEvaluator::evaluate and XPathExpression::evaluate throw.
    pub fn CheckContextNode(
        document: &PersistentDocument,
        context_node: XPathContextNode<'_>,
    ) -> Result<(), XPathException> {
        let (tree, node) = Self::Tree(document, context_node);
        if !IsValidContextNode(&tree, node) {
            return Err(XPathException::new(
                XPathExceptionCode::kNotSupportedError,
                format!(
                    "The node provided is '{}', which is not a valid context node type.",
                    tree.NodeName(node)
                ),
            ));
        }
        Ok(())
    }

    // cpp: xpath_expression.cc XPathExpression::evaluate.
    pub fn evaluate(
        &self,
        document: &PersistentDocument,
        context_node: XPathContextNode<'_>,
        r#type: u16,
    ) -> Result<XPathResult, XPathException> {
        Self::CheckContextNode(document, context_node)?;
        let (tree, node) = Self::Tree(document, context_node);

        let had_type_conversion_error = Cell::new(false);
        let mut evaluation_context = EvaluationContext::new(tree, node, &had_type_conversion_error);
        let value = self.top_expression.Evaluate(&mut evaluation_context);
        let mut result = PendingResult::new(&evaluation_context, value);

        if had_type_conversion_error.get() {
            // It is not specified what to do if type conversion fails while
            // evaluating an expression.
            return Err(XPathException::new(
                XPathExceptionCode::kSyntaxError,
                "Type conversion failed while evaluating the expression.",
            ));
        }

        if r#type != kAnyType {
            result.ConvertTo(r#type, &tree)?;
        }
        Ok(result.Finish(&tree))
    }
}
