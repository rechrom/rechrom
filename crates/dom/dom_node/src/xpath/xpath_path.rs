//! Blink core/xml/xpath_path.cc: Filter, LocationPath and Path.

use std::collections::HashSet;

use super::xpath_expression_node::{EvaluationContext, Expression, ExpressionKind};
use super::xpath_node_set::NodeSet;
use super::xpath_predicate::Predicate;
use super::xpath_step::{Axis, OptimizeStepPair, Step};
use super::xpath_util::{kDocumentNode, XPathNode};
use super::xpath_value::Value;

/// xpath::Filter: a PrimaryExpr with a PredicateList.
pub struct Filter {
    expr: Expression,
    predicates: Vec<Predicate>,
}

// cpp: xpath_path.cc Filter::Filter.
pub fn NewFilter(expr: Expression, predicates: Vec<Predicate>) -> Expression {
    let node_sensitive = expr.IsContextNodeSensitive();
    let position_sensitive = expr.IsContextPositionSensitive();
    let size_sensitive = expr.IsContextSizeSensitive();
    let mut filter = Expression::new(ExpressionKind::Filter(Box::new(Filter { expr, predicates })));
    filter.SetIsContextNodeSensitive(node_sensitive);
    filter.SetIsContextPositionSensitive(position_sensitive);
    filter.SetIsContextSizeSensitive(size_sensitive);
    filter
}

impl Filter {
    // cpp: xpath_path.cc Filter::Evaluate.
    pub(crate) fn Evaluate(&self, evaluation_context: &mut EvaluationContext<'_>) -> Value {
        let mut v = self.expr.Evaluate(evaluation_context);

        let mut nodes = std::mem::take(v.ModifiableNodeSet(evaluation_context.had_type_conversion_error));
        nodes.Sort(&evaluation_context.tree);

        for predicate in &self.predicates {
            let mut new_nodes = NodeSet::new();
            evaluation_context.size = nodes.size();
            evaluation_context.position = 0;

            for &node in &nodes {
                evaluation_context.node = node;
                evaluation_context.position += 1;
                if predicate.Evaluate(evaluation_context) {
                    new_nodes.Append(node);
                }
            }
            nodes.Swap(&mut new_nodes);
        }
        *v.ModifiableNodeSet(evaluation_context.had_type_conversion_error) = nodes;
        v
    }
}

/// xpath::LocationPath.
pub struct LocationPath {
    steps: Vec<Step>,
    absolute: bool,
}

impl Default for LocationPath {
    fn default() -> Self {
        Self::new()
    }
}

impl LocationPath {
    pub fn new() -> Self {
        Self {
            steps: Vec::new(),
            absolute: false,
        }
    }

    /// LocationPath::SetAbsolute. The expression's context-node
    /// sensitivity (`!absolute`) is set by [`Self::IntoExpression`].
    pub fn SetAbsolute(&mut self, value: bool) {
        self.absolute = value;
    }

    /// The LocationPath as an expression: LocationPath::LocationPath sets
    /// SetIsContextNodeSensitive(true), SetAbsolute overrides it with
    /// `!absolute_`.
    pub fn IntoExpression(self) -> Expression {
        let absolute = self.absolute;
        let mut expression = Expression::new(ExpressionKind::LocationPath(Box::new(self)));
        expression.SetIsContextNodeSensitive(!absolute);
        expression
    }

    // cpp: xpath_path.cc LocationPath::Evaluate(EvaluationContext&).
    pub(crate) fn Evaluate(&self, evaluation_context: &mut EvaluationContext<'_>) -> Value {
        let mut cloned_context = *evaluation_context;
        let tree = evaluation_context.tree;
        // http://www.w3.org/TR/xpath/ Section 2, Location Paths: "/ selects
        // the document root (which is always the parent of the document
        // element)"; "A / by itself selects the root node of the document
        // containing the context node." In the case of a tree that is
        // detached from the document, we violate the spec and treat / as
        // the root node of the detached tree (Firefox compatibility).
        let mut context = evaluation_context.node;
        if self.absolute && tree.NodeType(context) != kDocumentNode {
            context = match context {
                XPathNode::Node(index) => {
                    if tree.IsConnected(context) && !tree.IsInShadowTree(context) {
                        XPathNode::Node(tree.DocumentOf(context))
                    } else {
                        XPathNode::Node(tree.HighestAncestorOrSelf(index))
                    }
                }
                // An Attr has no parentNode: it is its own highest ancestor.
                attr => attr,
            };
        }

        let mut nodes = NodeSet::new();
        nodes.Append(context);
        self.EvaluateNodes(&mut cloned_context, &mut nodes);
        Value::NodeSet(nodes)
    }

