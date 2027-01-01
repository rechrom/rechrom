// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! serialization.cc:228–327 and styled_markup_serializer.cc:173–261. The
//! geometry context borrows the existing Position, caret and paragraph owners.
use super::{styled_markup_accumulator::TextOffset, styled_markup_serializer::MarkupRange};
use interaction_editing_core::core::editing::editing_position_context::EditingPositionContext;
use interaction_editing_core::core::editing::{
    compare_positions,
    position::{Position, PositionTree, PositionWithAffinity, TextAffinity},
    position_units_paragraph as paragraph, text_offset_mapping, visible_navigation,
    visible_position::VisiblePosition,
    visible_units::EditingBoundaryCrossingRule as Rule,
};
#[allow(unused_imports)]
use interaction_editing_core::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use std::cmp::Ordering;

fn TextOffsetFor(
    context: &EditingPositionContext<'_>,
    p: &Position<u64>,
) -> Option<TextOffset<u64>> {
    let p = p.ParentAnchoredEquivalent(context);
    let node = p.ComputeContainerNode(context)?;
    context.IsText(&node).then_some(TextOffset {
        node,
        offset: p.ComputeOffsetInContainerNode(context),
    })
}
fn InterchangeAfter(context: &EditingPositionContext<'_>, position: &Position<u64>) -> bool {
    let visible = VisiblePosition::Create(
        context,
        PositionWithAffinity {
            position: position.clone(),
            affinity: TextAffinity::Downstream,
        },
    );
    let next = visible_navigation::NextPositionOf(
        context,
        visible.ToPositionWithAffinity(),
        Rule::CannotCross,
    );
    let upstream =
        EditingPositionContext::MostBackwardCaretPosition(context, next.DeepEquivalent());
    let downstream =
        EditingPositionContext::MostForwardCaretPosition(context, visible.DeepEquivalent());
    paragraph::IsEndOfParagraph(context, visible.DeepEquivalent(), Rule::CannotCross)
        && paragraph::IsStartOfParagraph(context, next.DeepEquivalent(), Rule::CannotCross)
        && !(upstream.AnchorNode() == downstream.AnchorNode()
            && upstream
                .AnchorNode()
                .and_then(|n| Some(*n))
                .is_some_and(|n| IsHTMLTag(context, n, "br")))
}
pub(super) fn PrepareRange(
    context: &EditingPositionContext<'_>,
    start: Position<u64>,
    end: Position<u64>,
    annotate: bool,
    constraining_ancestor: Option<u64>,
) -> Option<MarkupRange<u64>> {
    let first = text_offset_mapping::NodeAsRangeFirstNode(context, &start);
    let past = end.NodeAsRangePastLastNode(context);
    let visible_end = VisiblePosition::Create(
        context,
        PositionWithAffinity {
            position: end.clone(),
            affinity: TextAffinity::Downstream,
        },
    );
    let previous = visible_navigation::PreviousPositionOf(
        context,
        visible_end.DeepEquivalent(),
        Rule::CannotCross,
    );
    let interchange_start = annotate && InterchangeAfter(context, &start);
    let interchange_end = annotate && InterchangeAfter(context, previous.DeepEquivalent());
    let next = visible_navigation::NextPositionOf(
        context,
        &PositionWithAffinity {
            position: start.clone(),
            affinity: TextAffinity::Downstream,
        },
        Rule::CannotCross,
    );
    let next_node = next.DeepEquivalent().AnchorNode().copied();
    let first_after = if let (Some(next), Some(past)) = (next_node, past) {
        if compare_positions::CompareFlatPositions(
            context,
            &Position::BeforeNode(next),
            &Position::BeforeNode(past),
        ) != Some(Ordering::Less)
        {
            Some(past)
        } else {
            Some(next)
        }
    } else {
        next_node
    };
    let common = compare_positions::CommonAncestor(
        context,
        &start.ComputeContainerNode(context)?,
        &end.ComputeContainerNode(context)?,
    )?;
    let same_range = |node: u64| SameNormalizedDOMRange(context, node, &start, &end);
    let highest = HighestAncestor(
        context,
        common,
        first,
        &start,
        annotate,
        &same_range,
        constraining_ancestor,
    );
    let mut body = Some(common);
    while let Some(node) = body {
        if IsHTMLTag(context, node, "body") {
            break;
        }
        body = PositionTree::Parent(context, &node);
    }
    Some(MarkupRange {
        first_node: first,
        past_end: past,
        start: TextOffsetFor(context, &start),
        end: TextOffsetFor(context, &end),
        highest_node_to_serialize: highest,
        fully_selected_root: body.filter(|n| same_range(*n)),
        interchange_newline_at_start: interchange_start,
        interchange_newline_at_end: interchange_end,
        first_node_after_start_newline: first_after,
        only_interchange_newline: interchange_start && &start == previous.DeepEquivalent(),
    })
}
fn HighestAncestor(
    context: &EditingPositionContext<'_>,
    common: u64,
    first: Option<u64>,
    _start: &Position<u64>,
    annotate: bool,
    same_range: &dyn Fn(u64) -> bool,
    constraining_ancestor: Option<u64>,
) -> Option<u64> {
    let tag = |n: u64, name: &str| IsHTMLTag(context, n, name);
    let mut special = None;
    if annotate {
        if let Some(block) = EditingPositionContext::EnclosingBlock(
            context,
            &Position::FirstPositionInNode(common),
            Rule::CanCross,
        ) {
            if tag(block, "tbody") || tag(block, "tr") {
                let mut parent = PositionTree::Parent(context, &block);
                while let Some(n) = parent {
                    if tag(n, "table") {
                        special = Some(n);
                        break;
                    }
                    parent = PositionTree::Parent(context, &n);
                }
            } else if [
                "listing", "ol", "pre", "table", "ul", "xmp", "h1", "h2", "h3", "h4", "h5",
            ]
            .iter()
            .any(|name| tag(block, name))
            {
                special = Some(block);
            }
        }
        if let Some(first) = first {
            let mut node = Some(first);
            let mut list_item = None;
            while let Some(n) = node {
                if tag(n, "li") {
                    list_item = Some(n);
                    break;
                }
                node = PositionTree::Parent(context, &n);
            }
            if let Some(li) = list_item.filter(|n| same_range(*n)) {
                let mut node = PositionTree::Parent(context, &li);
                while let Some(n) = node {
                    if tag(n, "ul") || tag(n, "ol") {
                        special = Some(n);
                        break;
                    }
                    node = PositionTree::Parent(context, &n);
                }
            }
            let mut node = Some(first);
            while let Some(n) = node {
                if IsMailBlockquote(context, n) {
                    special = Some(n);
                }
                node = PositionTree::Parent(context, &n);
            }
            let mut node = Some(first);
            while let Some(n) = node {
                if IsMathMLMath(context, n) {
                    special = Some(n);
                }
                node = PositionTree::Parent(context, &n);
            }
        }
    }
    let check = special.unwrap_or(common);
    if context.HasLayoutObject(&check) {
        let stop = constraining_ancestor.or_else(|| {
            EditingPositionContext::EnclosingBlock(
                context,
                &Position::FirstPositionInNode(check),
                Rule::CanCross,
            )
        });
        let mut node = Some(check);
        while let Some(n) = node {
            if Some(n) == stop {
                break;
            }
            if ["u", "s", "strike", "i", "em", "b", "strong"]
                .iter()
                .any(|name| tag(n, name))
            {
                special = Some(n);
            }
            node = PositionTree::Parent(context, &n);
        }
    }
    if special.is_none() {
        let tab = if context.IsText(&common) {
            PositionTree::Parent(context, &common)
        } else {
            Some(common)
        };
        if let Some(tab) = tab.filter(|n| IsTabSpan(context, *n)) {
            special = Some(tab);
        }
    }
    let mut node = Some(special.unwrap_or(common));
    while let Some(n) = node {
        if tag(n, "a") {
            special = Some(n);
            break;
        }
        node = PositionTree::Parent(context, &n);
    }
    special
}

