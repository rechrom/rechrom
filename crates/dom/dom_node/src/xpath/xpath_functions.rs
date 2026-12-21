//! Blink core/xml/xpath_functions.cc: the XPath 1.0 core function library
//! (CreateFunction's table with its argument-count intervals and each
//! Fun* class's Evaluate).

use std::collections::HashSet;

use super::xpath_expression_node::{EvaluationContext, Expression, ExpressionKind};
use super::xpath_node_set::NodeSet;
use super::xpath_util::{
    kAttributeNode, kElementNode, kProcessingInstructionNode, IsXMLSpace, SimplifyWhiteSpace,
    StringValue, XPathNode, XPathTree, XML_NAMESPACE_URI,
};
use super::xpath_value::{StringToNumber, Value, ValueType};

/// The Function subclasses of xpath_functions.cc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionKind {
    FunLast,
    FunPosition,
    FunCount,
    FunId,
    FunLocalName,
    FunNamespaceURI,
    FunName,
    FunString,
    FunConcat,
    FunStartsWith,
    FunContains,
    FunSubstringBefore,
    FunSubstringAfter,
    FunSubstring,
    FunStringLength,
    FunNormalizeSpace,
    FunTranslate,
    FunBoolean,
    FunNot,
    FunTrue,
    FunFalse,
    FunLang,
    FunNumber,
    FunSum,
    FunFloor,
    FunCeiling,
    FunRound,
}

impl FunctionKind {
    /// Each class's ResultType.
    pub fn ResultType(self) -> ValueType {
        use FunctionKind::*;
        match self {
            FunLast | FunPosition | FunCount | FunStringLength | FunNumber | FunSum | FunFloor
            | FunCeiling | FunRound => ValueType::kNumberValue,
            FunId => ValueType::kNodeSetValue,
            FunLocalName | FunNamespaceURI | FunName | FunString | FunConcat
            | FunSubstringBefore | FunSubstringAfter | FunSubstring | FunNormalizeSpace
            | FunTranslate => ValueType::kStringValue,
            FunStartsWith | FunContains | FunBoolean | FunNot | FunTrue | FunFalse | FunLang => {
                ValueType::kBooleanValue
            }
        }
    }
}

/// Interval::kInf.
const kInf: i32 = -1;

/// xpath_functions.cc Interval.
#[derive(Clone, Copy)]
struct Interval {
    min: i32,
    max: i32,
}

impl Interval {
    const fn Exactly(value: i32) -> Self {
        Self { min: value, max: value }
    }
    const fn Between(min: i32, max: i32) -> Self {
        Self { min, max }
    }
    fn Contains(self, value: i32) -> bool {
        if self.min == kInf && self.max == kInf {
            return true;
        }
        if self.min == kInf {
            return value <= self.max;
        }
        if self.max == kInf {
            return value >= self.min;
        }
        value >= self.min && value <= self.max
    }
}

