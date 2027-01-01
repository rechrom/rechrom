//! Blink core/mathml/mathml_operator_element.cc:136-224,291-309 and
//! core/layout/mathml/math_layout_utils.cc:245-266,301-425.
use crate::{
    child::Children,
    dictionary::{self, Category, Form},
    metrics::MathMetrics,
    token,
};
use font_engine::shaping::StretchAxis;
use foundation::{LayoutUnit, ValueForLength};
use layout_base::internal::{block_node::BlockNode, mathml_node_metadata::MathScriptType};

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Operator {
    pub character: char,
    pub axis: StretchAxis,
    pub stretchy: bool,
    pub symmetric: bool,
    pub large: bool,
    pub movable_limits: bool,
}

impl Operator {
    fn Resolve(node: &BlockNode) -> Self {
        let element = node.GetDOMNode().expect("operator element");
        let property = |name, default| match element
            .Data()
            .FindAttribute(name)
            .map(|attr| attr.value.as_str())
        {
            Some(v) if v.eq_ignore_ascii_case("true") => true,
            Some(v) if v.eq_ignore_ascii_case("false") => false,
            _ => default,
        };
        let (character, category) = token::WithCharacters(node, |text| {
            let character = char::decode_utf16(text.iter().copied())
                .next()
                .and_then(Result::ok)
                .filter(|c| c.len_utf16() == text.len())
                .unwrap_or('\u{FFFF}');
            (character, Lookup(node, text))
        });
        Self {
            character,
            axis: if element
                .EnsureElementRareData()
                .IsVerticalMathOperator(|| dictionary::IsVertical(character))
            {
                StretchAxis::Vertical
            } else {
                StretchAxis::Horizontal
            },
            stretchy: property("stretchy", category.Stretchy()),
            symmetric: property("symmetric", category.Symmetric()),
            large: property("largeop", category.LargeOp()),
            movable_limits: property("movablelimits", category == Category::J),
        }
    }

    // Multi-character operators and glyphs absent from the primary face
    // keep the ordinary token algorithm.
    pub(super) fn SpecialShaping(node: &BlockNode) -> Option<Self> {
        node.GetDOMNode().filter(|e| e.LocalName() == "mo")?;
        let op = Self::Resolve(node);
        let metrics = MathMetrics::new(node.Style());
        (op.character != '\u{FFFF}'
            && (op.stretchy || (op.large && metrics.DisplayStyle()))
            && metrics.HasGlyph(op.character))
        .then_some(op)
    }
}

// math_layout_utils.cc:427-431. A group can inherit its core's stretch
// direction even when the operator uses the ordinary token algorithm.
pub(super) fn Core(node: &BlockNode) -> Option<Operator> {
    let Role::Operator(core) = Classify(node) else {
        return None;
    };
    Some(Operator::Resolve(&core))
}

pub(super) fn StretchDirection(node: &BlockNode) -> Option<StretchAxis> {
    let op = Core(node)?;
    op.stretchy.then_some(op.axis)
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
        Some(tag) if tag == "mfrac" || MathScriptType::FromTag(tag).is_some() => {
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
