#![allow(non_snake_case)]
use crate::layout_mapping::layout_object_tree_builder::*;
use crate::persistent_document::{
    DOMInputType, DOMNamespace, DOMNodeType, DOMShadowRootMode, PseudoContent, PseudoElement,
};
use crate::{Document, UserInteractionState, DOM};
use layout::values::{ComputedStyle, NodeKind};
use layout::mutation::{LayoutMutation, LayoutTreeBuilder, LayoutTreeUpdate};
use layout::object::LayoutObject;
#[cfg(test)]
use layout::LayoutEngine;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::{
    ComputedStyle as StyleComputedStyle, ComputedStyleBuilder,
};
use std::collections::HashSet;

fn CanonicalIsBlockContainer(display: foundation::EDisplay) -> bool {
    matches!(
        display,
        foundation::EDisplay::kBlock
            | foundation::EDisplay::kFlowRoot
            | foundation::EDisplay::kListItem
            | foundation::EDisplay::kInlineListItem
            | foundation::EDisplay::kFlowRootListItem
            | foundation::EDisplay::kInlineFlowRootListItem
            | foundation::EDisplay::kTableCell
            | foundation::EDisplay::kTableCaption
    )
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:633-703
// Element::CreateLayoutObject's class choice, read on the element.
fn ElementKind(
    document: &Document,
    index: usize,
    style: &ComputedStyle,
    source: Option<&StyleComputedStyle>,
) -> NodeKind {
    let node = document.Node(index);
    match node.Namespace() {
        DOMNamespace::kSVG => match node.Name() {
            "svg" => {
                if document.CorrespondingSVGElement(index).is_some() {
                    NodeKind::kSvgViewportContainer
                } else if svg_has_outermost_parent(node.Parent().map(|parent| {
                    let parent = document.Node(parent);
                    (parent.Namespace(), parent.Name())
                })) {
                    NodeKind::kSvgRoot
                } else {
                    NodeKind::kSvgViewportContainer
                }
            }
            "foreignObject" => NodeKind::kSvgForeignObject,
            // SVGGElement::CreateLayoutObject preserves resources below a
            // display:none group through LayoutSVGHiddenContainer.
            "g" if source.is_some_and(|style| style.Display() == foundation::EDisplay::kNone) => {
                NodeKind::kSvgHiddenContainer
            }
            "defs" => NodeKind::kSvgHiddenContainer,
            "clipPath" => NodeKind::kSvgResourceClipper,
            "mask" => NodeKind::kSvgResourceMasker,
            "linearGradient" | "radialGradient" => NodeKind::kSvgResourceGradient,
            "pattern" => NodeKind::kSvgResourcePattern,
            "filter" => NodeKind::kSvgResourceFilter,
            "marker" => NodeKind::kSvgResourceMarker,
            "text" => NodeKind::kSvgText,
            // SVGTextPathElement::CreateLayoutObject preserves element identity
            // independently of href resolution. LayoutSVGTextPath::LayoutPath
            // represents an unresolved or empty resource with None.
            "textPath" => NodeKind::kSvgTextPath,
            "tspan" => NodeKind::kSvgTSpan,
            "a" if {
                let mut ancestor = node.Parent();
                let mut inline = false;
                while let Some(p) = ancestor {
                    let a = document.Node(p);
                    if a.Namespace() == DOMNamespace::kSVG && a.Name() == "text" {
                        inline = true;
                        break;
                    }
                    ancestor = a.Parent();
                }
                inline
            } =>
            {
                NodeKind::kSvgInline
            }
            // SVGGeometryElement::CreateLayoutObject -> LayoutSVGShape.
            _ if super::layout_object_tree_builder::SVGShapeDataForResourceNode(node).is_some() => {
                NodeKind::kSvgShape
            }
            _ => NodeKind::kSvgGroup,
        },
        DOMNamespace::kHTML => element_kind_html(document, index, style, source),
        DOMNamespace::kMathML => element_kind_mathml(node),
        DOMNamespace::kNone => NodeKind::kBox,
    }
}
// cpp: dom_to_layout/layout_object_tree_builder.cc:302-314
fn AppendDOMText(document: &Document, index: usize, text: &mut String) {
    for &child in document.Node(index).Children() {
        if document.Node(child).Type() == DOMNodeType::kText {
            text.push_str(document.Node(child).Data());
        } else {
            AppendDOMText(document, child, text);
        }
    }
}
fn CollectOptions(document: &Document, index: usize, options: &mut Vec<usize>) {
    if document.Node(index).IsHTMLElement("option") {
        options.push(index);
    }
    for &child in document.Node(index).Children() {
        CollectOptions(document, child, options);
    }
}
// cpp: dom_to_layout/layout_object_tree_builder.cc:316-356
fn SelectDisplayedText(document: &Document, index: usize) -> String {
    let mut options = Vec::new();
    CollectOptions(document, index, &mut options);
    let value = document.ControlValue(index);
    let trim = |value: &str| {
        value
            .trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0c'))
            .to_owned()
    };
    let selected = options
        .iter()
        .copied()
        .find(|&i| {
            let option = document.Node(i);
            let option_value = attribute(option, "value")
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let mut text = String::new();
                    AppendDOMText(document, i, &mut text);
                    trim(&text)
                });
            option_value == value
        })
        .or_else(|| {
            options
                .iter()
                .copied()
                .find(|&i| attribute(document.Node(i), "selected").is_some())
        })
        .or_else(|| options.first().copied());
    let Some(selected) = selected else {
        return String::new();
    };
    attribute(document.Node(selected), "label")
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let mut text = String::new();
            AppendDOMText(document, selected, &mut text);
            trim(&text)
        })
}
// cpp: dom_to_layout/layout_object_tree_builder.cc:806-851
fn DefaultListMarkerText(document: &Document, index: usize, style: &StyleComputedStyle) -> String {
    let style_name = unsafe { style.ListStyleType().Get().as_ref() }
        .filter(|style| style.IsCounterStyle())
        .map(|style| style.GetCounterStyleName().Utf8())
        .unwrap_or_else(|| "none".into());
    match style_name.as_str() {
        "none" => return String::new(),
        "circle" => return "○ ".into(),
        "square" => return "■ ".into(),
        "disc" => return "• ".into(),
        _ => {}
    }
    let Some(parent) = document
        .Node(index)
        .Parent()
        .filter(|&p| document.Node(p).IsHTMLElement("ol"))
    else {
        return "1. ".into();
    };
    let list = document.Node(parent);
    let reversed = attribute(list, "reversed").is_some();
    let mut value = attribute_integer(list, "start").unwrap_or_else(|| {
        if reversed {
            list.Children()
                .iter()
                .filter(|&&i| document.Node(i).IsHTMLElement("li"))
                .count() as i32
        } else {
            1
        }
    });
    let step = if reversed { -1 } else { 1 };
    for &child in list.Children() {
        let node = document.Node(child);
        if !node.IsHTMLElement("li") {
            continue;
        }
        if let Some(explicit) = attribute_integer(node, "value") {
            value = explicit;
        }
        if child == index {
            if matches!(style_name.as_str(), "lower-alpha" | "lower-latin") {
                let mut marker = String::new();
                let mut current = value;
                while current > 0 {
                    current -= 1;
                    marker.insert(0, (b'a' + (current % 26) as u8) as char);
                    current /= 26;
                }
                if !marker.is_empty() {
                    return format!("{marker}. ");
                }
            }
            return format!("{value}. ");
        }
        value = value.wrapping_add(step);
    }
    format!("{value}. ")
}
// Author shadow attachment consumes DOM's single active flat-tree view. UA
// controls still have specialized owners below (source file nodes, synthesized
// editor/slider/menu, and host-painted meter/progress). Preserve that existing
// projection until each adapter migrates together with its source shadow tree;
// entering a control UA root here would duplicate content or source theme painting.
// SVGUseElement owns real SVG descendants and uses ordinary flat-tree attachment.
pub(super) fn AttachmentChildren(
    document: &Document,
    index: usize,
) -> std::borrow::Cow<'_, [usize]> {
    // cpp: html_details_element.cc:80-147. Blink's manually assigned UA
    // shadow slots render the first <summary> before the details-content slot.
    // A closed content slot is display-locked, so its assigned descendants do
    // not enter layout. Keep that attachment behavior at this boundary until
    // the UA slot nodes themselves are projected by the DOM owner.
    if document.Node(index).IsHTMLElement("details") {
        let children = document.FlatTreeChildren(index);
        if let Some((summary_position, summary)) = children
            .iter()
            .copied()
            .enumerate()
            .find(|(_, child)| document.Node(*child).IsHTMLElement("summary"))
        {
            if document.Node(index).FindAttribute("open").is_none() {
                return std::borrow::Cow::Owned(vec![summary]);
            }
            if summary_position != 0 {
                let mut assigned = Vec::with_capacity(children.len());
                assigned.push(summary);
                assigned.extend(children.iter().copied().enumerate().filter_map(
                    |(position, child)| (position != summary_position).then_some(child),
                ));
                return std::borrow::Cow::Owned(assigned);
            }
            return children;
        }
    }
    if !document.Node(index).IsElement("use", DOMNamespace::kSVG)
        && !(document.InputType(index) == Some(DOMInputType::kImage)
            && document.ImageInputHasFallbackContent(index))
        && document.ShadowRoot(index).is_some_and(|root| {
            document.ShadowRootMode(root) == Some(DOMShadowRootMode::kUserAgent)
        })
    {
        return std::borrow::Cow::Borrowed(document.Node(index).Children());
    }
    document.FlatTreeChildren(index)
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:870-902
fn SuppressesCollapsibleWhitespaceChildren(
    document: &Document,
    index: usize,
    tree: &LayoutTreeBuilder<'_>,
    parent: &LayoutObject,
) -> bool {
    let mut node = Some(index);
    while let Some(i) = node {
        if document.Node(i).Type() == DOMNodeType::kElement {
            if let Some(resolved) = document.ResolvedStyleFor(i).filter(|r| r.generates_box) {
                if matches!(
                    unsafe { resolved.computed_style_owner.Get().as_ref() }
                        .map(|style| style.Display()),
                    Some(
                        foundation::EDisplay::kFlex
                            | foundation::EDisplay::kInlineFlex
                            | foundation::EDisplay::kGrid
                            | foundation::EDisplay::kInlineGrid
                            | foundation::EDisplay::kTable
                            | foundation::EDisplay::kInlineTable
                            | foundation::EDisplay::kTableRow
                            | foundation::EDisplay::kTableRowGroup
                            | foundation::EDisplay::kTableHeaderGroup
                            | foundation::EDisplay::kTableFooterGroup
                            | foundation::EDisplay::kTableColumnGroup
                            | foundation::EDisplay::kWebkitBox
                            | foundation::EDisplay::kWebkitInlineBox
                    )
                ) {
                    return true;
                }
                return !tree.NeedsCollapsibleWhitespace(parent);
            }
        }
        node = document.FlatTreeParentElement(i);
    }
    false
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:958-1015
struct FirstLetterCandidate<'a> {
    text_node: Option<usize>,
    generated: Option<&'a PseudoElement>,
    source_style: &'a StyleComputedStyle,
    prefix: String,
    remainder: String,
}
struct FirstLetterSearch<'a> {
    punctuation: FirstLetterPunctuationState,
    leading: Option<FirstLetterCandidate<'a>>,
    result: Option<FirstLetterCandidate<'a>>,
    stopped: bool,
}
fn ConsiderFirstLetterText<'a>(
    text: &str,
    style: &'a StyleComputedStyle,
    preserve_breaks: bool,
    node: Option<usize>,
    generated: Option<&'a PseudoElement>,
    search: &mut FirstLetterSearch<'a>,
) {
    if search.stopped {
        return;
    }
    let source = foundation::String::FromUtf8(text.as_bytes());
    let length = first_letter_length(
        &foundation::StringView::from(&source),
        preserve_breaks,
        &mut search.punctuation,
    );
    if length == 0 {
        if search.punctuation == FirstLetterPunctuationState::Disallow {
            search.stopped = true;
        }
        return;
    }
    let candidate = FirstLetterCandidate {
        text_node: node,
        generated,
        source_style: style,
        prefix: foundation::String::from_utf16(&source.Span16().unwrap()[..length as usize]).Utf8(),
        remainder: foundation::String::from_utf16(&source.Span16().unwrap()[length as usize..])
            .Utf8(),
    };
    if search.punctuation == FirstLetterPunctuationState::Seen {
        if search.leading.is_none() {
            search.leading = Some(candidate);
        }
        return;
    }
    search.result = search.leading.take().or(Some(candidate));
    search.stopped = true;
}
// cpp: dom_to_layout/layout_object_tree_builder.cc:1029-1118
fn ConsiderGeneratedFirstLetter<'a>(
    pseudo: Option<&'a PseudoElement>,
    search: &mut FirstLetterSearch<'a>,
) {
    let Some(p) = pseudo else {
        return;
    };
    if search.stopped {
        return;
    }
    let Some(source) = (unsafe { p.computed_style_owner.Get().as_ref() }) else {
        return;
    };
    if source.Floating() != foundation::EFloat::kNone
        || matches!(
            source.GetPosition(),
            foundation::EPosition::kAbsolute | foundation::EPosition::kFixed
        )
    {
        return;
    }
    let block = CanonicalIsBlockContainer(source.Display());
    if source.Display() != foundation::EDisplay::kInline && !p.display_contents && !block {
        search.stopped = true;
        return;
    }
    if !p.text.is_empty() {
        ConsiderFirstLetterText(
            &p.text,
            source,
            source.ShouldPreserveBreaks(),
            None,
            Some(p),
            search,
        );
    }
    if block && !search.stopped {
        search.stopped = true;
    }
}
fn IsAtomicFirstLetterBoundary(
    document: &Document,
    index: usize,
    source: &StyleComputedStyle,
) -> bool {
    matches!(
        ElementKind(document, index, &ComputedStyle::default(), Some(source)),
        NodeKind::kLineBreak
            | NodeKind::kWordBreak
            | NodeKind::kReplaced
            | NodeKind::kFormControl
            | NodeKind::kFrame
            | NodeKind::kSvgRoot
    )
}
fn FindFirstLetterContent<'a>(
    document: &'a Document,
    index: usize,
    source: &'a StyleComputedStyle,
    search: &mut FirstLetterSearch<'a>,
) {
    let resolved = document.ResolvedStyleFor(index);
    ConsiderGeneratedFirstLetter(resolved.and_then(|r| r.before.as_ref()), search);
    for &child in AttachmentChildren(document, index).iter() {
        if search.stopped {
            return;
        }
        let node = document.Node(child);
        if node.Type() == DOMNodeType::kText {
            ConsiderFirstLetterText(
                node.Data(),
                source,
                source.ShouldPreserveBreaks(),
                Some(child),
                None,
                search,
            );
            continue;
        }
        if node.Type() != DOMNodeType::kElement {
            continue;
        }
        // Source: HTMLImageElement::CreateLayoutObject. A collapsed broken
        // image creates no LayoutObject; fallback content uses an ordinary
        // HTMLElement box and attaches the canonical UA alt subtree.
        if node.IsHTMLElement("img") && document.HTMLImageIsCollapsed(child) {
            continue;
        }
        let Some(r) = document.ResolvedStyleFor(child) else {
            continue;
        };
        let Some(child_source) = (unsafe { r.computed_style_owner.Get().as_ref() }) else {
            continue;
        };
        if !r.generates_box {
            if r.display_contents {
                FindFirstLetterContent(document, child, child_source, search);
            }
            continue;
        }
        if child_source.Floating() != foundation::EFloat::kNone
            || matches!(
                child_source.GetPosition(),
                foundation::EPosition::kAbsolute | foundation::EPosition::kFixed
            )
        {
            continue;
        }
        if IsAtomicFirstLetterBoundary(document, child, child_source) {
            search.stopped = true;
            return;
        }
        if child_source.Display() == foundation::EDisplay::kInline {
            FindFirstLetterContent(document, child, child_source, search);
        } else if CanonicalIsBlockContainer(child_source.Display()) {
            if r.first_letter.is_some() {
                search.stopped = true;
                return;
            }
            FindFirstLetterContent(document, child, child_source, search);
            search.stopped = true;
            return;
        } else {
            search.stopped = true;
            return;
        }
    }
    if !search.stopped {
        ConsiderGeneratedFirstLetter(resolved.and_then(|r| r.after.as_ref()), search);
    }
}
// cpp: dom_to_layout/layout_object_tree_builder.cc:1120-1137
fn FindFirstLetterCandidate<'a>(
    document: &'a Document,
    index: usize,
    source: &'a StyleComputedStyle,
) -> Option<FirstLetterCandidate<'a>> {
    let mut search = FirstLetterSearch {
        punctuation: FirstLetterPunctuationState::NotSeen,
        leading: None,
        result: None,
        stopped: false,
    };
    FindFirstLetterContent(document, index, source, &mut search);
    search.result
}
struct FirstLetterInsertion<'a> {
    originating_index: usize,
    originating_id: u64,
    svg_clip_resources: layout::values::SvgClipResourceBinding,
    pseudo: &'a PseudoElement,
    candidate: FirstLetterCandidate<'a>,
    consumed: bool,
}
// cpp: dom_to_layout/layout_object_tree_builder.cc:1139-1165
fn AppendInitialLetter(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    parent: *mut LayoutObject,
    insertion: &mut FirstLetterInsertion<'_>,
    remaining_id: u64,
    name: &str,
    generated: bool,
    svg_filter_graphs: &std::sync::Arc<
        Vec<layout::values::SvgFilterGraph>,
    >,
) {
    let letter_style = unsafe { insertion.pseudo.computed_style_owner.Get().as_ref() }
        .expect("first-letter pseudo style must be owned");
    let resolved_resources = document.ResolvedStyleResourcesFor(insertion.originating_index);
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(
        svg_filter_graphs,
        &insertion.svg_clip_resources,
        &resolved_resources.svg_mask_resource,
        resolved_resources.svg_pattern_content_target,
        &resolved_resources.svg_fill_server,
        &resolved_resources.svg_stroke_server,
        &resolved_resources.svg_markers,
        &replaced_image_shader,
    );
    let letter = tree.AddBoxFromStyle(
        unsafe { &mut *parent },
        insertion.originating_id | (1 << 46),
        letter_style,
        &resources,
        None,
        "::first-letter".into(),
        NodeKind::kBox,
        true,
    ) as *mut LayoutObject;
    tree.AddText(
        unsafe { &mut *letter },
        insertion.originating_id | (1 << 45),
        insertion.candidate.prefix.clone(),
        "::first-letter-text".into(),
        std::ptr::null(),
        true,
        std::ptr::null(),
    );
    let remaining = tree.AddTextFromStyle(
        unsafe { &mut *parent },
        remaining_id,
        insertion.candidate.remainder.clone(),
        name.into(),
        insertion.candidate.source_style,
        &resources,
        generated,
    );
    if let Some(node) = insertion.candidate.text_node.filter(|_| !generated) {
        // The remaining-text LayoutTextFragment keeps the Text node
        // (first_letter_pseudo_element.cc, FirstLetterPseudoElement::
        // AttachLayoutTree -> LayoutTextFragment::Create(text_node, ...)).
        LayoutTreeBuilder::SetNode(remaining, document.NodeHandle(node));
    }
    insertion.consumed = true;
}
#[derive(Clone, Copy)]
struct MarkerObjectBits {
    box_bit: u64,
    text_bit: u64,
    suffix_bit: u64,
    image_bit: u64,
}