// cpp: xpath_functions.cc CreateFunctionMap.
fn FunctionRec(name: &str) -> Option<(FunctionKind, Interval)> {
    use FunctionKind::*;
    Some(match name {
        "boolean" => (FunBoolean, Interval::Exactly(1)),
        "ceiling" => (FunCeiling, Interval::Exactly(1)),
        "concat" => (FunConcat, Interval::Between(2, kInf)),
        "contains" => (FunContains, Interval::Exactly(2)),
        "count" => (FunCount, Interval::Exactly(1)),
        "false" => (FunFalse, Interval::Exactly(0)),
        "floor" => (FunFloor, Interval::Exactly(1)),
        "id" => (FunId, Interval::Exactly(1)),
        "lang" => (FunLang, Interval::Exactly(1)),
        "last" => (FunLast, Interval::Exactly(0)),
        "local-name" => (FunLocalName, Interval::Between(0, 1)),
        "name" => (FunName, Interval::Between(0, 1)),
        "namespace-uri" => (FunNamespaceURI, Interval::Between(0, 1)),
        "normalize-space" => (FunNormalizeSpace, Interval::Between(0, 1)),
        "not" => (FunNot, Interval::Exactly(1)),
        "number" => (FunNumber, Interval::Between(0, 1)),
        "position" => (FunPosition, Interval::Exactly(0)),
        "round" => (FunRound, Interval::Exactly(1)),
        "starts-with" => (FunStartsWith, Interval::Exactly(2)),
        "string" => (FunString, Interval::Between(0, 1)),
        "string-length" => (FunStringLength, Interval::Between(0, 1)),
        "substring" => (FunSubstring, Interval::Between(2, 3)),
        "substring-after" => (FunSubstringAfter, Interval::Exactly(2)),
        "substring-before" => (FunSubstringBefore, Interval::Exactly(2)),
        "sum" => (FunSum, Interval::Exactly(1)),
        "translate" => (FunTranslate, Interval::Exactly(3)),
        "true" => (FunTrue, Interval::Exactly(0)),
        _ => return None,
    })
}

// cpp: xpath_functions.cc CreateFunction(name, args): `None` for an unknown
// function or a wrong argument count (the grammar's YYABORT).
pub fn CreateFunction(name: &str, args: Option<Vec<Expression>>) -> Option<Expression> {
    use FunctionKind::*;
    let (kind, interval) = FunctionRec(name)?;
    let count = args.as_ref().map_or(0, Vec::len);
    if !interval.Contains(count as i32) {
        return None;
    }
    // The factory: each class's constructor.
    let mut function = Expression::new(ExpressionKind::Function(kind, String::new()));
    match kind {
        FunLast => function.SetIsContextSizeSensitive(true),
        FunPosition => function.SetIsContextPositionSensitive(true),
        // These use the context node with no arguments (lang() always).
        FunLocalName | FunNamespaceURI | FunName | FunString | FunStringLength
        | FunNormalizeSpace | FunLang | FunNumber => function.SetIsContextNodeSensitive(true),
        _ => {}
    }
    // Function::SetArguments. CreateFunction calls it before SetName, so its
    // `name_ != "lang"` check sees the empty name: explicit arguments always
    // clear the context node sensitivity, lang()'s too.
    if let Some(args) = args {
        if !args.is_empty() {
            function.SetIsContextNodeSensitive(false);
        }
        for arg in args {
            function.AddSubExpression(arg);
        }
    }
    // Function::SetName.
    if let ExpressionKind::Function(_, function_name) = &mut function.kind {
        *function_name = name.to_owned();
    }
    Some(function)
}

/// Function::Arg.
fn Arg(function: &Expression, position: usize) -> &Expression {
    function.SubExpr(position)
}

fn ArgCount(function: &Expression) -> usize {
    function.SubExprCount()
}

// cpp: xpath_functions.cc IsWhitespace (FunId's separators).
fn IsWhitespace(c: u16) -> bool {
    c == b' ' as u16 || c == b'\n' as u16 || c == b'\r' as u16 || c == b'\t' as u16
}

// cpp: xpath_functions.cc ExpandedNameLocalPart: the DOM local name, except
// for processing instructions (their target). Blink does not support
// namespace nodes.
fn ExpandedNameLocalPart(tree: &XPathTree<'_>, node: XPathNode) -> String {
    match tree.NodeType(node) {
        kElementNode => tree.AsElement(node).map_or_else(String::new, |element| {
            tree.ElementLocalName(element).to_owned()
        }),
        kAttributeNode => tree
            .Attribute(node)
            .map_or_else(String::new, |attribute| attribute.local_name.clone()),
        kProcessingInstructionNode => tree.NodeName(node),
        _ => String::new(),
    }
}

