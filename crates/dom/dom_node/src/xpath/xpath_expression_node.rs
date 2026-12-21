//! Blink core/xml/xpath_expression_node.cc: EvaluationContext and the
//! Expression base (its sub-expressions and the context sensitivity facts
//! Step::Optimize reads). Blink's Expression subclasses are the variants of
//! [`ExpressionKind`]; each one's Evaluate lives in the module of its Blink
//! file (xpath_predicate, xpath_path, xpath_functions,
//! xpath_variable_reference).

use std::cell::Cell;

use super::xpath_functions::FunctionKind;
use super::xpath_path::{Filter, LocationPath, Path};
use super::xpath_predicate::{EqTestOpcode, LogicalOpcode, NumericOpcode};
use super::xpath_util::{XPathNode, XPathTree};
use super::xpath_value::{Value, ValueType};

/// xpath::EvaluationContext. Copying it is Blink's `EvaluationContext
/// cloned_context = context`; the type conversion error flag is shared.
#[derive(Clone, Copy)]
pub struct EvaluationContext<'a> {
    pub tree: XPathTree<'a>,
    pub node: XPathNode,
    pub size: usize,
    pub position: usize,
    pub had_type_conversion_error: &'a Cell<bool>,
}

impl<'a> EvaluationContext<'a> {
    // cpp: xpath_expression_node.cc EvaluationContext::EvaluationContext.
    pub fn new(tree: XPathTree<'a>, node: XPathNode, had_type_conversion_error: &'a Cell<bool>) -> Self {
        Self {
            tree,
            node,
            size: 1,
            position: 1,
            had_type_conversion_error,
        }
    }
}

/// The Expression subclasses.
pub enum ExpressionKind {
    /// xpath_predicate.h Number.
    Number(f64),
    /// xpath_predicate.h StringExpression.
    StringExpression(String),
    /// xpath_predicate.h Negative (one sub-expression).
    Negative,
    /// xpath_predicate.h NumericOp (two sub-expressions).
    NumericOp(NumericOpcode),
    /// xpath_predicate.h EqTestOp (two sub-expressions).
    EqTestOp(EqTestOpcode),
    /// xpath_predicate.h LogicalOp (two sub-expressions).
    LogicalOp(LogicalOpcode),
    /// xpath_predicate.h Union (two sub-expressions).
    Union,
    /// xpath_path.h Filter.
    Filter(Box<Filter>),
    /// xpath_path.h LocationPath.
    LocationPath(Box<LocationPath>),
    /// xpath_path.h Path.
    Path(Box<Path>),
    /// xpath_variable_reference.h VariableReference.
    VariableReference(String),
    /// xpath_functions.h Function (its arguments are the sub-expressions)
    /// and its name.
    Function(FunctionKind, String),
}

/// xpath::Expression.
pub struct Expression {
    pub(crate) kind: ExpressionKind,
    sub_expressions: Vec<Expression>,
    // Evaluation details that can be used for optimization.
    is_context_node_sensitive: bool,
    is_context_position_sensitive: bool,
    is_context_size_sensitive: bool,
}

impl Expression {
    pub(crate) fn new(kind: ExpressionKind) -> Self {
        Self {
            kind,
            sub_expressions: Vec::new(),
            is_context_node_sensitive: false,
            is_context_position_sensitive: false,
            is_context_size_sensitive: false,
        }
    }

    pub(crate) fn AddSubExpression(&mut self, expr: Expression) {
        self.is_context_node_sensitive |= expr.is_context_node_sensitive;
        self.is_context_position_sensitive |= expr.is_context_position_sensitive;
        self.is_context_size_sensitive |= expr.is_context_size_sensitive;
        self.sub_expressions.push(expr);
    }

    pub fn IsContextNodeSensitive(&self) -> bool {
        self.is_context_node_sensitive
    }
    pub fn IsContextPositionSensitive(&self) -> bool {
        self.is_context_position_sensitive
    }
    pub fn IsContextSizeSensitive(&self) -> bool {
        self.is_context_size_sensitive
    }
    pub(crate) fn SetIsContextNodeSensitive(&mut self, value: bool) {
        self.is_context_node_sensitive = value;
    }
    pub(crate) fn SetIsContextPositionSensitive(&mut self, value: bool) {
        self.is_context_position_sensitive = value;
    }
    pub(crate) fn SetIsContextSizeSensitive(&mut self, value: bool) {
        self.is_context_size_sensitive = value;
    }

    pub(crate) fn SubExprCount(&self) -> usize {
        self.sub_expressions.len()
    }
    pub(crate) fn SubExpr(&self, index: usize) -> &Expression {
        &self.sub_expressions[index]
    }

    /// Expression::ResultType.
    pub fn ResultType(&self) -> ValueType {
        match &self.kind {
            ExpressionKind::Number(_)
            | ExpressionKind::Negative
            | ExpressionKind::NumericOp(_) => ValueType::kNumberValue,
            ExpressionKind::StringExpression(_) => ValueType::kStringValue,
            ExpressionKind::EqTestOp(_) | ExpressionKind::LogicalOp(_) => ValueType::kBooleanValue,
            ExpressionKind::Union
            | ExpressionKind::Filter(_)
            | ExpressionKind::LocationPath(_)
            | ExpressionKind::Path(_) => ValueType::kNodeSetValue,
            // xpath_variable_reference.h has NOTREACHED() (a predicate
            // `[$x]` asks); the reference evaluates to "" (no bindings), so
            // answer the type of that value instead of crashing.
            ExpressionKind::VariableReference(_) => ValueType::kStringValue,
            ExpressionKind::Function(kind, _) => kind.ResultType(),
        }
    }

    /// Expression::Evaluate (virtual).
    pub fn Evaluate(&self, context: &mut EvaluationContext<'_>) -> Value {
        match &self.kind {
            ExpressionKind::Number(value) => Value::Number(*value),
            ExpressionKind::StringExpression(value) => Value::String(value.clone()),
            ExpressionKind::Negative => super::xpath_predicate::EvaluateNegative(self, context),
            ExpressionKind::NumericOp(opcode) => {
                super::xpath_predicate::EvaluateNumericOp(self, *opcode, context)
            }
            ExpressionKind::EqTestOp(opcode) => {
                super::xpath_predicate::EvaluateEqTestOp(self, *opcode, context)
            }
            ExpressionKind::LogicalOp(opcode) => {
                super::xpath_predicate::EvaluateLogicalOp(self, *opcode, context)
            }
            ExpressionKind::Union => super::xpath_predicate::EvaluateUnion(self, context),
            ExpressionKind::Filter(filter) => filter.Evaluate(context),
            ExpressionKind::LocationPath(path) => path.Evaluate(context),
            ExpressionKind::Path(path) => path.Evaluate(context),
            ExpressionKind::VariableReference(name) => {
                super::xpath_variable_reference::EvaluateVariableReference(name, context)
            }
            ExpressionKind::Function(kind, _) => {
                super::xpath_functions::EvaluateFunction(self, *kind, context)
            }
        }
    }
}
