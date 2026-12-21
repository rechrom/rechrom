//! Blink core/xml/xpath_variable_reference.cc. The DOM XPath API binds no
//! variables (EvaluationContext::variable_bindings is always empty), so a
//! reference evaluates to the empty string, as Blink's unknown-variable
//! branch does (crbug.com/1071243; the parser and this branch only count
//! WebFeature::kXPathMissingVariableParsed / ...Evaluated).

use super::xpath_expression_node::EvaluationContext;
use super::xpath_value::Value;

// cpp: xpath_variable_reference.cc VariableReference::Evaluate.
pub fn EvaluateVariableReference(_name: &str, _context: &mut EvaluationContext<'_>) -> Value {
    Value::String(String::new())
}