// cpp: PseudoElement::AttachLayoutTree(kPseudoIdMarker)
// cpp: ListMarker::UpdateMarkerContentIfNeeded
fn AppendListMarker(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    originating_index: usize,
    id: u64,
    parent: *mut LayoutObject,
    item_style: &StyleComputedStyle,
    svg_clip_resources: &layout::values::SvgClipResourceBinding,
    svg_filter_graphs: &std::sync::Arc<
        Vec<layout::values::SvgFilterGraph>,
    >,
    marker_pseudo: Option<&PseudoElement>,
    pseudo_parent: usize,
    name: &str,
    bits: MarkerObjectBits,
) {
    let pseudo_style =
        marker_pseudo.and_then(|pseudo| unsafe { pseudo.computed_style_owner.Get().as_ref() });
    let marker_has_custom_content =
        pseudo_style.is_some_and(|source| !source.ContentBehavesAsNormal());
    let marker_node = document.GeneratedPseudoElement(
        pseudo_parent,
        layout_style::style::computed_style_constants::PseudoId::kPseudoIdMarker,
    );
    let marker_style = pseudo_style
        .or_else(|| marker_node.and_then(|n| document.ResolvedStyleFor(n)?.ComputedStyle()));
    let Some(marker_style) = marker_style else {
        return;
    };
    let marker_image = (!marker_has_custom_content)
        .then(|| layout::values::ProjectListMarkerImage(marker_style))
        .flatten();
    let marker_text = if marker_has_custom_content {
        marker_pseudo.map_or_else(String::new, |pseudo| pseudo.text.clone())
    } else {
        DefaultListMarkerText(document, originating_index, marker_style)
    };
    if !matches!(
        item_style.Display(),
        foundation::EDisplay::kListItem
            | foundation::EDisplay::kInlineListItem
            | foundation::EDisplay::kFlowRootListItem
            | foundation::EDisplay::kInlineFlowRootListItem
    ) || (!marker_has_custom_content && marker_image.is_none() && marker_text.is_empty())
    {
        return;
    }
    let resolved_resources = document.ResolvedStyleResourcesFor(originating_index);
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(
        svg_filter_graphs,
        svg_clip_resources,
        &resolved_resources.svg_mask_resource,
        resolved_resources.svg_pattern_content_target,
        &resolved_resources.svg_fill_server,
        &resolved_resources.svg_stroke_server,
        &resolved_resources.svg_markers,
        &replaced_image_shader,
    );
    tree.WithGeneratedPseudoElementOwner(
        document
            .Node(marker_node.expect("canonical marker owner"))
            .Id(),
        |tree| {
            let marker = tree.AddBoxFromStyle(
                unsafe { &mut *parent },
                document
                    .Node(marker_node.expect("generated marker retains its DOM pseudo owner"))
                    .Id(),
                marker_style,
                &resources,
                None,
                name.into(),
                NodeKind::kListMarker,
                false,
            ) as *mut LayoutObject;
            // MarkerPseudoElement::CreateLayoutObject: node_ is the ::marker
            // PseudoElement (marker_pseudo_element.cc).
            LayoutTreeBuilder::SetNode(
                unsafe { &mut *marker },
                document.NodeHandle(marker_node.expect("canonical marker owner")),
            );
            if marker_has_custom_content {
                let pseudo = marker_pseudo.expect("custom marker content has resolved style");
                if pseudo.content.is_empty() && !marker_text.is_empty() {
                    tree.AddText(
                        unsafe { &mut *marker },
                        id | bits.text_bit,
                        marker_text,
                        format!("{name}-text"),
                        std::ptr::null(),
                        true,
                        std::ptr::null(),
                    );
                }
                for (ordinal, content) in pseudo.content.iter().enumerate() {
                    let sequence = ((ordinal as u64 + 1) & 0x7ff) << 32;
                    match content {
                        PseudoContent::Text(value) if !value.is_empty() => {
                            tree.AddText(
                                unsafe { &mut *marker },
                                id | bits.text_bit | sequence,
                                value.clone(),
                                format!("{name}-text-{ordinal}"),
                                std::ptr::null(),
                                true,
                                std::ptr::null(),
                            );
                        }
                        PseudoContent::Image {
                            resource_id,
                            shader,
                            ..
                        } if *resource_id != 0 || shader.is_some() => {
                            // ImageContentData::CreateLayoutObject: the
                            // generated LayoutImage reads its natural size
                            // from the content's StyleImage.
                            let image_resources =
                        layout::values::StyleResourceBindings::FromParts(
                            svg_filter_graphs,
                            svg_clip_resources,
                            &resolved_resources.svg_mask_resource,
                            resolved_resources.svg_pattern_content_target,
                            &resolved_resources.svg_fill_server,
                            &resolved_resources.svg_stroke_server,
                            &resolved_resources.svg_markers,
                            shader,
                        );
                            tree.AddGeneratedReplacedFromStyle(
                                unsafe { &mut *marker },
                                id | bits.image_bit | sequence,
                                marker_style,
                                &image_resources,
                                (*resource_id != 0).then_some(*resource_id),
                                format!("{name}-image-{ordinal}"),
                            );
                        }
                        _ => {}
                    }
                }
            } else if let Some(image) = marker_image {
                let image_resources =
                    layout::values::StyleResourceBindings::FromParts(
                        svg_filter_graphs,
                        svg_clip_resources,
                        &resolved_resources.svg_mask_resource,
                        resolved_resources.svg_pattern_content_target,
                        &resolved_resources.svg_fill_server,
                        &resolved_resources.svg_stroke_server,
                        &resolved_resources.svg_markers,
                        &image.shader,
                    );
                tree.AddGeneratedReplacedFromStyle(
                    unsafe { &mut *marker },
                    id | bits.image_bit,
                    marker_style,
                    &image_resources,
                    (image.resource_id != 0).then_some(image.resource_id),
                    format!("{name}-image"),
                );
            } else {
                let marker_type = unsafe { marker_style.ListStyleType().Get().as_ref() }
                    .filter(|style| style.IsCounterStyle())
                    .map(|style| style.GetCounterStyleName().Utf8());
                let symbol = marker_type
                    .as_ref()
                    .is_some_and(|name| matches!(name.as_str(), "disc" | "circle" | "square"));
                if symbol && marker_text.ends_with(' ') {
                    tree.AddText(
                        unsafe { &mut *marker },
                        id | bits.text_bit,
                        marker_text[..marker_text.len() - 1].into(),
                        format!("{name}-symbol"),
                        std::ptr::null(),
                        true,
                        std::ptr::null(),
                    );
                    let mut suffix_builder = ComputedStyleBuilder::from_style(marker_style);
                    suffix_builder.SetWidth(&foundation::Length::Fixed(12.0));
                    suffix_builder.SetHeight(&foundation::Length::Fixed(0.0));
                    let suffix = suffix_builder.TakeStyle();
                    tree.AddBoxFromStyle(
                        unsafe { &mut *marker },
                        id | bits.suffix_bit,
                        unsafe { &*suffix },
                        &resources,
                        None,
                        format!("{name}-suffix"),
                        NodeKind::kBox,
                        true,
                    );
                } else {
                    tree.AddText(
                        unsafe { &mut *marker },
                        id | bits.text_bit,
                        marker_text,
                        format!("{name}-text"),
                        std::ptr::null(),
                        true,
                        std::ptr::null(),
                    );
                }
            }
        },
    );
}

