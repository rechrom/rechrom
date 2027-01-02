//! Blink core/layout/mathml/math_token_layout_algorithm.cc:18-109.
//! A text-only token contains a single inline line. Its own baseline and
//! height come from the ink of the original character data.
use layout_base::style_font::LayoutStyleFont as _;
use crate::{
    algorithm::{Base, Finish},
    operator::Operator,
    stretch,
};
use foundation::{LayoutUnit, To, UnsupportedLayout};
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        inline_node::InlineNode,
        layout_algorithm_set::{
            IBlockLayoutEngine, IInlineContainer, IInlineLayoutEngine, InlineChildLayoutContext,
            InlineLayoutParams, InlineMeasureParams,
        },
        layout_input_node::MinMaxSizesFloatInput,
        layout_pass_scope::LayoutPassScope,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_line_box_fragment::PhysicalLineBoxFragment,
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use std::ptr::null;

// core/layout/block_node.cc:134-142, math_layout_utils.cc:237-243 and
// core/mathml/mathml_token_element.cc:59-78. Comments and processing
// instructions are character data but contribute no text.
pub(super) fn UsesBlockLayout(node: &BlockNode) -> bool {
    if !node.IsBlockFlow() {
        return false;
    }
    if !node.FirstChild().IsInline() {
        return true;
    }
    let element = node.GetDOMNode().expect("math token");
    element
        .Data()
        .Children()
        .iter()
        .any(|&index| element.GetDocument().LiveNodeAt(index).IsElementNode())
}

pub(super) fn WithBlock<T>(call: impl FnOnce(&dyn IBlockLayoutEngine) -> T) -> T {
    LayoutPassScope::WithAlgorithms(|set| {
        let block = set.block.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(UnsupportedLayout::new(
                "mathml token with non-text content requires block layout",
            ))
        });
        call(block)
    })
}

pub(super) fn Measure(base: &Base) -> MinMaxSizesResult {
    let child = InlineNode::from(base.Node().FirstChild());
    let mut result = LayoutPassScope::WithAlgorithms(|set| {
        set.RequireInline().Measure(InlineMeasureParams {
            node: &child,
            writing_mode: base.Style().GetWritingMode(),
            space: base.GetConstraintSpace(),
            float_input: &MinMaxSizesFloatInput::default(),
        })
    });
    result.sizes += base.BorderScrollbarPadding().InlineSum();
    result.depends_on_block_constraints = false;
    result
}

// MathMLTokenElement::ParseTokenContent. A mixed token has no operator
// text. Borrow the common single text node without building a new string.
pub(super) fn WithCharacters<T>(node: &BlockNode, query: impl FnOnce(&[u16]) -> T) -> T {
    let element = node.GetDOMNode().expect("math token");
    let document = element.GetDocument();
    let characters;
    let text = match element.Data().Children() {
        &[only] if document.LiveNodeAt(only).IsTextNode() => document.CharacterDataUTF16Slice(only),
        children
            if children
                .iter()
                .any(|&i| document.LiveNodeAt(i).IsElementNode()) =>
        {
            &[]
        }
        _ => {
            characters = document.TextContentUTF16(element.Index());
            &characters[..]
        }
    };
    query(text)
}

// math_token_layout_algorithm.cc:23-42. The token style retains the
// selected font while the token borrows the original DOM text.
fn InkMetrics(node: &BlockNode) -> (LayoutUnit, LayoutUnit) {
    let style = node.Style();
    let Some(font) = (unsafe { style.ResolvedFont().as_ref() }) else {
        return Default::default();
    };
    let Some(primary) = (unsafe { font.PrimaryFont().as_ref() }) else {
        return Default::default();
    };
    let ink = WithCharacters(node, |text| {
        font.PlainTextInkBounds(text, style.Direction())
    });
    let baseline = primary.GetFontMetrics().AlphabeticBaseline().unwrap_or(0.);
    (
        LayoutUnit::from_f32(-ink.y() - baseline),
        LayoutUnit::from_f32(ink.bottom() + baseline),
    )
}

pub(super) fn Layout(base: &mut Base, operator: Option<Operator>) -> *const LayoutResult {
    let child = InlineNode::from(base.Node().FirstChild());
    let (ascent, descent) = if operator.is_some() {
        Default::default()
    } else {
        InkMetrics(base.Node())
    };
    LayoutPassScope::WithAlgorithms(|set| {
        let inline = set.RequireInline();
        inline.PrepareLayoutIfNeeded(&child);
        let edges = base.BorderScrollbarPadding();
        let mut token = TokenLine {
            operator,
            ascent: ascent + edges.block_start,
            descent: descent + edges.block_end,
            child: &child,
            inline,
            base,
        };
        inline.LayoutParagraph(&mut token, &child, None)
    })
}

// The inline engine owns the context and its stack-backed items builder
// until the token has copied the completed line into its fragment.
struct TokenLine<'a> {
    operator: Option<Operator>,
    base: &'a mut Base,
    child: &'a InlineNode,
    inline: &'a dyn IInlineLayoutEngine,
    ascent: LayoutUnit,
    descent: LayoutUnit,
}

impl IInlineContainer for TokenLine<'_> {
    fn Builder(&mut self) -> &mut BoxFragmentBuilder {
        &mut self.base.container_builder_
    }

    fn LayoutLines(&mut self, context: *mut InlineChildLayoutContext) -> *const LayoutResult {
        let result = self.inline.Layout(InlineLayoutParams {
            node: self.child,
            space: self.base.GetConstraintSpace(),
            break_token: null(),
            column_spanner_path: null(),
            context,
        });
        let result = unsafe { result.as_ref() }.expect("inline math token line");
        // math_operator_layout_algorithm.cc:43-51. Keep the original
        // line for text positions. MathMLPainter draws the shaped operator.
        if let Some(operator) = self.operator {
            self.Builder()
                .AddResult(result, LogicalOffset::default(), None, None, null());
            return stretch::Layout(self.base, operator);
        }
        let line = unsafe { &*To::<PhysicalLineBoxFragment>(result.GetPhysicalFragment()) };
        let offset = LogicalOffset::new(
            self.base.BorderScrollbarPadding().inline_start,
            self.ascent - line.Metrics().ascent,
        );
        self.Builder().AddResult(result, offset, None, None, null());
        Finish(self.base, self.ascent, self.ascent + self.descent, false)
    }
}