use dom::{DOMNamespace, DOMNodeType};
use interaction_editing_core::core::editing::editing_position_context::{
    CreateVisibleDOMSelectionForFocus, NativeDOMSelection,
};
fn IsHTMLTag(context: &EditingPositionContext<'_>, node: u64, name: &str) -> bool {
    context
        .Document()
        .FindNodeById(node)
        .is_some_and(|i| context.Document().Node(i).IsHTMLElement(name))
}
fn IsMathMLMath(context: &EditingPositionContext<'_>, node: u64) -> bool {
    context.Document().FindNodeById(node).is_some_and(|i| {
        let node = context.Document().Node(i);
        node.Namespace() == DOMNamespace::kMathML && node.Name() == "math"
    })
}
fn IsMailBlockquote(context: &EditingPositionContext<'_>, node: u64) -> bool {
    context.Document().FindNodeById(node).is_some_and(|i| {
        let node = context.Document().Node(i);
        node.IsHTMLElement("blockquote")
            && node
                .FindAttribute("type")
                .is_some_and(|a| a.value == "cite")
    })
}
fn IsTabSpan(context: &EditingPositionContext<'_>, node: u64) -> bool {
    context.Document().FindNodeById(node).is_some_and(|i| {
        let node = context.Document().Node(i);
        node.IsHTMLElement("span")
            && node.Children().first().is_some_and(|child| {
                context.Document().Node(*child).Type() == DOMNodeType::kText
                    && context
                        .Document()
                        .CharacterDataUTF16Slice(*child)
                        .contains(&9)
            })
            && context
                .Document()
                .ResolvedStyleFor(i)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| {
                    s.WhiteSpace() == layout_style::css::white_space::EWhiteSpace::kPre
                })
    })
}
fn SameNormalizedDOMRange(
    context: &EditingPositionContext<'_>,
    node: u64,
    start: &Position<u64>,
    end: &Position<u64>,
) -> bool {
    let dom = context.Dom();
    let Some(layout) = context.LayoutView() else {
        return false;
    };
    let Some(native) = NativeDOMSelection(
        &Position::FirstPositionInNode(node),
        &Position::LastPositionInNode(&dom, &node),
        TextAffinity::Downstream,
    ) else {
        return false;
    };
    let Some(selection) =
        CreateVisibleDOMSelectionForFocus(context.Document(), layout, Some(native))
    else {
        return false;
    };
    let (anchor, focus) = super::geometry::SourceSelection(&dom, selection);

    let Some((normalized_start, normalized_end)) =
        interaction_editing_core::core::editing::visible_selection::NormalizeSelectionRange(
            &dom, &anchor, &focus,
        )
    else {
        return false;
    };
    context.DomPosition(start) == normalized_start && context.DomPosition(end) == normalized_end
}
