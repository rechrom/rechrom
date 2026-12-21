//! XPath 1.0 (Blink core/xml xpath_*.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the DOM-side engine behind
//! document.evaluate, XPathEvaluator, XPathExpression and XPathResult.
//!
//! One module per Blink file. The bison grammar (xpath_grammar.y) is the
//! hand-written recursive-descent parser of `xpath_parser`, which builds the
//! same parse tree (with LocationPath::AppendStep / InsertFirstStep's
//! OptimizeStepPair and Step::Optimize) over Blink's hand-written tokenizer.
//!
//! Nodes are the Document arena's indices (`XPathNode::Node`); an Attr is
//! its element and attribute index (`XPathNode::Attribute`, Blink's
//! Element::EnsureAttr identity during one evaluation), or the detached Attr
//! the caller passed as the context node (`XPathNode::StandaloneAttribute`).
//! The finished XPathResult names nodes by id (`XPathResultNode`), which
//! the bindings turn into node and Attr wrappers.

pub mod xpath_expression;
pub mod xpath_expression_node;
pub mod xpath_functions;
pub mod xpath_node_set;
pub mod xpath_parser;
pub mod xpath_path;
pub mod xpath_predicate;
pub mod xpath_result;
pub mod xpath_step;
pub mod xpath_util;
pub mod xpath_value;
pub mod xpath_variable_reference;

pub use xpath_expression::{XPathContextNode, XPathExpression};
pub use xpath_result::{XPathResult, XPathResultNode};
pub use xpath_util::{XPathException, XPathExceptionCode, XPathNode, XPathTree};