// Element::AttachPrecedingPseudoElements/AttachOverscrollPseudoElements,
// element.h:2488-2494; element.cc:6273-6291. The tracker is the sole membership
// owner. The attachment context records aliases to these exact native boxes.
fn AppendOverscrollAreaParents(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    interaction: &UserInteractionState,
    container: usize,
    parent: *mut LayoutObject,
    svg_filter_graphs: &std::sync::Arc<
        Vec<layout::values::SvgFilterGraph>,
    >,
    svg_clip_path_graphs: &std::sync::Arc<
        layout::values::SvgClipResourceSnapshot,
    >,
) {
    if !unsafe { &*parent }.IsBox() {
        return;
    }
    let Some(members) = document.OverscrollMembersDOMSorted(container) else {
        return;
    };
    for &area in members.iter() {
        let Some(pseudo) = document.GeneratedPseudoElement(
            area,
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdOverscrollAreaParent,
        ) else {
            continue;
        };
        let Some(style) = document
            .ResolvedStyleFor(pseudo)
            .and_then(|style| style.ComputedStyle())
        else {
            continue;
        };
        if style.Display() == foundation::EDisplay::kNone {
            continue;
        }
        let clip = super::layout_object_tree_builder::svg_clip_resource_binding(
            style,
            svg_clip_path_graphs,
            document.SVGResourceScope(area),
        );
        let resolved = document.ResolvedStyleResourcesFor(area);
        let image = None;
        let resources = layout::values::StyleResourceBindings::FromParts(
            svg_filter_graphs,
            &clip,
            &resolved.svg_mask_resource,
            resolved.svg_pattern_content_target,
            &resolved.svg_fill_server,
            &resolved.svg_stroke_server,
            &resolved.svg_markers,
            &image,
        );
        let id = document.Node(pseudo).Id();
        let object = tree.WithGeneratedPseudoElementOwner(id, |tree| {
            tree.AddBoxFromStyle(
                unsafe { &mut *parent },
                id,
                style,
                &resources,
                None,
                "::-internal-overscroll-area-parent".into(),
                NodeKind::kBox,
                false,
            ) as *mut LayoutObject
        });
        // PseudoElement::AttachLayoutTree: the box's node_ is the
        // PseudoElement (pseudo_element.cc).
        LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(pseudo));
        tree.BindOverscrollAreaParent(document.Node(area).Id(), object);
    }
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:1167-1206
fn AppendPseudoElement(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    originating_index: usize,
    id: u64,
    parent: *mut LayoutObject,
    pseudo: Option<&PseudoElement>,
    before: bool,
    mut first: Option<&mut FirstLetterInsertion<'_>>,
    svg_filter_graphs: &std::sync::Arc<
        Vec<layout::values::SvgFilterGraph>,
    >,
    svg_clip_path_graphs: &std::sync::Arc<
        layout::values::SvgClipResourceSnapshot,
    >,
) {
    let Some(p) = pseudo else {
        return;
    };
    let text_bit = 1u64 << if before { 49 } else { 47 };
    let name = if before { "::before" } else { "::after" };
    let Some(source) = (unsafe { p.computed_style_owner.Get().as_ref() }) else {
        return;
    };
    let clip_resources = super::layout_object_tree_builder::svg_clip_resource_binding(
        source,
        svg_clip_path_graphs,
        document.SVGResourceScope(originating_index),
    );
    let resolved_resources = document.ResolvedStyleResourcesFor(originating_index);
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(
        svg_filter_graphs,
        &clip_resources,
        &resolved_resources.svg_mask_resource,
        resolved_resources.svg_pattern_content_target,
        &resolved_resources.svg_fill_server,
        &resolved_resources.svg_stroke_server,
        &resolved_resources.svg_markers,
        &replaced_image_shader,
    );
    let pseudo_node = document
        .GeneratedPseudoElement(
            originating_index,
            if before {
                layout_style::style::computed_style_constants::PseudoId::kPseudoIdBefore
            } else {
                layout_style::style::computed_style_constants::PseudoId::kPseudoIdAfter
            },
        )
        .expect("style-generated pseudo has a canonical DOM owner");
    tree.WithGeneratedPseudoElementOwner(document.Node(pseudo_node).Id(), |tree| {
        let object = if p.display_contents {
            parent
        } else {
            let object = tree.AddBoxFromStyle(
                unsafe { &mut *parent },
                document.Node(pseudo_node).Id(),
                source,
                &resources,
                None,
                name.into(),
                NodeKind::kBox,
                false,
            ) as *mut LayoutObject;
            // PseudoElement::AttachLayoutTree: the ::before/::after box's
            // node_ is the PseudoElement (pseudo_element.cc).
            LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(pseudo_node));
            object
        };
        AppendListMarker(
            tree,
            document,
            originating_index,
            id,
            object,
            source,
            &clip_resources,
            svg_filter_graphs,
            p.marker.as_deref(),
            pseudo_node,
            if before {
                "::before::marker"
            } else {
                "::after::marker"
            },
            if before {
                MarkerObjectBits {
                    box_bit: 1 << 59,
                    text_bit: 1 << 57,
                    suffix_bit: 1 << 55,
                    image_bit: 1 << 53,
                }
            } else {
                MarkerObjectBits {
                    box_bit: 1 << 58,
                    text_bit: 1 << 56,
                    suffix_bit: 1 << 54,
                    image_bit: 1 << 52,
                }
            },
        );
        // Older fixtures may still construct the concatenated text projection
        // directly. Production style resolution retains the ordered ContentData
        // chain below, matching PseudoElement::AttachLayoutTree.
        if p.content.is_empty() && !p.text.is_empty() {
            let first = first.as_deref_mut().filter(|f| {
                !f.consumed
                    && f.candidate
                        .generated
                        .is_some_and(|candidate| std::ptr::eq(candidate, p))
            });
            if let Some(first) = first {
                AppendInitialLetter(
                    tree,
                    document,
                    object,
                    first,
                    id | text_bit,
                    &format!("{name}-text"),
                    true,
                    svg_filter_graphs,
                );
            } else {
                if p.display_contents {
                    tree.AddTextFromStyle(
                        unsafe { &mut *object },
                        id | text_bit,
                        p.text.clone(),
                        format!("{name}-text"),
                        source,
                        &resources,
                        true,
                    );
                } else {
                    tree.AddText(
                        unsafe { &mut *object },
                        id | text_bit,
                        p.text.clone(),
                        format!("{name}-text"),
                        std::ptr::null(),
                        true,
                        std::ptr::null(),
                    );
                }
            }
            return;
        }
        let mut first_consumed_all_text = false;
        for (ordinal, content) in p.content.iter().enumerate() {
            let sequence = ((ordinal as u64 + 1) & 0x7ff) << 32;
            match content {
                PseudoContent::Text(value) if !value.is_empty() => {
                    if first_consumed_all_text {
                        continue;
                    }
                    let first = first.as_deref_mut().filter(|f| {
                        !f.consumed
                            && f.candidate
                                .generated
                                .is_some_and(|candidate| std::ptr::eq(candidate, p))
                    });
                    if let Some(first) = first {
                        // The current first-letter adapter reasons over the
                        // concatenated textual view. Emit it once and let the
                        // existing split preserve that behavior.
                        AppendInitialLetter(
                            tree,
                            document,
                            object,
                            first,
                            id | text_bit,
                            &format!("{name}-text"),
                            true,
                            svg_filter_graphs,
                        );
                        first_consumed_all_text = true;
                    } else {
                        if p.display_contents {
                            tree.AddTextFromStyle(
                                unsafe { &mut *object },
                                id | text_bit | sequence,
                                value.clone(),
                                format!("{name}-text-{ordinal}"),
                                source,
                                &resources,
                                true,
                            );
                        } else {
                            tree.AddText(
                                unsafe { &mut *object },
                                id | text_bit | sequence,
                                value.clone(),
                                format!("{name}-text-{ordinal}"),
                                std::ptr::null(),
                                true,
                                std::ptr::null(),
                            );
                        }
                    }
                }
                PseudoContent::Image {
                    resource_id,
                    shader,
                    ..
                } if *resource_id != 0 || shader.is_some() => {
                    // ImageContentData::CreateLayoutObject: the generated
                    // LayoutImage reads its natural size from the content's
                    // StyleImage.
                    let image_bit = 1u64 << if before { 44 } else { 43 };
                    let image_resources =
                        layout::values::StyleResourceBindings::FromParts(
                            svg_filter_graphs,
                            &clip_resources,
                            &resolved_resources.svg_mask_resource,
                            resolved_resources.svg_pattern_content_target,
                            &resolved_resources.svg_fill_server,
                            &resolved_resources.svg_stroke_server,
                            &resolved_resources.svg_markers,
                            shader,
                        );
                    tree.AddGeneratedReplacedFromStyle(
                        unsafe { &mut *object },
                        id | image_bit | sequence,
                        source,
                        &image_resources,
                        (*resource_id != 0).then_some(*resource_id),
                        format!("{name}-image-{ordinal}"),
                    );
                }
                _ => {}
            }
        }
    });
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:1208-1485
fn AppendChildren<'a>(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &'a Document,
    interaction: &UserInteractionState,
    index: usize,
    parent: *mut LayoutObject,
    flattened: Option<(usize, &'a StyleComputedStyle)>,
    first: Option<&mut FirstLetterInsertion<'a>>,
    svg_filter_graphs: &std::sync::Arc<
        Vec<layout::values::SvgFilterGraph>,
    >,
    svg_clip_path_graphs: &std::sync::Arc<
        layout::values::SvgClipResourceSnapshot,
    >,
) {
    let children = AttachmentChildren(document, index);
    AppendSelectedChildren(
        tree,
        document,
        interaction,
        index,
        parent,
        flattened,
        first,
        svg_filter_graphs,
        svg_clip_path_graphs,
        &children,
    );
}