    // cpp: xpath_path.cc LocationPath::Evaluate(EvaluationContext&,
    // NodeSet&): `nodes` is an input/output parameter.
    pub(crate) fn EvaluateNodes(&self, context: &mut EvaluationContext<'_>, nodes: &mut NodeSet) {
        let mut result_is_sorted = nodes.IsSorted();

        for step in &self.steps {
            let mut new_nodes = NodeSet::new();
            let mut new_nodes_set: HashSet<XPathNode> = HashSet::new();

            let axis = step.GetAxis();
            let need_to_check_for_duplicate_nodes = !nodes.SubtreesAreDisjoint()
                || (axis != Axis::kChildAxis
                    && axis != Axis::kSelfAxis
                    && axis != Axis::kDescendantAxis
                    && axis != Axis::kDescendantOrSelfAxis
                    && axis != Axis::kAttributeAxis);

            if need_to_check_for_duplicate_nodes {
                result_is_sorted = false;
            }

            // This is a simplified check that can be improved to handle more
            // cases.
            if nodes.SubtreesAreDisjoint() && (axis == Axis::kChildAxis || axis == Axis::kSelfAxis) {
                new_nodes.MarkSubtreesDisjoint(true);
            }

            for &input_node in nodes.iter() {
                let mut matches = NodeSet::new();
                step.Evaluate(context, input_node, &mut matches);

                if !matches.IsSorted() {
                    result_is_sorted = false;
                }

                for &node in &matches {
                    if !need_to_check_for_duplicate_nodes || new_nodes_set.insert(node) {
                        new_nodes.Append(node);
                    }
                }
            }

            nodes.Swap(&mut new_nodes);
        }

        nodes.MarkSorted(result_is_sorted);
    }

    // cpp: xpath_path.cc LocationPath::AppendStep.
    pub fn AppendStep(&mut self, mut step: Step) {
        if let Some(last) = self.steps.last_mut() {
            if OptimizeStepPair(last, &mut step) {
                return;
            }
        }
        step.Optimize();
        self.steps.push(step);
    }

    // cpp: xpath_path.cc LocationPath::InsertFirstStep.
    pub fn InsertFirstStep(&mut self, mut step: Step) {
        if let Some(first) = self.steps.first_mut() {
            if OptimizeStepPair(&mut step, first) {
                self.steps[0] = step;
                return;
            }
        }
        step.Optimize();
        self.steps.insert(0, step);
    }
}

/// xpath::Path: `FilterExpr '/' RelativeLocationPath` (and `//`).
pub struct Path {
    filter: Expression,
    path: LocationPath,
}

// cpp: xpath_path.cc Path::Path.
pub fn NewPath(filter: Expression, path: LocationPath) -> Expression {
    let node_sensitive = filter.IsContextNodeSensitive();
    let position_sensitive = filter.IsContextPositionSensitive();
    let size_sensitive = filter.IsContextSizeSensitive();
    let mut expression = Expression::new(ExpressionKind::Path(Box::new(Path { filter, path })));
    expression.SetIsContextNodeSensitive(node_sensitive);
    expression.SetIsContextPositionSensitive(position_sensitive);
    expression.SetIsContextSizeSensitive(size_sensitive);
    expression
}

impl Path {
    // cpp: xpath_path.cc Path::Evaluate.
    pub(crate) fn Evaluate(&self, context: &mut EvaluationContext<'_>) -> Value {
        let mut v = self.filter.Evaluate(context);
        let mut nodes = std::mem::take(v.ModifiableNodeSet(context.had_type_conversion_error));
        self.path.EvaluateNodes(context, &mut nodes);
        *v.ModifiableNodeSet(context.had_type_conversion_error) = nodes;
        v
    }
}
