//! Blink core/xml/xpath_predicate.cc: Number, StringExpression, Negative,
//! NumericOp, EqTestOp, LogicalOp, Union and Predicate.

use std::collections::HashSet;

use super::xpath_expression_node::{EvaluationContext, Expression, ExpressionKind};
use super::xpath_util::StringValue;
use super::xpath_value::{Value, ValueType};

/// NumericOp::Opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumericOpcode {
    kOP_Add,
    kOP_Sub,
    kOP_Mul,
    kOP_Div,
    kOP_Mod,
}

/// EqTestOp::Opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqTestOpcode {
    kOpcodeEqual,
    kOpcodeNotEqual,
    kOpcodeGreaterThan,
    kOpcodeLessThan,
    kOpcodeGreaterOrEqual,
    kOpcodeLessOrEqual,
}

/// LogicalOp::Opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicalOpcode {
    kOP_And,
    kOP_Or,
}

/// Number::Number.
pub fn NewNumber(value: f64) -> Expression {
    Expression::new(ExpressionKind::Number(value))
}

/// StringExpression::StringExpression.
pub fn NewStringExpression(value: String) -> Expression {
    Expression::new(ExpressionKind::StringExpression(value))
}

/// Negative: `-` UnaryExpr.
pub fn NewNegative(operand: Expression) -> Expression {
    let mut expression = Expression::new(ExpressionKind::Negative);
    expression.AddSubExpression(operand);
    expression
}

// cpp: xpath_predicate.cc NumericOp::NumericOp / EqTestOp / LogicalOp.
fn Binary(kind: ExpressionKind, lhs: Expression, rhs: Expression) -> Expression {
    let mut expression = Expression::new(kind);
    expression.AddSubExpression(lhs);
    expression.AddSubExpression(rhs);
    expression
}

pub fn NewNumericOp(opcode: NumericOpcode, lhs: Expression, rhs: Expression) -> Expression {
    Binary(ExpressionKind::NumericOp(opcode), lhs, rhs)
}

pub fn NewEqTestOp(opcode: EqTestOpcode, lhs: Expression, rhs: Expression) -> Expression {
    Binary(ExpressionKind::EqTestOp(opcode), lhs, rhs)
}

pub fn NewLogicalOp(opcode: LogicalOpcode, lhs: Expression, rhs: Expression) -> Expression {
    Binary(ExpressionKind::LogicalOp(opcode), lhs, rhs)
}

/// Union: `UnionExpr '|' PathExpr` (AddSubExpression of both sides).
pub fn NewUnion(lhs: Expression, rhs: Expression) -> Expression {
    Binary(ExpressionKind::Union, lhs, rhs)
}

// cpp: xpath_predicate.cc Negative::Evaluate.
pub(crate) fn EvaluateNegative(expression: &Expression, context: &mut EvaluationContext<'_>) -> Value {
    let p = expression.SubExpr(0).Evaluate(context);
    Value::Number(-p.ToNumber(&context.tree))
}

// cpp: xpath_predicate.cc NumericOp::Evaluate.
pub(crate) fn EvaluateNumericOp(
    expression: &Expression,
    opcode: NumericOpcode,
    context: &mut EvaluationContext<'_>,
) -> Value {
    let mut cloned_context = *context;
    let lhs = expression.SubExpr(0).Evaluate(context);
    let rhs = expression.SubExpr(1).Evaluate(&mut cloned_context);
    let left_val = lhs.ToNumber(&context.tree);
    let right_val = rhs.ToNumber(&context.tree);
    Value::Number(match opcode {
        NumericOpcode::kOP_Add => left_val + right_val,
        NumericOpcode::kOP_Sub => left_val - right_val,
        NumericOpcode::kOP_Mul => left_val * right_val,
        NumericOpcode::kOP_Div => left_val / right_val,
        // fmod: the result has the sign of the dividend (Rust's % on f64).
        NumericOpcode::kOP_Mod => left_val % right_val,
    })
}

