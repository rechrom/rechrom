//! Blink core/mathml/mathml_operator_element.cc:136-224,291-309 and
//! core/layout/mathml/math_layout_utils.cc:245-266,301-425.
use crate::{
    algorithm::Children,
    dictionary::{self, Category, Form},
    metrics::MathMetrics,
    token,
};
use foundation::{LayoutUnit, ValueForLength};
use layout_base::internal::block_node::BlockNode;

// ElementTraversal uses DOM siblings, including hidden and positioned
// elements. The in-flow layout siblings below serve a different purpose.
fn Lookup(node: &BlockNode, text: &[u16]) -> Category {
    if text.is_empty() {
        return Category::Default;
    }
    let element = node.GetDOMNode().expect("operator element");
    let value = element
        .Data()
        .FindAttribute("form")
        .map(|attr| attr.value.as_str());
    let explicit = match value {
        Some(s) if s.eq_ignore_ascii_case("prefix") => Some(Form::Prefix),
        Some(s) if s.eq_ignore_ascii_case("postfix") => Some(Form::Postfix),
        Some(s) if s.eq_ignore_ascii_case("infix") => Some(Form::Infix),
        _ => None,
    };
    let form = explicit.unwrap_or_else(|| {
        let doc = element.GetDocument();
        let prev = doc.PreviousElementSibling(element.Index());
        let next = doc.NextElementSibling(element.Index());
        match (prev, next) {
            (None, Some(_)) => Form::Prefix,
            (Some(_), None) => Form::Postfix,
            _ => Form::Infix,
        }
    });
    if let Some(category) = dictionary::Find(text, form) {
        return category;
    }
    if explicit.is_none() {
        for fallback in [Form::Infix, Form::Postfix, Form::Prefix] {
            if fallback != form {
                if let Some(category) = dictionary::Find(text, fallback) {
                    return category;
                }
            }
        }
    }
    Category::Default
}

// Called only for text-only tokens. Blink selects the ordinary token path
// for a multi-character operator or a glyph absent in the primary font.
pub(super) fn NeedsSpecialShaping(node: &BlockNode) -> bool {
    let Some(element) = node.GetDOMNode().filter(|e| e.LocalName() == "mo") else {
        return false;
    };
    token::WithCharacters(node, |text| {
        let Some(Ok(c)) = char::decode_utf16(text.iter().copied()).next() else {
            return false;
        };
        if c.len_utf16() != text.len() || c == '\u{FFFF}' {
            return false;
        }
        let category = Lookup(node, text);
        let property = |name, default| match element
            .Data()
            .FindAttribute(name)
            .map(|attr| attr.value.as_str())
        {
            Some(v) if v.eq_ignore_ascii_case("true") => true,
            Some(v) if v.eq_ignore_ascii_case("false") => false,
            _ => default,
        };
        let metrics = MathMetrics::new(node.Style());
        (property("stretchy", category.Stretchy())
            || (property("largeop", category.LargeOp()) && metrics.DisplayStyle()))
            && metrics.HasGlyph(c)
    })
}

// Classify a subtree in one walk. A space-like sibling does not prevent
// a grouping element from passing its single core operator to the parent.
enum Role {
    SpaceLike,
    Operator(BlockNode),
    Other,
}

fn Classify(node: &BlockNode) -> Role {
    if !node.IsMathML() {
        return Role::Other;
    }
    let tag = node
        .GetDOMNode()
        .filter(|e| e.IsMathMLElement())
        .map(|e| e.LocalName());
    match tag {
        Some("mtext" | "mspace") => return Role::SpaceLike,
        Some("mo") => return Role::Operator(node.clone()),
        Some(
            "mfrac" | "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover"
            | "mmultiscripts",
        ) => {
            return match Children(node).find(|child| !child.IsOutOfFlowPositioned()) {
                Some(child) => match Classify(&child) {
                    op @ Role::Operator(_) => op,
                    _ => Role::Other,
                },
                None => Role::Other,
            };
        }
        Some(
            "math" | "mrow" | "mstyle" | "merror" | "mphantom" | "mpadded" | "maction"
            | "mprescripts" | "semantics" | "none",
        ) => {}
        None if node.IsAnonymous() => {}
        _ => return Role::Other,
    }
    let mut result = Role::SpaceLike;
    for child in Children(node).filter(|child| !child.IsOutOfFlowPositioned()) {
        match Classify(&child) {
            Role::SpaceLike => continue,
            op @ Role::Operator(_) if matches!(result, Role::SpaceLike) => result = op,
            _ => return Role::Other,
        }
    }
    result
}

// math_row_layout_algorithm.cc:31-38,53-54,242-243. The outermost
// embellished operator receives the spacing, even when it is a fraction.
pub(super) fn ShouldAddSpace(row: &BlockNode) -> bool {
    row.IsMathRoot() || !matches!(Classify(row), Role::Operator(_))
}

pub(super) fn Spacing(child: &BlockNode) -> (LayoutUnit, LayoutUnit) {
    let Role::Operator(core) = Classify(child) else {
        return Default::default();
    };
    let style = core.Style();
    let (leading, trailing) = token::WithCharacters(&core, |text| Lookup(&core, text).SpaceUnits());
    let space = |units: u8| {
        LayoutUnit::from_f64(f64::from(units) * (1. / 18.) * f64::from(style.FontSize()))
    };
    (
        ValueForLength(style.GetMathLSpace(), space(leading)).ClampNegativeToZero(),
        ValueForLength(style.GetMathRSpace(), space(trailing)).ClampNegativeToZero(),
    )
}