// cpp: xpath_functions.cc ExpandedNamespaceURI.
fn ExpandedNamespaceURI(tree: &XPathTree<'_>, node: XPathNode) -> String {
    match tree.NodeType(node) {
        kElementNode => tree
            .AsElement(node)
            .and_then(|element| tree.ElementNamespaceURI(element))
            .unwrap_or_default(),
        kAttributeNode => tree
            .Attribute(node)
            .map_or_else(String::new, |attribute| attribute.namespace_uri.clone()),
        _ => String::new(),
    }
}

// cpp: xpath_functions.cc ExpandedName.
fn ExpandedName(tree: &XPathTree<'_>, node: XPathNode) -> String {
    let prefix = match tree.NodeType(node) {
        kElementNode => tree
            .AsElement(node)
            .map_or_else(String::new, |element| tree.ElementPrefix(element)),
        kAttributeNode => tree
            .Attribute(node)
            .map_or_else(String::new, |attribute| attribute.prefix.clone()),
        _ => String::new(),
    };
    let local = ExpandedNameLocalPart(tree, node);
    if prefix.is_empty() {
        local
    } else {
        format!("{prefix}:{local}")
    }
}

fn Units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

// cpp: xpath_functions.cc ComputeSubstringStartEnd: the 1-based start and
// end (exclusive) string indices for substring, all the positions [1,
// max_len] where start <= position < start + len.
fn ComputeSubstringStartEnd(start: f64, len: f64, max_len: f64) -> (usize, usize) {
    let end = start + len;
    if start.is_nan() || end.is_nan() {
        return (1, 1);
    }
    // Neither start nor end are NaN, but may still be +/- Inf.
    let clamped_start = start.clamp(1.0, max_len + 1.0);
    let clamped_end = end.clamp(clamped_start, max_len + 1.0);
    (clamped_start as usize, clamped_end as usize)
}

// cpp: xpath_functions.cc FunRound::Round.
pub fn Round(mut val: f64) -> f64 {
    if val.is_finite() {
        if val.is_sign_negative() && val >= -0.5 {
            val *= 0.0; // negative zero
        } else {
            val = (val + 0.5).floor();
        }
    }
    val
}

/// The string value of the context node (`Value(context.node).ToString()`).
fn ContextString(context: &EvaluationContext<'_>) -> String {
    StringValue(&context.tree, context.node)
}

/// The first node in document order of `a`'s node-set, for local-name(),
/// namespace-uri() and name() with an argument.
fn FirstNodeOfArgument(a: &Value, context: &EvaluationContext<'_>) -> Option<XPathNode> {
    a.ToNodeSet(Some(context.had_type_conversion_error)).FirstNode(&context.tree)
}