fn AppendSelectedChildren<'a>(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &'a Document,
    interaction: &UserInteractionState,
    index: usize,
    parent: *mut LayoutObject,
    flattened: Option<(usize, &'a StyleComputedStyle)>,
    mut first: Option<&mut FirstLetterInsertion<'a>>,
    svg_filter_graphs: &std::sync::Arc<
        Vec<layout::values::SvgFilterGraph>,
    >,
    svg_clip_path_graphs: &std::sync::Arc<
        layout::values::SvgClipResourceSnapshot,
    >,
    children: &[usize],
) {
    let dom_parent = document.Node(index);
    // The original host/slot remains the inheritance and attachment context;
    // its ShadowRoot fragment is a carrier, never a styled layout parent.
    for &child in children {
        let node = document.Node(child);
        // Element::AttachLayoutTree redirects only this area's attachment; its
        // DOM/flat-tree parent still supplies style and metadata relationships.
        let parent = tree.OverscrollAreaParent(node.Id()).unwrap_or(parent);

        if node.Type() == DOMNodeType::kText {
            // SVG character data creates layout text only in SVG text-content
            // elements. Text under <g>, <defs>, shapes, etc. stays in the DOM
            // but is not a child of SVGContentContainer in Chromium.
            let svg_text_parent = dom_parent.Namespace() == DOMNamespace::kSVG
                && matches!(dom_parent.Name(), "text" | "tspan" | "textPath" | "a");
            if dom_parent.Namespace() == DOMNamespace::kSVG && !svg_text_parent {
                continue;
            }
            let style = flattened.or_else(|| {
                document
                    .ResolvedStyleFor(index)
                    .and_then(|resolved| unsafe {
                        resolved
                            .computed_style_owner
                            .Get()
                            .as_ref()
                            .map(|style| (index, style))
                    })
            });
            let preserves_breaks = style.is_some_and(|(_, style)| style.ShouldPreserveBreaks());
            if !preserves_breaks
                && contains_only_collapsible_whitespace(node.Data())
                && SuppressesCollapsibleWhitespaceChildren(document, index, tree, unsafe {
                    &*parent
                })
            {
                continue;
            }
            if let Some(letter) = first
                .as_deref_mut()
                .filter(|f| !f.consumed && f.candidate.text_node == Some(child))
            {
                AppendInitialLetter(
                    tree,
                    document,
                    parent,
                    letter,
                    node.Id(),
                    "#text",
                    false,
                    svg_filter_graphs,
                );
            } else if !node.Data().is_empty() {
                if let Some((style_index, style)) = style {
                    let clip = super::layout_object_tree_builder::svg_clip_resource_binding(
                        style,
                        svg_clip_path_graphs,
                        document.SVGResourceScope(style_index),
                    );
                    let resolved_resources = document.ResolvedStyleResourcesFor(style_index);
                    let replaced_image_shader = None;
                    let resources =
                        layout::values::StyleResourceBindings::FromParts(
                            svg_filter_graphs,
                            &clip,
                            &resolved_resources.svg_mask_resource,
                            resolved_resources.svg_pattern_content_target,
                            &resolved_resources.svg_fill_server,
                            &resolved_resources.svg_stroke_server,
                            &resolved_resources.svg_markers,
                            &replaced_image_shader,
                        );
                    let object = tree.AddTextFromStyle(
                        unsafe { &mut *parent },
                        node.Id(),
                        node.Data().into(),
                        "#text".into(),
                        style,
                        &resources,
                        false,
                    );
                    // LayoutText(Node*): node_ is the Text node
                    // (layout_text.cc LayoutText::LayoutText).
                    LayoutTreeBuilder::SetNode(object, document.NodeHandle(child));
                } else {
                    let object = tree.AddText(
                        unsafe { &mut *parent },
                        node.Id(),
                        node.Data().into(),
                        "#text".into(),
                        std::ptr::null(),
                        false,
                        std::ptr::null(),
                    );
                    // LayoutText(Node*): node_ is the Text node
                    // (layout_text.cc LayoutText::LayoutText).
                    LayoutTreeBuilder::SetNode(object, document.NodeHandle(child));
                }
            }
            continue;
        }
        if node.Type() != DOMNodeType::kElement {
            continue;
        }
        // HTMLNoScriptElement::LayoutObjectIsNeeded: preserve its DOM and
        // canonical style, while script-enabled documents create no layout subtree.
        if node.IsHTMLElement("noscript") && document.ScriptingEnabled() {
            continue;
        }
        if node.IsElement("textPath", DOMNamespace::kSVG)
            && !svg_text_path_layout_needed(dom_parent.Namespace(), dom_parent.Name(), unsafe {
                &*parent
            })
        {
            continue;
        }
        if node.Namespace() == DOMNamespace::kSVG
            && matches!(node.Name(), "title" | "desc" | "metadata")
        {
            continue;
        }
        let Some(resolved) = document.ResolvedStyleFor(child) else {
            continue;
        };
        let Some(source_style) = (unsafe { resolved.computed_style_owner.Get().as_ref() }) else {
            continue;
        };
        if !resolved.generates_box {
            if matches!(
                document.InputType(child),
                Some(
                    DOMInputType::kHidden
                        | DOMInputType::kColor
                        | DOMInputType::kFile
                        | DOMInputType::kImage
                )
            ) {
                document
                    .AttributeLifecycle()
                    .RecordInputAttached(node.Id(), None);
            }
            if resolved.display_contents {
                AppendPseudoElement(
                    tree,
                    document,
                    child,
                    node.Id(),
                    parent,
                    resolved.before.as_ref(),
                    true,
                    first.as_deref_mut(),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
                AppendChildren(
                    tree,
                    document,
                    interaction,
                    child,
                    parent,
                    Some((child, source_style)),
                    first.as_deref_mut(),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
                AppendPseudoElement(
                    tree,
                    document,
                    child,
                    node.Id(),
                    parent,
                    resolved.after.as_ref(),
                    false,
                    first.as_deref_mut(),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
            }
            continue;
        }
        let clip_resources = super::layout_object_tree_builder::svg_clip_resource_binding(
            source_style,
            svg_clip_path_graphs,
            document.SVGResourceScope(child),
        );
        let kind = ElementKind(document, child, &ComputedStyle::default(), Some(source_style));
        let range = document.InputType(child) == Some(DOMInputType::kRange);
        let file = document.InputType(child) == Some(DOMInputType::kFile);
        let select = node.IsHTMLElement("select");
        let menu = select && document.SelectUsesMenuList(child);
        let select_list = select && !menu;
        let adjusted_style = if (range || select_list) && source_style.Height().IsAuto() {
            let mut builder = ComputedStyleBuilder::from_style(source_style);
            let height = if range {
                16.0
            } else {
                positive_attribute_integer(node, "size", 4) as f32
                    * source_style.ComputedLineHeight()
                    + 2.0
            };
            builder.SetHeight(&foundation::Length::Fixed(height));
            builder.TakeStyle()
        } else {
            std::ptr::null_mut()
        };
        let attached_style = unsafe { adjusted_style.as_ref() }.unwrap_or(source_style);
        let resolved_resources = document.ResolvedStyleResourcesFor(child);
        let replaced_image_shader = None;
        let resources = layout::values::StyleResourceBindings::FromParts(
            svg_filter_graphs,
            &clip_resources,
            &resolved_resources.svg_mask_resource,
            resolved_resources.svg_pattern_content_target,
            &resolved_resources.svg_fill_server,
            &resolved_resources.svg_stroke_server,
            &resolved_resources.svg_markers,
            &replaced_image_shader,
        );
        let broken_image_resources = document.HTMLImageBrokenResources(child);
        let image_resource_update = (kind == NodeKind::kReplaced
            && (node.Name() == "img" || document.InputType(child) == Some(DOMInputType::kImage)))
        .then(|| document.ImageLoaderLayoutUpdate(child))
        .flatten();
        let image_resource_id = image_resource_update
            .as_ref()
            .and_then(|update| update.content.as_ref())
            .and_then(|content| content.Metadata())
            .map(|image| image.id)
            .or_else(|| {
                broken_image_resources
                    .as_ref()
                    .and_then(|variants| tree.SelectedBrokenImageResourceId(variants))
            });
        let created_before = tree.CreatedObjectCount();
        let object = if matches!(kind, NodeKind::kReplaced | NodeKind::kFrame) {
            tree.AddReplacedFromStyle(
                unsafe { &mut *parent },
                node.Id(),
                attached_style,
                &resources,
                image_resource_id,
                node.Name().into(),
                kind,
            )
        } else {
            tree.AddBoxFromStyle(
                unsafe { &mut *parent },
                node.Id(),
                attached_style,
                &resources,
                image_resource_id,
                node.Name().into(),
                kind,
                false,
            )
        } as *mut LayoutObject;
        // Element::CreateLayoutObject -> LayoutObject(Node*): node_ is the
        // element, set before attachment reads GetNode
        // (layout_tree_builder.cc LayoutTreeBuilderForElement::CreateLayoutObject).
        LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(child));
        LayoutTreeBuilder::BeginElementLayoutTreeAttachment(unsafe { &mut *object });
        let newly_attached_media =
            tree.CreatedObjectCount() != created_before && document.IsMediaElement(child);
        let newly_attached_input = tree.CreatedObjectCount() != created_before
            && matches!(
                document.InputType(child),
                Some(
                    DOMInputType::kHidden
                        | DOMInputType::kColor
                        | DOMInputType::kFile
                        | DOMInputType::kImage
                )
            );
        if let Some(variants) = broken_image_resources {
            tree.UseBrokenImageResource(unsafe { &mut *object }, variants);
        } else if let Some(update) = image_resource_update {
            LayoutTreeBuilder::UpdateHTMLImageResource(unsafe { &mut *object }, update);
        }
        if range {
            let mut track_builder = ComputedStyleBuilder::from_style(attached_style);
            track_builder.SetDisplay(foundation::EDisplay::kFlex);
            track_builder.SetHeight(&foundation::Length::Fixed(16.0));
            track_builder.SetWidth(&foundation::Length::Percent(100.0));
            let track_style = track_builder.TakeStyle();
            let track = tree.AddBoxFromStyle(
                unsafe { &mut *object },
                node.Id() | (1 << 61),
                unsafe { &*track_style },
                &resources,
                None,
                "::-webkit-slider-container".into(),
                NodeKind::kBox,
                false,
            ) as *mut LayoutObject;
            let mut thumb_builder = ComputedStyleBuilder::from_style(unsafe { &*track_style });
            thumb_builder.SetWidth(&foundation::Length::Fixed(16.0));
            thumb_builder.SetHeight(&foundation::Length::Fixed(16.0));
            thumb_builder.SetEffectiveAppearance(AppearanceValue::kSliderThumbHorizontal);
            let thumb_style = thumb_builder.TakeStyle();
            tree.AddBoxFromStyle(
                unsafe { &mut *track },
                node.Id() | (1 << 60),
                unsafe { &*thumb_style },
                &resources,
                None,
                "::-webkit-slider-thumb".into(),
                NodeKind::kSliderThumb,
                false,
            );
        }
        if file {
            // FileInputType owns real UA-shadow nodes. Project their resolved
            // styles and stable node identities instead of fabricating a
            // second button/status subtree at layout time.
            let button_index = document
                .FileUploadButtonElement(child)
                .expect("file input must retain its upload button");
            let button_node = document.Node(button_index);
            if let Some(button_resolved) = document
                .ResolvedStyleFor(button_index)
                .filter(|style| style.generates_box)
            {
                let button_source = unsafe { button_resolved.computed_style_owner.Get().as_ref() }
                    .expect("resolved file button style must be owned");
                let button_clip = super::layout_object_tree_builder::svg_clip_resource_binding(
                    button_source,
                    svg_clip_path_graphs,
                    document.SVGResourceScope(button_index),
                );
                let button_resolved_resources = document.ResolvedStyleResourcesFor(button_index);
                let replaced_image_shader = None;
                let button_resources =
                    layout::values::StyleResourceBindings::FromParts(
                        svg_filter_graphs,
                        &button_clip,
                        &button_resolved_resources.svg_mask_resource,
                        button_resolved_resources.svg_pattern_content_target,
                        &button_resolved_resources.svg_fill_server,
                        &button_resolved_resources.svg_stroke_server,
                        &button_resolved_resources.svg_markers,
                        &replaced_image_shader,
                    );
                let button = tree.AddBoxFromStyle(
                    unsafe { &mut *object },
                    button_node.Id(),
                    button_source,
                    &button_resources,
                    None,
                    "::-webkit-file-upload-button".into(),
                    NodeKind::kFormControl,
                    false,
                ) as *mut LayoutObject;
                let label = attribute(button_node, "value").unwrap_or_default();
                if !label.is_empty() {
                    tree.AddText(
                        unsafe { &mut *button },
                        button_node.Id() | (1 << 58),
                        label.into(),
                        "::file-upload-label".into(),
                        std::ptr::null(),
                        false,
                        std::ptr::null(),
                    );
                }
            }
            let status_index = document
                .FileStatusElement(child)
                .expect("file input must retain its status element");
            let status_node = document.Node(status_index);
            if let Some(status_resolved) = document
                .ResolvedStyleFor(status_index)
                .filter(|style| style.generates_box)
            {
                let status_source = unsafe { status_resolved.computed_style_owner.Get().as_ref() };
                let status_source =
                    status_source.expect("resolved file status style must be owned");
                let status_clip = super::layout_object_tree_builder::svg_clip_resource_binding(
                    status_source,
                    svg_clip_path_graphs,
                    document.SVGResourceScope(status_index),
                );
                let status_resolved_resources = document.ResolvedStyleResourcesFor(status_index);
                let replaced_image_shader = None;
                let status_resources =
                    layout::values::StyleResourceBindings::FromParts(
                        svg_filter_graphs,
                        &status_clip,
                        &status_resolved_resources.svg_mask_resource,
                        status_resolved_resources.svg_pattern_content_target,
                        &status_resolved_resources.svg_fill_server,
                        &status_resolved_resources.svg_stroke_server,
                        &status_resolved_resources.svg_markers,
                        &replaced_image_shader,
                    );
                let status = tree.AddBoxFromStyle(
                    unsafe { &mut *object },
                    status_node.Id(),
                    status_source,
                    &status_resources,
                    None,
                    "::file-status".into(),
                    NodeKind::kBox,
                    false,
                ) as *mut LayoutObject;
                for &text_index in status_node.Children() {
                    let text = document.Node(text_index);
                    if text.Type() == DOMNodeType::kText && !text.Data().is_empty() {
                        tree.AddText(
                            unsafe { &mut *status },
                            text.Id(),
                            text.Data().into(),
                            "::file-status-label".into(),
                            std::ptr::null(),
                            false,
                            std::ptr::null(),
                        );
                    }
                }
            }
        }
        let input_type = document.InputType(child);
        if matches!(
            input_type,
            Some(DOMInputType::kButton | DOMInputType::kSubmit | DOMInputType::kReset)
        ) {
            let label = attribute(node, "value").unwrap_or(
                if input_type == Some(DOMInputType::kSubmit) {
                    "Submit"
                } else if input_type == Some(DOMInputType::kReset) {
                    "Reset"
                } else {
                    ""
                },
            );
            if !label.is_empty() {
                tree.AddText(
                    unsafe { &mut *object },
                    node.Id() | (1 << 55),
                    label.into(),
                    "::button-label".into(),
                    std::ptr::null(),
                    false,
                    std::ptr::null(),
                );
            }
        }
        if menu {
            let mut inner_builder = ComputedStyleBuilder::from_style(attached_style);
            inner_builder.SetDisplay(foundation::EDisplay::kBlock);
            inner_builder.SetFlexGrow(1.0);
            inner_builder.SetFlexShrink(1.0);
            inner_builder.SetMinWidth(&foundation::Length::Fixed(0.0));
            inner_builder.SetOverflowX(foundation::EOverflow::kHidden);
            inner_builder.SetOverflowY(foundation::EOverflow::kHidden);
            let inner_style = inner_builder.TakeStyle();
            let inner = tree.AddBoxFromStyle(
                unsafe { &mut *object },
                node.Id() | (1 << 52),
                unsafe { &*inner_style },
                &resources,
                None,
                "::-internal-select-inner-element".into(),
                NodeKind::kBox,
                false,
            ) as *mut LayoutObject;
            tree.AddText(
                unsafe { &mut *inner },
                node.Id() | (1 << 51),
                SelectDisplayedText(document, child),
                "::select-value".into(),
                std::ptr::null(),
                false,
                std::ptr::null(),
            );
        }
        let textarea = node.IsHTMLElement("textarea");
        if input_type.is_some_and(DOMInputType::IsTextFieldInputType) || textarea {
            let suggested = document.SuggestedValue(child);
            if let Some(placeholder) = document.TextControlPlaceholderElement(child) {
                if let Some(placeholder_resolved) = document
                    .ResolvedStyleFor(placeholder)
                    .filter(|style| style.generates_box)
                {
                    let placeholder_style = unsafe {
                        placeholder_resolved
                            .computed_style_owner
                            .Get()
                            .as_ref()
                            .expect("resolved text-control placeholder style must be owned")
                    };
                    let placeholder_clip =
                        super::layout_object_tree_builder::svg_clip_resource_binding(
                            placeholder_style,
                            svg_clip_path_graphs,
                            document.SVGResourceScope(placeholder),
                        );
                    let placeholder_resolved_resources =
                        document.ResolvedStyleResourcesFor(placeholder);
                    let replaced_image_shader = None;
                    let placeholder_resources =
                        layout::values::StyleResourceBindings::FromParts(
                            svg_filter_graphs,
                            &placeholder_clip,
                            &placeholder_resolved_resources.svg_mask_resource,
                            placeholder_resolved_resources.svg_pattern_content_target,
                            &placeholder_resolved_resources.svg_fill_server,
                            &placeholder_resolved_resources.svg_stroke_server,
                            &placeholder_resolved_resources.svg_markers,
                            &replaced_image_shader,
                        );
                    let placeholder_object = tree.AddBoxFromStyle(
                        unsafe { &mut *object },
                        document.Node(placeholder).Id(),
                        placeholder_style,
                        &placeholder_resources,
                        None,
                        "::placeholder".into(),
                        NodeKind::kBox,
                        false,
                    ) as *mut LayoutObject;
                    for &text_index in document.Node(placeholder).Children() {
                        let text = document.Node(text_index);
                        if text.Type() == DOMNodeType::kText && !text.Data().is_empty() {
                            tree.AddText(
                                unsafe { &mut *placeholder_object },
                                text.Id(),
                                text.Data().into(),
                                if suggested.is_some_and(|value| !value.is_empty()) {
                                    "::-internal-input-suggested"
                                } else {
                                    "::placeholder"
                                }
                                .into(),
                                std::ptr::null(),
                                false,
                                std::ptr::null(),
                            );
                        }
                    }
                }
            }
            let editor_index = document
                .TextControlInnerEditorElement(child)
                .expect("text control UA shadow tree must retain an inner editor");
            let editor_resolved = document
                .ResolvedStyleFor(editor_index)
                .filter(|style| style.generates_box)
                .expect("text-control inner editor must generate a layout box");
            let editor_style = unsafe {
                editor_resolved
                    .computed_style_owner
                    .Get()
                    .as_ref()
                    .expect("resolved text-control inner editor style must be owned")
            };
            let editor_clip = super::layout_object_tree_builder::svg_clip_resource_binding(
                editor_style,
                svg_clip_path_graphs,
                document.SVGResourceScope(editor_index),
            );
            let editor_resolved_resources = document.ResolvedStyleResourcesFor(editor_index);
            let replaced_image_shader = None;
            let editor_resources =
                layout::values::StyleResourceBindings::FromParts(
                    svg_filter_graphs,
                    &editor_clip,
                    &editor_resolved_resources.svg_mask_resource,
                    editor_resolved_resources.svg_pattern_content_target,
                    &editor_resolved_resources.svg_fill_server,
                    &editor_resolved_resources.svg_stroke_server,
                    &editor_resolved_resources.svg_markers,
                    &replaced_image_shader,
                );
            let editor = tree.AddBoxFromStyle(
                unsafe { &mut *object },
                document.Node(editor_index).Id(),
                editor_style,
                &editor_resources,
                None,
                "::-webkit-textfield-editor".into(),
                NodeKind::kBox,
                false,
            ) as *mut LayoutObject;
            // TextControlElement owns the UA Text/BR nodes. Keeping their DOM
            // identities here makes fragments, hit testing and live IME ranges
            // refer to the same editor instead of a synthesized value leaf.
            for &editor_child in document.Node(editor_index).Children() {
                let editor_node = document.Node(editor_child);
                if editor_node.Type() == DOMNodeType::kText {
                    if !editor_node.Data().is_empty() {
                        tree.AddText(
                            unsafe { &mut *editor },
                            editor_node.Id(),
                            editor_node.Data().into(),
                            "::text-control-value".into(),
                            std::ptr::null(),
                            false,
                            std::ptr::null(),
                        );
                    }
                } else if editor_node.IsHTMLElement("br") {
                    let mut break_builder = ComputedStyleBuilder::from_style(editor_style);
                    break_builder.SetDisplay(foundation::EDisplay::kInline);
                    break_builder.ResetWidth();
                    let break_style = break_builder.TakeStyle();
                    tree.AddBoxFromStyle(
                        unsafe { &mut *editor },
                        editor_node.Id(),
                        unsafe { &*break_style },
                        &editor_resources,
                        None,
                        if document.TextControlIsPlaceholderBreak(editor_child) {
                            "::text-control-placeholder-break"
                        } else {
                            "::text-control-line-break"
                        }
                        .into(),
                        NodeKind::kLineBreak,
                        false,
                    );
                }
            }
        }
        AppendOverscrollAreaParents(
            tree,
            document,
            interaction,
            child,
            object,
            svg_filter_graphs,
            svg_clip_path_graphs,
        );
        AppendListMarker(
            tree,
            document,
            child,
            node.Id(),
            object,
            source_style,
            &clip_resources,
            svg_filter_graphs,
            resolved.marker.as_ref(),
            child,
            "::marker",
            MarkerObjectBits {
                box_bit: 1 << 63,
                text_bit: 1 << 62,
                suffix_bit: 1 << 61,
                image_bit: 1 << 60,
            },
        );
        if !matches!(kind, NodeKind::kReplaced | NodeKind::kFrame) && !textarea && !menu && !range {
            let mut own_first = if CanonicalIsBlockContainer(source_style.Display()) {
                resolved.first_letter.as_ref().and_then(|pseudo| {
                    FindFirstLetterCandidate(document, child, source_style).map(|candidate| {
                        FirstLetterInsertion {
                            originating_index: child,
                            originating_id: node.Id(),
                            svg_clip_resources: clip_resources.clone(),
                            pseudo,
                            candidate,
                            consumed: false,
                        }
                    })
                })
            } else {
                None
            };
            if let Some(own) = own_first.as_mut() {
                AppendPseudoElement(
                    tree,
                    document,
                    child,
                    node.Id(),
                    object,
                    resolved.before.as_ref(),
                    true,
                    Some(own),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
                AppendChildren(
                    tree,
                    document,
                    interaction,
                    child,
                    object,
                    None,
                    Some(own),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
                AppendPseudoElement(
                    tree,
                    document,
                    child,
                    node.Id(),
                    object,
                    resolved.after.as_ref(),
                    false,
                    Some(own),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
            } else {
                AppendPseudoElement(
                    tree,
                    document,
                    child,
                    node.Id(),
                    object,
                    resolved.before.as_ref(),
                    true,
                    first.as_deref_mut(),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
                AppendChildren(
                    tree,
                    document,
                    interaction,
                    child,
                    object,
                    None,
                    first.as_deref_mut(),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
                AppendPseudoElement(
                    tree,
                    document,
                    child,
                    node.Id(),
                    object,
                    resolved.after.as_ref(),
                    false,
                    first.as_deref_mut(),
                    svg_filter_graphs,
                    svg_clip_path_graphs,
                );
            }
        }
        LayoutTreeBuilder::FinishElementLayoutTreeAttachment(unsafe { &mut *object });
        if newly_attached_media {
            document.AttributeLifecycle().RecordMediaAttached(node.Id());
        }
        if newly_attached_input {
            document
                .AttributeLifecycle()
                .RecordInputAttached(node.Id(), Some(unsafe { &*object }.IsLayoutImage()));
        }
    }
}

// cpp: dom_to_layout/layout_object_tree_builder.h:23-26
// cpp: dom_to_layout/layout_object_tree_builder.cc:1487-1539
/// Document::AttachLayoutTree (core/dom/document.cc:3306) /
/// StyleEngine::RebuildLayoutTree from the document root, inside one
/// `LayoutMutation::TreeUpdate` transaction: attach the whole document
/// through Layout's LayoutTreeBuilder. Layout reconciles against its resident
/// tree, so compatible objects keep their identity.
pub fn AttachLayoutTree(
    owner: &DOM,
    interaction: &UserInteractionState,
    update: &mut LayoutTreeUpdate<'_>,
) {
    let _heap_scope = foundation::LayoutHeapScope::new();
    let projection = |mut tree: &mut LayoutTreeBuilder<'_>| {
        let document = owner.GetDocument();
        tree.Reattach(
            &document
                .StyleState()
                .layout_reattach_nodes
                .iter()
                .copied()
                .collect::<Vec<_>>(),
        );
        let svg_filter_graphs = dom_node::layout_mapping::svg_filter_graph::build_persistent(document);
        let svg_clip_path_graphs = document
            .SVGResources()
            .cloned()
            .unwrap_or_else(|| dom_node::layout_mapping::svg_clip_path_graph::build_persistent(document));
        let index = document
            .Node(document.Root())
            .Children()
            .iter()
            .copied()
            .find(|&i| document.Node(i).Type() == DOMNodeType::kElement);
        // Blink creates the document's LayoutView before a document element
        // exists. Synchronous geometry/scroll getters can enter this lifecycle
        // while response bytes have not yet produced any HTML nodes.
        let Some(index) = index else {
            let root = tree.CreateRootDefault(
                document.Node(document.Root()).Id(),
                &ComputedStyle::default(),
            );
            // LayoutView(ContainerNode* document): node_ is the Document
            // (layout_view.cc LayoutView::LayoutView).
            LayoutTreeBuilder::SetNode(root, document.RootHandle());
            return;
        };
        if document.DocumentType(document.Root())
            == crate::persistent_document::DOMDocumentType::kSVG
        {
            // Document::Initialize cc:3298-3306 creates the view separately;
            // SVGSVGElement creates its own LayoutSVGRoot below that view.
            let style = document
                .ViewportStyle()
                .expect("SVG Document viewport style owner");
            let input = ComputedStyle {
                style: style.Get(),
                ..Default::default()
            };
            let view = tree.CreateRootDefault(document.Node(document.Root()).Id(), &input)
                as *mut LayoutObject;
            LayoutTreeBuilder::SetNode(unsafe { &mut *view }, document.RootHandle());
            AppendSelectedChildren(
                &mut tree,
                document,
                interaction,
                document.Root(),
                view,
                None,
                None,
                &svg_filter_graphs,
                &svg_clip_path_graphs,
                &[index],
            );
            return;
        }
        let node = document.Node(index);
        let Some(resolved) = document.ResolvedStyleFor(index) else {
            let root = tree.CreateRootDefault(
                document.Node(document.Root()).Id(),
                &ComputedStyle::default(),
            );
            // LayoutView(ContainerNode* document): node_ is the Document
            // (layout_view.cc LayoutView::LayoutView).
            LayoutTreeBuilder::SetNode(root, document.RootHandle());
            return;
        };
        if !resolved.generates_box {
            let root = tree.CreateRootDefault(
                document.Node(document.Root()).Id(),
                &ComputedStyle::default(),
            );
            // LayoutView(ContainerNode* document): node_ is the Document
            // (layout_view.cc LayoutView::LayoutView).
            LayoutTreeBuilder::SetNode(root, document.RootHandle());
            return;
        }
        let Some(source_style) = (unsafe { resolved.computed_style_owner.Get().as_ref() }) else {
            let root = tree.CreateRootDefault(
                document.Node(document.Root()).Id(),
                &ComputedStyle::default(),
            );
            // LayoutView(ContainerNode* document): node_ is the Document
            // (layout_view.cc LayoutView::LayoutView).
            LayoutTreeBuilder::SetNode(root, document.RootHandle());
            return;
        };
        let root_clip_resources = super::layout_object_tree_builder::svg_clip_resource_binding(
            source_style,
            &svg_clip_path_graphs,
            document.SVGResourceScope(index),
        );
        let resolved_resources = document.ResolvedStyleResourcesFor(index);
        let replaced_image_shader = None;
        let root_resources = layout::values::StyleResourceBindings::FromParts(
            &svg_filter_graphs,
            &root_clip_resources,
            &resolved_resources.svg_mask_resource,
            resolved_resources.svg_pattern_content_target,
            &resolved_resources.svg_fill_server,
            &resolved_resources.svg_stroke_server,
            &resolved_resources.svg_markers,
            &replaced_image_shader,
        );
        let root = tree.CreateRootFromStyle(
            node.Id(),
            source_style,
            &root_resources,
            None,
            node.Name().into(),
        ) as *mut LayoutObject;
        LayoutTreeBuilder::SetNode(unsafe { &mut *root }, document.NodeHandle(index));
        LayoutTreeBuilder::BeginElementLayoutTreeAttachment(unsafe { &mut *root });
        let mut first = resolved.first_letter.as_ref().and_then(|pseudo| {
            FindFirstLetterCandidate(document, index, source_style).map(|candidate| {
                FirstLetterInsertion {
                    originating_index: index,
                    originating_id: node.Id(),
                    svg_clip_resources: root_clip_resources.clone(),
                    pseudo,
                    candidate,
                    consumed: false,
                }
            })
        });
        AppendOverscrollAreaParents(
            &mut tree,
            document,
            interaction,
            index,
            root,
            &svg_filter_graphs,
            &svg_clip_path_graphs,
        );
        AppendPseudoElement(
            &mut tree,
            document,
            index,
            node.Id(),
            root,
            resolved.before.as_ref(),
            true,
            first.as_mut(),
            &svg_filter_graphs,
            &svg_clip_path_graphs,
        );
        AppendChildren(
            &mut tree,
            document,
            interaction,
            index,
            root,
            None,
            first.as_mut(),
            &svg_filter_graphs,
            &svg_clip_path_graphs,
        );
        AppendPseudoElement(
            &mut tree,
            document,
            index,
            node.Id(),
            root,
            resolved.after.as_ref(),
            false,
            first.as_mut(),
            &svg_filter_graphs,
            &svg_clip_path_graphs,
        );
        LayoutTreeBuilder::FinishElementLayoutTreeAttachment(unsafe { &mut *root });
    };
    // The projection borrows DOM style/metadata only during this callback.
    // Layout applies it synchronously to its owned source tree.
    update.AttachLayoutTree(projection);
}

// RebuildLayoutTree/WhitespaceAttacher roots retain complete attachment context.
// Inline/display:contents changes use their enclosing box; first-letter changes
// include the owning first-letter subtree, not an isolated text fragment.
fn AttachmentRoot(document: &Document, mut index: usize) -> Option<usize> {
    if !document.IsConnectedToDocument(index) {
        return None;
    }
    loop {
        if document.Node(index).Type() == DOMNodeType::kElement
            && document.ResolvedStyleFor(index).is_some_and(|s| {
                s.own_generates_box
                    && !s.display_contents
                    && unsafe { s.computed_style_owner.Get().as_ref() }
                        .is_some_and(|style| style.Display() != foundation::EDisplay::kInline)
            })
        {
            break;
        }
        index = document.FlatTreeParentElement(index)?;
    }
    let mut ancestor = document.FlatTreeParentElement(index);
    while let Some(parent) = ancestor {
        if document
            .ResolvedStyleFor(parent)
            .is_some_and(|s| s.first_letter.is_some())
        {
            index = parent;
        }
        ancestor = document.FlatTreeParentElement(parent);
    }
    Some(index)
}
fn IsWithinAttachmentRoot(document: &Document, root: usize, mut index: usize) -> bool {
    loop {
        if root == index {
            return true;
        }
        let Some(parent) = document.FlatTreeParentElement(index) else {
            return false;
        };
        index = parent;
    }
}

// Dirty roots cover their flat-tree descendants. Walk a node's ancestor path
// once, as attachment dirty flags do in Blink, rather than testing every root.
fn IsWithinAttachmentRoots(document: &Document, roots: &HashSet<usize>, mut index: usize) -> bool {
    if roots.is_empty() {
        return false;
    }
    loop {
        if roots.contains(&index) {
            return true;
        }
        let Some(parent) = document.FlatTreeParentElement(index) else {
            return false;
        };
        index = parent;
    }
}

/// Element::RebuildLayoutTree for each dirty attachment root
/// (StyleEngine::RebuildLayoutTree walking the layout-tree-rebuild roots):
/// each root reattaches in its own `LayoutMutation::TreeUpdate` transaction,
/// widening to an ancestor when Layout has no attachment context for it.
/// Returns false when the work needs the whole-document attach instead.
pub(super) fn RebuildLayoutTree(
    owner: &DOM,
    interaction: &UserInteractionState,
    receive: &mut impl FnMut(&Document, LayoutMutation<'_>) -> bool,
) -> bool {
    let document = owner.GetDocument();
    let state = document.StyleState();
    if state.layout_inputs_require_tree {
        return false;
    }
    let mut select_trace = browser_tracing::span("layout", "DOM.SelectAttachmentRoots");
    select_trace.set("tree_roots", state.layout_tree_roots.len() as f64);
    select_trace.set("style_nodes", state.layout_style_nodes.len() as f64);
    select_trace.set("geometry_nodes", state.geometry_input_nodes.len() as f64);
    select_trace.set("reattach_nodes", state.layout_reattach_nodes.len() as f64);
    let mut roots = state
        .layout_tree_roots
        .iter()
        .filter_map(|&id| {
            document
                .FindNodeById(id)
                .and_then(|index| AttachmentRoot(document, index))
        })
        .collect::<Vec<_>>();
    let mut candidates = roots.iter().copied().collect::<HashSet<_>>();
    for id in state
        .layout_style_nodes
        .iter()
        .chain(&state.geometry_input_nodes)
        .chain(&state.layout_reattach_nodes)
    {
        let Some(index) = document
            .FindNodeById(*id)
            .filter(|&i| document.IsConnectedToDocument(i))
        else {
            continue;
        };
        if IsWithinAttachmentRoots(document, &candidates, index) {
            continue;
        }
        // Element::ReattachLayoutTree starts at the element itself. Missing
        // layout objects/anonymous contexts expand to the parent below; inline
        // and first-letter context already expands in AttachmentRoot.
        let Some(root) = AttachmentRoot(document, index) else {
            return false;
        };
        if candidates.insert(root) {
            roots.push(root);
        }
    }
    roots.sort_unstable();
    roots.dedup();
    roots.retain(|&root| {
        document
            .FlatTreeParentElement(root)
            .is_none_or(|parent| !IsWithinAttachmentRoots(document, &candidates, parent))
    });
    select_trace.set("selected_roots", roots.len() as f64);
    drop(select_trace);
    if roots.is_empty() {
        return false;
    }
    let resources_trace = browser_tracing::span("layout", "DOM.PrepareAttachmentResources");
    let filters = dom_node::layout_mapping::svg_filter_graph::build_persistent(document);
    let clips = document
        .SVGResources()
        .cloned()
        .unwrap_or_else(|| dom_node::layout_mapping::svg_clip_path_graph::build_persistent(document));
    drop(resources_trace);
    let _apply_trace = browser_tracing::span("layout", "DOM.ApplyAttachmentSubtrees");
    let mut reattach = state
        .layout_reattach_nodes
        .iter()
        .copied()
        .collect::<Vec<_>>();
    let mut completed = HashSet::new();
    for mut root in roots {
        if IsWithinAttachmentRoots(document, &completed, root) {
            continue;
        }
        loop {
            let Some(parent_index) = document.FlatTreeParentElement(root) else {
                return false;
            };
            // Element::ReattachLayoutTree: Layout detaches the root's
            // resident subtree and attaches it again under the parent's
            // LayoutObject through the lent LayoutTreeBuilder.
            let mut reattached = false;
            receive(document, LayoutMutation::TreeUpdate(&mut |update: &mut LayoutTreeUpdate<'_>| {
                reattached = update.ReattachLayoutTree(
                    document.Node(root).Id(),
                    document.Node(parent_index).Id(),
                    |tree: &mut LayoutTreeBuilder<'_>, parent: &mut LayoutObject| {
                        tree.Reattach(&reattach);
                        AppendSelectedChildren(
                            tree,
                            document,
                            interaction,
                            parent_index,
                            parent,
                            None,
                            None,
                            &filters,
                            &clips,
                            &[root],
                        );
                    },
                );
            }));
            if reattached {
                // A rejected narrow update can expand to a common ancestor.
                // That completed rebuild covers later roots and consumes its
                // reattach requests even if another root must expand as well.
                reattach.retain(|&id| {
                    document
                        .FindNodeById(id)
                        .is_none_or(|index| !IsWithinAttachmentRoot(document, root, index))
                });
                completed.insert(root);
                break;
            }
            // Anonymous/flattened source parents require a wider attachment
            // context. A rejected transaction made no change to the source tree.
            let Some(parent) = AttachmentRoot(document, parent_index) else {
                return false;
            };
            root = parent;
        }
    }
    true
}

/// Fixture adapter using the same mutation emission as the Page lifecycle.
/// The engine owns the source tree; DOM only supplies its projection.
#[cfg(test)]
pub fn BuildLayoutObjectTree(
    owner: &mut DOM,
    interaction: &UserInteractionState,
    engine: &mut LayoutEngine,
) -> *mut LayoutObject {
    let owner: &DOM = owner;
    engine.Apply(owner.GetDocument(), LayoutMutation::TreeUpdate(&mut |update: &mut LayoutTreeUpdate<'_>| {
        AttachLayoutTree(owner, interaction, update)
    }));
    engine
        .Pointer().ResidentLayoutTree()
        .expect("DOM projection installed a layout tree")
        .Root() as *const LayoutObject as *mut LayoutObject
}