// cpp: xpath_predicate.cc EqTestOp::Compare.
fn Compare(opcode: EqTestOpcode, context: &EvaluationContext<'_>, lhs: &Value, rhs: &Value) -> bool {
    let tree = &context.tree;
    let flag = Some(context.had_type_conversion_error);
    if lhs.IsNodeSet() {
        let lhs_set = lhs.ToNodeSet(flag);
        if rhs.IsNodeSet() {
            // If both objects to be compared are node-sets, then the
            // comparison will be true if and only if there is a node in the
            // first node-set and a node in the second node-set such that the
            // result of performing the comparison on the string-values of the
            // two nodes is true.
            let rhs_set = rhs.ToNodeSet(flag);
            for &left_node in lhs_set {
                for &right_node in rhs_set {
                    if Compare(
                        opcode,
                        context,
                        &Value::String(StringValue(tree, left_node)),
                        &Value::String(StringValue(tree, right_node)),
                    ) {
                        return true;
                    }
                }
            }
            return false;
        }
        if rhs.IsNumber() {
            // A node-set and a number: true if there is a node whose
            // string-value converted with number() compares true.
            for &left_node in lhs_set {
                let number = Value::String(StringValue(tree, left_node)).ToNumber(tree);
                if Compare(opcode, context, &Value::Number(number), rhs) {
                    return true;
                }
            }
            return false;
        }
        if rhs.IsString() {
            // A node-set and a string: true if there is a node whose
            // string-value compares true with the string.
            for &left_node in lhs_set {
                if Compare(opcode, context, &Value::String(StringValue(tree, left_node)), rhs) {
                    return true;
                }
            }
            return false;
        }
        // A node-set and a boolean: compare the boolean with boolean() of
        // the node-set.
        return Compare(opcode, context, &Value::Boolean(lhs.ToBoolean()), rhs);
    }
    if rhs.IsNodeSet() {
        let rhs_set = rhs.ToNodeSet(flag);
        if lhs.IsNumber() {
            for &right_node in rhs_set {
                let number = Value::String(StringValue(tree, right_node)).ToNumber(tree);
                if Compare(opcode, context, lhs, &Value::Number(number)) {
                    return true;
                }
            }
            return false;
        }
        if lhs.IsString() {
            for &right_node in rhs_set {
                if Compare(opcode, context, lhs, &Value::String(StringValue(tree, right_node))) {
                    return true;
                }
            }
            return false;
        }
        return Compare(opcode, context, lhs, &Value::Boolean(rhs.ToBoolean()));
    }

    // Neither side is a NodeSet.
    match opcode {
        EqTestOpcode::kOpcodeEqual | EqTestOpcode::kOpcodeNotEqual => {
            let equal = if lhs.IsBoolean() || rhs.IsBoolean() {
                lhs.ToBoolean() == rhs.ToBoolean()
            } else if lhs.IsNumber() || rhs.IsNumber() {
                lhs.ToNumber(tree) == rhs.ToNumber(tree)
            } else {
                lhs.ToString(tree) == rhs.ToString(tree)
            };
            if opcode == EqTestOpcode::kOpcodeEqual {
                equal
            } else {
                !equal
            }
        }
        EqTestOpcode::kOpcodeGreaterThan => lhs.ToNumber(tree) > rhs.ToNumber(tree),
        EqTestOpcode::kOpcodeGreaterOrEqual => lhs.ToNumber(tree) >= rhs.ToNumber(tree),
        EqTestOpcode::kOpcodeLessThan => lhs.ToNumber(tree) < rhs.ToNumber(tree),
        EqTestOpcode::kOpcodeLessOrEqual => lhs.ToNumber(tree) <= rhs.ToNumber(tree),
    }
}

// cpp: xpath_predicate.cc EqTestOp::Evaluate.
pub(crate) fn EvaluateEqTestOp(
    expression: &Expression,
    opcode: EqTestOpcode,
    context: &mut EvaluationContext<'_>,
) -> Value {
    let mut cloned_context = *context;
    let lhs = expression.SubExpr(0).Evaluate(context);
    let rhs = expression.SubExpr(1).Evaluate(&mut cloned_context);
    Value::Boolean(Compare(opcode, context, &lhs, &rhs))
}

// cpp: xpath_predicate.cc LogicalOp::Evaluate. Short-circuit evaluation is
// required by https://www.w3.org/TR/xpath.
pub(crate) fn EvaluateLogicalOp(
    expression: &Expression,
    opcode: LogicalOpcode,
    context: &mut EvaluationContext<'_>,
) -> Value {
    let mut cloned_context = *context;
    let lhs = expression.SubExpr(0).Evaluate(context);
    let lhs_bool = lhs.ToBoolean();
    // LogicalOp::ShortCircuitOn.
    let short_circuit_on = opcode != LogicalOpcode::kOP_And;
    if lhs_bool == short_circuit_on {
        return Value::Boolean(lhs_bool);
    }
    Value::Boolean(expression.SubExpr(1).Evaluate(&mut cloned_context).ToBoolean())
}

// cpp: xpath_predicate.cc Union::Evaluate.
pub(crate) fn EvaluateUnion(expression: &Expression, context: &mut EvaluationContext<'_>) -> Value {
    // SubExpr(0)->Evaluate() can change the context node, but SubExpr(1)
    // should start with the current context node.
    let mut cloned_context = *context;
    let mut lhs_result = expression.SubExpr(0).Evaluate(context);
    let rhs = expression.SubExpr(1).Evaluate(&mut cloned_context);

    let result_set = lhs_result.ModifiableNodeSet(context.had_type_conversion_error);
    let rhs_nodes = rhs.ToNodeSet(Some(cloned_context.had_type_conversion_error));

    let mut nodes: HashSet<_> = result_set.iter().copied().collect();
    for &node in rhs_nodes {
        if nodes.insert(node) {
            result_set.Append(node);
        }
    }
    // It is also possible to use merge sort to avoid making the result
    // unsorted; but this would waste the time in cases when order is not
    // important.
    result_set.MarkSorted(false);
    lhs_result
}

/// xpath::Predicate.
pub struct Predicate {
    expr: Expression,
}

impl Predicate {
    pub fn new(expr: Expression) -> Self {
        Self { expr }
    }

    pub fn IsContextPositionSensitive(&self) -> bool {
        self.expr.IsContextPositionSensitive() || self.expr.ResultType() == ValueType::kNumberValue
    }

    pub fn IsContextSizeSensitive(&self) -> bool {
        self.expr.IsContextSizeSensitive()
    }

    // cpp: xpath_predicate.cc Predicate::Evaluate.
    pub fn Evaluate(&self, context: &mut EvaluationContext<'_>) -> bool {
        // Apply a cloned context because position() requires the current
        // context node.
        let mut cloned_context = *context;
        let result = self.expr.Evaluate(&mut cloned_context);

        // foo[3] means foo[position()=3]: EqTestOp(kOpcodeEqual,
        // position(), Number(result)) evaluated in `context`, a comparison
        // of two numbers.
        if let Value::Number(number) = result {
            return context.position as f64 == number;
        }
        result.ToBoolean()
    }
}