/// Each Fun* class's Evaluate.
pub(crate) fn EvaluateFunction(
    function: &Expression,
    kind: FunctionKind,
    context: &mut EvaluationContext<'_>,
) -> Value {
    use FunctionKind::*;
    let tree = context.tree;
    match kind {
        FunLast => Value::Number(context.size as f64),
        FunPosition => Value::Number(context.position as f64),
        FunId => {
            let a = Arg(function, 0).Evaluate(context);
            // A whitespace-separated list of IDs.
            let mut id_list = String::new();
            if a.IsNodeSet() {
                for &node in a.ToNodeSet(Some(context.had_type_conversion_error)) {
                    id_list.push_str(&StringValue(&tree, node));
                    id_list.push(' ');
                }
            } else {
                id_list.push_str(&a.ToString(&tree));
            }

            // Node::GetTreeScope of the context node (an Attr's is its
            // Document's).
            let scope = match context.node {
                XPathNode::Node(index) => index,
                node => tree.DocumentOf(node),
            };
            let mut result = NodeSet::new();
            let mut result_set = HashSet::new();

            let units = Units(&id_list);
            let length = units.len();
            let mut start_pos = 0;
            loop {
                while start_pos < length && IsWhitespace(units[start_pos]) {
                    start_pos += 1;
                }
                if start_pos == length {
                    break;
                }
                let mut end_pos = start_pos;
                while end_pos < length && !IsWhitespace(units[end_pos]) {
                    end_pos += 1;
                }
                // If there are several nodes with the same id, id() should
                // return the first one (as getElementById does).
                let id = String::from_utf16_lossy(&units[start_pos..end_pos]);
                if let Some(element) = tree.document.FindElementByIdInTreeScope(scope, &id) {
                    let node = XPathNode::Node(element);
                    if result_set.insert(node) {
                        result.Append(node);
                    }
                }
                start_pos = end_pos;
            }
            result.MarkSorted(false);
            Value::NodeSet(result)
        }
        FunLocalName | FunNamespaceURI | FunName => {
            let name_of = |node: XPathNode| match kind {
                FunLocalName => ExpandedNameLocalPart(&tree, node),
                FunNamespaceURI => ExpandedNamespaceURI(&tree, node),
                _ => ExpandedName(&tree, node),
            };
            if ArgCount(function) > 0 {
                let a = Arg(function, 0).Evaluate(context);
                if !a.IsNodeSet() {
                    return Value::String(String::new());
                }
                return Value::String(FirstNodeOfArgument(&a, context).map_or_else(String::new, name_of));
            }
            Value::String(name_of(context.node))
        }
        FunCount => {
            let a = Arg(function, 0).Evaluate(context);
            Value::Number(a.ToNodeSet(Some(context.had_type_conversion_error)).size() as f64)
        }
        FunString => {
            if ArgCount(function) == 0 {
                return Value::String(ContextString(context));
            }
            Value::String(Arg(function, 0).Evaluate(context).ToString(&tree))
        }
        FunConcat => {
            let mut result = String::new();
            for i in 0..ArgCount(function) {
                let mut cloned_context = *context;
                result.push_str(&Arg(function, i).Evaluate(&mut cloned_context).ToString(&tree));
            }
            Value::String(result)
        }
        FunStartsWith | FunContains | FunSubstringBefore | FunSubstringAfter => {
            let mut cloned_context = *context;
            let s1 = Arg(function, 0).Evaluate(context).ToString(&tree);
            let s2 = Arg(function, 1).Evaluate(&mut cloned_context).ToString(&tree);
            match kind {
                FunStartsWith => Value::Boolean(s2.is_empty() || s1.starts_with(&s2)),
                FunContains => Value::Boolean(s2.is_empty() || s1.contains(&s2)),
                FunSubstringBefore => {
                    if s2.is_empty() {
                        return Value::String(String::new());
                    }
                    Value::String(s1.find(&s2).map_or_else(String::new, |i| s1[..i].to_owned()))
                }
                _ => Value::String(
                    s1.find(&s2)
                        .map_or_else(String::new, |i| s1[i + s2.len()..].to_owned()),
                ),
            }
        }
        // substring(string, number pos, number? len): characters are
        // indexed from 1; numbers are doubles and substring works with
        // IEEE-754 infinity, NaN and XPath's round
        // (https://www.w3.org/TR/xpath/#function-substring).
        FunSubstring => {
            let mut cloned_context1 = *context;
            let mut cloned_context2 = *context;
            let source_string = Units(&Arg(function, 0).Evaluate(context).ToString(&tree));
            let pos = Round(Arg(function, 1).Evaluate(&mut cloned_context1).ToNumber(&tree));
            let len = if ArgCount(function) == 3 {
                Round(Arg(function, 2).Evaluate(&mut cloned_context2).ToNumber(&tree))
            } else {
                f64::INFINITY
            };
            let (first, second) = ComputeSubstringStartEnd(pos, len, source_string.len() as f64);
            if second <= first {
                return Value::String(String::new());
            }
            Value::String(String::from_utf16_lossy(&source_string[first - 1..second - 1]))
        }
        FunStringLength => {
            let string = if ArgCount(function) == 0 {
                ContextString(context)
            } else {
                Arg(function, 0).Evaluate(context).ToString(&tree)
            };
            Value::Number(string.encode_utf16().count() as f64)
        }
        // https://www.w3.org/TR/1999/REC-xpath-19991116/#function-normalize-space
        FunNormalizeSpace => {
            let s = if ArgCount(function) == 0 {
                ContextString(context)
            } else {
                Arg(function, 0).Evaluate(context).ToString(&tree)
            };
            Value::String(SimplifyWhiteSpace(&s, IsXMLSpace))
        }
        FunTranslate => {
            let mut cloned_context1 = *context;
            let mut cloned_context2 = *context;
            let s1 = Units(&Arg(function, 0).Evaluate(context).ToString(&tree));
            let s2 = Units(&Arg(function, 1).Evaluate(&mut cloned_context1).ToString(&tree));
            let s3 = Units(&Arg(function, 2).Evaluate(&mut cloned_context2).ToString(&tree));
            let mut result = Vec::with_capacity(s1.len());
            for &ch in &s1 {
                match s2.iter().position(|&c| c == ch) {
                    None => result.push(ch),
                    Some(i2) if i2 < s3.len() => result.push(s3[i2]),
                    Some(_) => {}
                }
            }
            Value::String(String::from_utf16_lossy(&result))
        }
        FunBoolean => Value::Boolean(Arg(function, 0).Evaluate(context).ToBoolean()),
        FunNot => Value::Boolean(!Arg(function, 0).Evaluate(context).ToBoolean()),
        FunTrue => Value::Boolean(true),
        FunFalse => Value::Boolean(false),
        FunLang => {
            let lang = Units(&Arg(function, 0).Evaluate(context).ToString(&tree));
            // Element::Attributes().Find(xml_names::kLangAttr) on the
            // context node and its ancestors (an Attr has no parentNode).
            let mut language_attribute = None;
            let mut node = Some(context.node);
            while let Some(current) = node {
                if let Some(element) = tree.AsElement(current) {
                    language_attribute = tree.Attributes(element).iter().find(|attribute| {
                        attribute.namespace_uri == XML_NAMESPACE_URI && attribute.local_name == "lang"
                    });
                }
                if language_attribute.is_some() {
                    break;
                }
                node = tree.ParentNode(current).map(XPathNode::Node);
            }
            let Some(language_attribute) = language_attribute else {
                return Value::Boolean(false);
            };
            let lang_value = Units(&language_attribute.value);
            // String::StartsWithIgnoringAsciiCase.
            let starts_with = lang_value.len() >= lang.len()
                && lang_value[..lang.len()]
                    .iter()
                    .zip(&lang)
                    .all(|(&a, &b)| AsciiLower(a) == AsciiLower(b));
            Value::Boolean(
                starts_with
                    && (lang.len() == lang_value.len() || lang_value[lang.len()] == b'-' as u16),
            )
        }
        FunNumber => {
            if ArgCount(function) == 0 {
                return Value::Number(StringToNumber(&ContextString(context)));
            }
            Value::Number(Arg(function, 0).Evaluate(context).ToNumber(&tree))
        }
        FunSum => {
            let a = Arg(function, 0).Evaluate(context);
            if !a.IsNodeSet() {
                return Value::Number(0.0);
            }
            // To be really compliant, we should sort the node-set, as
            // floating point addition is not associative.
            let mut sum = 0.0;
            for &node in a.ToNodeSet(Some(context.had_type_conversion_error)) {
                sum += StringToNumber(&StringValue(&tree, node));
            }
            Value::Number(sum)
        }
        FunFloor => Value::Number(Arg(function, 0).Evaluate(context).ToNumber(&tree).floor()),
        FunCeiling => Value::Number(Arg(function, 0).Evaluate(context).ToNumber(&tree).ceil()),
        FunRound => Value::Number(Round(Arg(function, 0).Evaluate(context).ToNumber(&tree))),
    }
}

fn AsciiLower(c: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) {
        c + 32
    } else {
        c
    }
}
