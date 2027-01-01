#![allow(non_snake_case)]
use foundation::StableSort;
use crate::layout_mapping::layout_object_tree_builder::*;
use crate::persistent_document::{
    DOMInputType, DOMNamespace, DOMNodeType, DOMShadowRootMode, PseudoContent, PseudoElement,
};
use crate::{Document, UserInteractionState, DOM};
use layout::values::NodeKind;
use layout::mutation::{LayoutMutation, LayoutTreeBuilder, LayoutTreeUpdate};
use layout::object::LayoutObject;
#[cfg(test)]
use layout::LayoutEngine;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::{
    ComputedStyle as StyleComputedStyle, ComputedStyleBuilder,
};
use std::collections::HashSet;

fn CanonicalIsBlockContainer(display: style_values::EDisplay) -> bool {
    matches!(
        display,
        style_values::EDisplay::kBlock
            | style_values::EDisplay::kFlowRoot
            | style_values::EDisplay::kListItem
            | style_values::EDisplay::kInlineListItem
            | style_values::EDisplay::kFlowRootListItem
            | style_values::EDisplay::kInlineFlowRootListItem
            | style_values::EDisplay::kTableCell
            | style_values::EDisplay::kTableCaption
    )
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:633-703
// Element::CreateLayoutObject's class choice, read on the element.
fn ElementKind(
    document: &Document,
    index: usize,
    source: &StyleComputedStyle,
) -> NodeKind {
    let node = document.Node(index);
    match node.Namespace() {
        DOMNamespace::kSVG if foundation::WEB_MODULES.svg.is_none() => unreachable!("SVG subtree not attached"),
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
            "g" if source.Display() == style_values::EDisplay::kNone => {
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
            // SVGImageElement::CreateLayoutObject -> LayoutSVGImage
            // (core/svg/svg_image_element.cc).
            "image" => NodeKind::kSvgImage,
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
        DOMNamespace::kHTML => element_kind_html(document, index, source),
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
    // cpp: html_details_element.cc:72-117,129-147. <details> has no special
    // case in LayoutTreeBuilder: its UA shadow root (the details-summary slot,
    // display: contents, then the details-content slot, display: block with
    // content-visibility: hidden while closed) is attached through the flat
    // tree like an author shadow root. The closed content slot is a locked
    // LayoutBlockFlow whose assigned descendants keep their LayoutObjects, so
    // a ScopedForcedUpdate (getBoundingClientRect, offset*) lays them out.
    if document.Node(index).IsHTMLElement("details") {
        return document.FlatTreeChildren(index);
    }
    // cpp: multiple_fields_temporal_input_type_view.cc:283-307. A date/time
    // input has no layout special case either: its UA shadow root's
    // -internal-datetime-container (the DateTimeEditElement fields and the
    // picker indicator) attaches through the flat tree.
    if document.DateTimePickerIndicator(index).is_some() {
        return document.FlatTreeChildren(index);
    }
    // cpp: color_input_type.cc:225-239. ColorInputType's swatch wrapper and
    // swatch attach through the flat tree as ordinary UA children; the swatch
    // paints the value as its inline background-color.
    if document.ColorSwatchElement(index).is_some() {
        return document.FlatTreeChildren(index);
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
                        style_values::EDisplay::kFlex
                            | style_values::EDisplay::kInlineFlex
                            | style_values::EDisplay::kGrid
                            | style_values::EDisplay::kInlineGrid
                            | style_values::EDisplay::kTable
                            | style_values::EDisplay::kInlineTable
                            | style_values::EDisplay::kTableRow
                            | style_values::EDisplay::kTableRowGroup
                            | style_values::EDisplay::kTableHeaderGroup
                            | style_values::EDisplay::kTableFooterGroup
                            | style_values::EDisplay::kTableColumnGroup
                            | style_values::EDisplay::kWebkitBox
                            | style_values::EDisplay::kWebkitInlineBox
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
    text: String,
    split: u32,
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
        text: text.to_owned(),
        split: length,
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
    if source.Floating() != style_values::EFloat::kNone
        || matches!(
            source.GetPosition(),
            style_values::EPosition::kAbsolute | style_values::EPosition::kFixed
        )
    {
        return;
    }
    let block = CanonicalIsBlockContainer(source.Display());
    if source.Display() != style_values::EDisplay::kInline && !p.display_contents && !block {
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
        ElementKind(document, index, source),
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
        if foundation::WEB_MODULES.svg.is_none() && node.Namespace() == DOMNamespace::kSVG {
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
        if child_source.Floating() != style_values::EFloat::kNone
            || matches!(
                child_source.GetPosition(),
                style_values::EPosition::kAbsolute | style_values::EPosition::kFixed
            )
        {
            continue;
        }
        if IsAtomicFirstLetterBoundary(document, child, child_source) {
            search.stopped = true;
            return;
        }
        if child_source.Display() == style_values::EDisplay::kInline {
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
) {
    let letter_style = unsafe { insertion.pseudo.computed_style_owner.Get().as_ref() }
        .expect("first-letter pseudo style must be owned");
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
    // FirstLetterPseudoElement::AttachLayoutTree and
    // AttachFirstLetterTextLayoutObjects (first_letter_pseudo_element.cc:
    // 385-405,445-520). The real pseudo owns the first fragment's box.
    let pseudo = document.GeneratedPseudoElement(
        insertion.originating_index,
        layout_style::style::computed_style_constants::PseudoId::kPseudoIdFirstLetter,
    ).expect("first-letter style has a bound pseudo-element");
    let pseudo = document.NodeHandle(pseudo);
    let letter = tree.AddBoxFromStyle(
        unsafe { &mut *parent },
        pseudo.Id(),
        letter_style,
        &resources,
        None,
        "::first-letter".into(),
        NodeKind::kBox,
        true,
    ) as *mut LayoutObject;
    LayoutTreeBuilder::SetNode(unsafe { &mut *letter }, pseudo);
    let remaining = tree.AttachFirstLetterTextLayoutObjects(
        unsafe { &mut *parent },
        unsafe { &mut *letter },
        pseudo,
        insertion.originating_id | (1 << 45),
        remaining_id,
        &insertion.candidate.text,
        insertion.candidate.split,
        name,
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
    image_bit: u64,
}

// cpp: PseudoElement::AttachLayoutTree(kPseudoIdMarker)
// cpp: ListMarker::UpdateMarkerContentIfNeeded
fn AppendListMarker(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    id: u64,
    parent: *mut LayoutObject,
    item_style: &StyleComputedStyle,
    marker_pseudo: Option<&PseudoElement>,
    pseudo_parent: usize,
    name: &str,
    bits: MarkerObjectBits,
) {
    if !item_style.IsDisplayListItem() {
        return;
    }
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
    // core/layout/list/list_marker.cc:267-335. The default marker gets
    // one anonymous text fragment. Resolve its text after sibling attachment.
    if !marker_has_custom_content
        && marker_image.is_none()
        && item_style.ListStyleType().Get().is_null()
    {
        return;
    }
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
    tree.WithGeneratedPseudoElementOwner(
        document
            .Node(marker_node.expect("canonical marker owner"))
            .Id(),
        |tree| {
            let Some(marker) = tree.TryAddBoxFromStyle(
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
            ) else {
                return;
            };
            let marker = marker as *mut LayoutObject;
            // MarkerPseudoElement::CreateLayoutObject: node_ is the ::marker
            // PseudoElement (marker_pseudo_element.cc).
            LayoutTreeBuilder::SetNode(
                unsafe { &mut *marker },
                document.NodeHandle(marker_node.expect("canonical marker owner")),
            );
            if marker_has_custom_content {
                let pseudo = marker_pseudo.expect("custom marker content has resolved style");
                if pseudo.content.is_empty() && !pseudo.text.is_empty() {
                    tree.AddText(
                        unsafe { &mut *marker },
                        id | bits.text_bit,
                        pseudo.text.clone(),
                        format!("{name}-text"),
                        true,
                    );
                }
                for (ordinal, content) in pseudo.content.iter().enumerate() {
                    let sequence = ((ordinal as u64 + 1) & 0x7ff) << 32;
                    match content {
                        PseudoContent::Counter(data) => tree.AddCounter(
                            unsafe { &mut *marker },
                            id | bits.text_bit | sequence,
                            format!("{name}-counter-{ordinal}"),
                            data,
                            marker_style,
                            &resources,
                        ),
                        PseudoContent::Text(value) if !value.is_empty() => {
                            tree.AddText(
                                unsafe { &mut *marker },
                                id | bits.text_bit | sequence,
                                value.clone(),
                                format!("{name}-text-{ordinal}"),
                                true,
                            );
                        }
                        PseudoContent::Image {
                            resource_id,
                            shader,
                            style_image,
                            ..
                        } if *resource_id != 0 || shader.is_some() => {
                            // ImageContentData::CreateLayoutObject: the
                            // generated LayoutImage reads its natural size
                            // from the content's StyleImage.
                            let image_resources =
                        layout::values::StyleResourceBindings::FromParts(shader);
                            tree.AddGeneratedReplacedFromStyle(
                                unsafe { &mut *marker },
                                id | bits.image_bit | sequence,
                                marker_style,
                                &image_resources,
                                (*resource_id != 0).then_some(*resource_id),
                                *style_image,
                                false,
                                format!("{name}-image-{ordinal}"),
                            );
                        }
                        _ => {}
                    }
                }
            } else if let Some(image) = marker_image {
                let image_resources =
                    layout::values::StyleResourceBindings::FromParts(&image.shader);
                // ListMarker::UpdateMarkerImage: a LayoutListMarkerImage over
                // the list-style-image StyleImage.
                tree.AddGeneratedReplacedFromStyle(
                    unsafe { &mut *marker },
                    id | bits.image_bit,
                    marker_style,
                    &image_resources,
                    (image.resource_id != 0).then_some(image.resource_id),
                    marker_style.ListStyleImage().Get(),
                    true,
                    format!("{name}-image"),
                );
            } else {
                // core/layout/list/list_marker.cc:147-157,180-195,297-330.
                // The prefix, symbol and suffix belong to a single text child.
                // A separate box would repeat the marker's logical margins.
                tree.AddText(
                    unsafe { &mut *marker },
                    id | bits.text_bit,
                    String::new(),
                    format!("{name}-text"),
                    true,
                );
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
        if style.Display() == style_values::EDisplay::kNone {
            continue;
        }
        let image = None;
        let resources = layout::values::StyleResourceBindings::FromParts(&image);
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
) {
    let Some(p) = pseudo else {
        return;
    };
    // core/dom/layout_tree_builder.cc:105-123, 170-184. A flattened
    // pseudo has no box to check. Its generated HTML content still cannot
    // attach directly to an SVG parent outside foreignObject.
    let layout_parent = unsafe { &*parent };
    if !layout_parent.CanHaveChildren()
        || (p.display_contents && layout_parent.IsSVG() && !layout_parent.IsSVGForeignObject())
    {
        return;
    }
    let text_bit = 1u64 << if before { 49 } else { 47 };
    let name = if before { "::before" } else { "::after" };
    let Some(source) = (unsafe { p.computed_style_owner.Get().as_ref() }) else {
        return;
    };
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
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
            let Some(object) = tree.TryAddBoxFromStyle(
                unsafe { &mut *parent },
                document.Node(pseudo_node).Id(),
                source,
                &resources,
                None,
                name.into(),
                NodeKind::kBox,
                false,
            ) else {
                return;
            };
            let object = object as *mut LayoutObject;
            // PseudoElement::AttachLayoutTree: the ::before/::after box's
            // node_ is the PseudoElement (pseudo_element.cc).
            LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(pseudo_node));
            object
        };
        AppendListMarker(
            tree,
            document,
            id,
            object,
            source,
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
                    image_bit: 1 << 53,
                }
            } else {
                MarkerObjectBits {
                    box_bit: 1 << 58,
                    text_bit: 1 << 56,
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
                        true,
                    );
                }
            }
            return;
        }
        let mut first_consumed_all_text = false;
        for (ordinal, content) in p.content.iter().enumerate() {
            let sequence = ((ordinal as u64 + 1) & 0x7ff) << 32;
            match content {
                PseudoContent::Counter(data) => tree.AddCounter(
                    unsafe { &mut *object },
                    id | text_bit | sequence,
                    format!("{name}-counter-{ordinal}"),
                    data,
                    source,
                    &resources,
                ),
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
                                true,
                            );
                        }
                    }
                }
                PseudoContent::Image {
                    resource_id,
                    shader,
                    style_image,
                    ..
                } if *resource_id != 0 || shader.is_some() => {
                    // ImageContentData::CreateLayoutObject: the generated
                    // LayoutImage reads its natural size from the content's
                    // StyleImage.
                    let image_bit = 1u64 << if before { 44 } else { 43 };
                    let image_resources =
                        layout::values::StyleResourceBindings::FromParts(shader);
                    tree.AddGeneratedReplacedFromStyle(
                        unsafe { &mut *object },
                        id | image_bit | sequence,
                        source,
                        &image_resources,
                        (*resource_id != 0).then_some(*resource_id),
                        *style_image,
                        false,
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
        &children,
    );
}

/// The LayoutText of an input[type=button|submit|reset]'s label: the Text
/// node BaseButtonInputType::CreateShadowSubtree appended to its UA shadow
/// root (base_button_input_type.cc:56-60), attached under the input's
/// LayoutBlockFlow (BaseButtonInputType::CreateLayoutObject, cc:86-89) as
/// Text::AttachLayoutTree attaches any flat-tree text child. The LayoutText
/// takes the Text as its node_ (LayoutText::LayoutText), so hit testing
/// reaches a real node and retargets it to the host
/// (LayoutObject::NodeForHitTest, layout_object.cc:4547-4590). An empty
/// label creates no LayoutText (Text::TextLayoutObjectIsNeeded).
fn AppendButtonInputLabel(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    input: usize,
    parent: *mut LayoutObject,
) {
    let Some(text_index) = document.ButtonInputLabelText(input) else {
        return;
    };
    let text = document.Node(text_index);
    if text.Data().is_empty() {
        return;
    }
    let object = tree.AddText(
        unsafe { &mut *parent },
        text.Id(),
        text.Data().into(),
        "#text".into(),
        false,
    );
    // LayoutText(Node*): node_ is the Text node (layout_text.cc
    // LayoutText::LayoutText).
    LayoutTreeBuilder::SetNode(object, document.NodeHandle(text_index));
}

fn AppendSelectedChildren<'a>(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &'a Document,
    interaction: &UserInteractionState,
    index: usize,
    parent: *mut LayoutObject,
    flattened: Option<(usize, &'a StyleComputedStyle)>,
    mut first: Option<&mut FirstLetterInsertion<'a>>,
    children: &[usize],
) {
    let dom_parent = document.Node(index);
    // The original host/slot remains the inheritance and attachment context;
    // its ShadowRoot fragment is a carrier, never a styled layout parent.
    for &child in children {
        let node = document.Node(child);
        // Leave the foreign subtree in the DOM. Skip attachment even
        // for display:contents when the SVG factories are absent.
        if foundation::WEB_MODULES.svg.is_none() && node.Namespace() == DOMNamespace::kSVG {
            continue;
        }
        // Element::AttachLayoutTree redirects only this area's attachment; its
        // DOM/flat-tree parent still supplies style and metadata relationships.
        let parent = tree.OverscrollAreaParent(node.Id()).unwrap_or(parent);
        // LayoutTreeBuilder::ShouldCreateLayoutObject (layout_tree_builder.h):
        // no LayoutObject is created under a parent that cannot have children
        // (LayoutObject::CanHaveChildren: LayoutSVGShape, LayoutReplaced, a
        // table column, ...), for element and text children alike.
        if !unsafe { &*parent }.CanHaveChildren() {
            continue;
        }

        if node.Type() == DOMNodeType::kText {
            // SVG character data creates layout text only in SVG text content:
            // LayoutTreeBuilderForText drops the LayoutText its parent's
            // IsChildAllowed refuses, and only LayoutSVGText and LayoutSVGInline
            // (tspan, textPath, an <a> inside text) admit it. Text under <g>,
            // <defs>, shapes or an <a> outside <text> (a transformable
            // container) stays in the DOM only.
            if dom_parent.Namespace() == DOMNamespace::kSVG {
                let layout_parent = unsafe { &*parent };
                if !(layout_parent.IsSVGText() || layout_parent.IsSVGInline()) {
                    continue;
                }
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
                .filter(|_| !unsafe { &*parent }.IsSVGChild())
            {
                AppendInitialLetter(
                    tree,
                    document,
                    parent,
                    letter,
                    node.Id(),
                    "#text",
                    false,
                );
            } else if !node.Data().is_empty() {
                if let Some((_, style)) = style {
                    let replaced_image_shader = None;
                    let resources =
                        layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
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
                        false,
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
        // LayoutTreeBuilderForElement::ParentLayoutObject
        // (layout_tree_builder.cc:85-88): a box rendered in the top layer is
        // a child of the LayoutView, attached by AppendTopLayer in top-layer
        // order, never at its flat-tree position.
        if index != document.Root() && document.IsRenderedInTopLayer(child) {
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
        // LayoutTreeBuilderForElement::CreateLayoutObject
        // (layout_tree_builder.cc): the new object is destroyed when its
        // parent's IsChildAllowed rejects it. Every SVG layout parent except
        // LayoutSVGForeignObject (LayoutSVGRoot, LayoutSVGContainer and its
        // resource/hidden subclasses, LayoutSVGText, LayoutSVGInline) admits
        // only SVG layout objects, which only SVG-namespace elements create.
        if node.Namespace() != DOMNamespace::kSVG {
            let parent_object = unsafe { &*parent };
            if parent_object.IsSVG() && !parent_object.IsSVGForeignObject() {
                continue;
            }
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
                );
                AppendChildren(
                    tree,
                    document,
                    interaction,
                    child,
                    parent,
                    Some((child, source_style)),
                    first.as_deref_mut(),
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
                );
            }
            continue;
        }
        let kind = ElementKind(document, child, source_style);
        let range = document.InputType(child) == Some(DOMInputType::kRange);
        let file = document.InputType(child) == Some(DOMInputType::kFile);
        let select = node.IsHTMLElement("select");
        let menu = select && document.SelectUsesMenuList(child);
        // A list-box select keeps its element's own ComputedStyle: its auto
        // block size is LayoutBox::DefaultIntrinsicContentBlockSize's
        // ListBoxItemBlockSize * ListBoxSize (layout_box.cc:1324-1336), from
        // its laid-out options, never a fixed height on a copied style.
        let adjusted_style = if range && source_style.Height().IsAuto() {
            let mut builder = ComputedStyleBuilder::from_style(source_style);
            builder.SetHeight(&foundation::Length::Fixed(16.0));
            builder.TakeStyle()
        } else {
            std::ptr::null_mut()
        };
        let attached_style = unsafe { adjusted_style.as_ref() }.unwrap_or(source_style);
        let replaced_image_shader = None;
        let resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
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
        // The ::scroll-marker-group box is a layout sibling of its scroller's
        // box, before or after it (Element::RebuildLayoutTree's
        // RebuildPseudoElementLayoutTree(kPseudoIdScrollMarkerGroupBefore /
        // After), element.cc:6130-6172); the document element's is its
        // first / last child (Element::CanGeneratePseudoElement,
        // element.cc:11499-11514).
        let scroll_marker_group = document.ScrollMarkerGroupPseudoElement(child).map(|group| {
            let before = document.PseudoElementFacts(group).is_some_and(|facts| {
                facts.pseudo_id
                    == layout_style::style::computed_style_constants::PseudoId::kPseudoIdScrollMarkerGroupBefore
            });
            (group, before)
        });
        let is_document_element = document.DocumentElement() == Some(child);
        let mut scroll_marker_group_box = None;
        if let Some((group, true)) = scroll_marker_group.filter(|_| !is_document_element) {
            scroll_marker_group_box =
                AppendScrollMarkerGroup(tree, document, group, parent).map(|object| (group, object));
        }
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
            let Some(object) = tree.TryAddBoxFromStyle(
                unsafe { &mut *parent },
                node.Id(),
                attached_style,
                &resources,
                image_resource_id,
                node.Name().into(),
                kind,
                false,
            ) else {
                continue;
            };
            object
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
        } else if newly_attached_media && document.IsVideoElement(child) {
            // core/html/media/html_video_element.cc:244-254 and
            // core/loader/image_loader.cc:858-870. A cached poster can
            // complete before HTMLVideoElement::AttachLayoutTree.
            if let Some(update) = document.ImageLoaderLayoutUpdate(child) {
                LayoutTreeBuilder::UpdateVideoPosterResource(unsafe { &mut *object }, update);
            }
        }
        if range {
            let mut track_builder = ComputedStyleBuilder::from_style(attached_style);
            track_builder.SetDisplay(style_values::EDisplay::kFlex);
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
                let replaced_image_shader = None;
                let button_resources =
                    layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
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
                // The upload button is an input[type=button]: its label is the
                // Text node of its own UA shadow root.
                AppendButtonInputLabel(tree, document, button_index, button);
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
                let replaced_image_shader = None;
                let status_resources =
                    layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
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
                            false,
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
            AppendButtonInputLabel(tree, document, child, object);
        }
        // MenuListSelectType::CreateShadowSubtree (select_type.cc:593-652)
        // owns a real MenuListInnerElement whose LayoutObject takes the style
        // MenuListInnerElement::CustomStyleForLayoutObject resolved
        // (menu_list_inner_element.cc:22-127, computed in Style recalc): an
        // anonymous style inheriting from the select, never a copy of the
        // select's own box style (its padding, border and background belong
        // to the select box only).
        let menu_inner_style = if menu {
            match document
                .SelectInnerElement(child)
                .and_then(|inner| document.ResolvedStyleFor(inner))
            {
                Some(inner_resolved) if !inner_resolved.generates_box => None,
                Some(inner_resolved) => Some(
                    unsafe { inner_resolved.computed_style_owner.Get().as_ref() }
                        .expect("resolved select inner style must be owned")
                        as *const StyleComputedStyle,
                ),
                None => {
                    let mut inner_builder =
                        layout_style::style::anonymous_style::CreateAnonymousStyleBuilderWithDisplay(
                            attached_style,
                            style_values::EDisplay::kBlock,
                            attached_style.AppliedTextDecorations() as *const _ as *mut _,
                        );
                    inner_builder.SetFlexGrow(1.0);
                    inner_builder.SetFlexShrink(1.0);
                    inner_builder.SetMinWidth(&foundation::Length::Fixed(0.0));
                    inner_builder.SetOverflowX(style_values::EOverflow::kHidden);
                    inner_builder.SetOverflowY(style_values::EOverflow::kHidden);
                    Some(inner_builder.TakeStyle() as *const StyleComputedStyle)
                }
            }
        } else {
            None
        };
        if let Some(inner_style) = menu_inner_style {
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
                false,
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
                    let replaced_image_shader = None;
                    let placeholder_resources =
                        layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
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
                                false,
                            );
                        }
                    }
                }
            }
            // TextFieldInputType::CreateShadowSubtree (text_field_input_type.cc:
            // 475-513): a decorated text field (search, number, ...) holds its
            // inner editor in an EditingViewPortElement inside the
            // -webkit-textfield-decoration-container, a display:flex
            // TextControlInnerContainer (html.css), followed by its
            // decorations (the SpinButtonElement, the search cancel button).
            // Each is a real element with its own LayoutObject, as
            // Element::AttachLayoutTree gives it in Blink, so the container is
            // a LayoutFlexibleBox and the spin button a hit-testable box whose
            // width TextFieldIntrinsicInlineSize adds.
            let mut editor_parent = object;
            let mut decorations = Vec::new();
            let container_index = if textarea {
                None
            } else {
                document.TextControlContainerElement(child)
            };
            if let Some(container_index) = container_index {
                let viewport_index = document.TextControlEditingViewport(child);
                let box_style = |index: usize| {
                    document
                        .ResolvedStyleFor(index)
                        .filter(|style| style.generates_box)
                        .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() })
                };
                if let (Some(container_style), Some(viewport_index)) =
                    (box_style(container_index), viewport_index)
                {
                    let replaced_image_shader = None;
                    let container_resources =
                        layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
                    let container = tree.AddBoxFromStyle(
                        unsafe { &mut *object },
                        document.Node(container_index).Id(),
                        container_style,
                        &container_resources,
                        None,
                        "::-webkit-textfield-decoration-container".into(),
                        NodeKind::kBox,
                        false,
                    ) as *mut LayoutObject;
                    if let Some(viewport_style) = box_style(viewport_index) {
                        editor_parent = tree.AddBoxFromStyle(
                            unsafe { &mut *container },
                            document.Node(viewport_index).Id(),
                            viewport_style,
                            &container_resources,
                            None,
                            "#editing-view-port".into(),
                            NodeKind::kBox,
                            false,
                        ) as *mut LayoutObject;
                    } else {
                        editor_parent = container;
                    }
                    // The decorations follow the view port in the container
                    // (spin_button_element.cc; search_input_type.cc:70-82).
                    for &decoration in document.Node(container_index).Children() {
                        if decoration == viewport_index {
                            continue;
                        }
                        if let Some(style) = box_style(decoration) {
                            decorations.push((container, decoration, style));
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
            let replaced_image_shader = None;
            let editor_resources =
                layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
            let editor = tree.AddBoxFromStyle(
                unsafe { &mut *editor_parent },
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
                            false,
                        );
                    }
                } else if editor_node.IsHTMLElement("br") {
                    let mut break_builder = ComputedStyleBuilder::from_style(editor_style);
                    break_builder.SetDisplay(style_values::EDisplay::kInline);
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
            for (container, decoration, style) in decorations {
                let replaced_image_shader = None;
                let decoration_resources =
                    layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
                tree.AddBoxFromStyle(
                    unsafe { &mut *container },
                    document.Node(decoration).Id(),
                    style,
                    &decoration_resources,
                    None,
                    "::-webkit-textfield-decoration".into(),
                    NodeKind::kBox,
                    false,
                );
            }
        }
        if let Some((group, true)) = scroll_marker_group.filter(|_| is_document_element) {
            scroll_marker_group_box =
                AppendScrollMarkerGroup(tree, document, group, object).map(|box_| (group, box_));
        }
        AppendOverscrollAreaParents(
            tree,
            document,
            interaction,
            child,
            object,
        );
        AppendListMarker(
            tree,
            document,
            node.Id(),
            object,
            source_style,
            resolved.marker.as_ref(),
            child,
            "::marker",
            MarkerObjectBits {
                box_bit: 1 << 63,
                text_bit: 1 << 62,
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
                );
                AppendChildren(
                    tree,
                    document,
                    interaction,
                    child,
                    object,
                    None,
                    Some(own),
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
                );
                AppendChildren(
                    tree,
                    document,
                    interaction,
                    child,
                    object,
                    None,
                    first.as_deref_mut(),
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
                );
            }
        }
        if is_document_element {
            if let Some((group, false)) = scroll_marker_group {
                scroll_marker_group_box =
                    AppendScrollMarkerGroup(tree, document, group, object).map(|box_| (group, box_));
            }
            // The root's markers are attached before its box's attachment
            // ends: the group is one of its children.
            if let Some((group, group_box)) = scroll_marker_group_box.take() {
                PopulateScrollMarkerGroup(tree, document, group, group_box, object);
            }
        }
        LayoutTreeBuilder::FinishElementLayoutTreeAttachment(unsafe { &mut *object });
        if !is_document_element {
            if let Some((group, false)) = scroll_marker_group {
                scroll_marker_group_box =
                    AppendScrollMarkerGroup(tree, document, group, parent).map(|box_| (group, box_));
            }
            if let Some((group, group_box)) = scroll_marker_group_box.take() {
                PopulateScrollMarkerGroup(tree, document, group, group_box, object);
            }
        }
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

/// The top layer's boxes as LayoutView children, after the document
/// element's content: LayoutTreeBuilderForElement::ParentLayoutObject and
/// NextLayoutObject (layout_tree_builder.cc:70-88) with
/// LayoutTreeBuilderTraversal::NextInTopLayer
/// (layout_tree_builder_traversal.cc:672-694) keep these children in
/// Document::TopLayerElements order. Each ::backdrop is in the top layer
/// right before its originating element (Element::SetAssociatedPseudoElement,
/// element.cc:11028-11030), so its box directly precedes that element's box.
/// `view` is the Document's LayoutView, the parent of the document element's
/// box; a top-layer document element (fullscreen <html>) is attached here.
fn AppendTopLayer(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    interaction: &UserInteractionState,
    view: *mut LayoutObject,
) {
    let elements = document.TopLayerElements().collect::<Vec<_>>();
    for element in elements {
        if let Some(backdrop) = document.GeneratedPseudoElement(
            element,
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdBackdrop,
        ) {
            AppendBackdrop(tree, document, backdrop, view);
        }
        if !document.IsRenderedInTopLayer(element) {
            continue;
        }
        AppendSelectedChildren(
            tree,
            document,
            interaction,
            document.Root(),
            view,
            None,
            None,
            &[element],
        );
    }
}

/// PseudoElement::AttachLayoutTree for kPseudoIdBackdrop
/// (pseudo_element.cc; LayoutTreeBuilderForElement::CreateLayoutObject,
/// layout_tree_builder.cc:105-134, which exempts ::backdrop from the
/// ordinary parent's CanHaveChildren check). The box's node_ is the
/// PseudoElement.
fn AppendBackdrop(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    backdrop: usize,
    view: *mut LayoutObject,
) {
    if !document.IsRenderedInTopLayer(backdrop) {
        return;
    }
    let Some(style) = document
        .ResolvedStyleFor(backdrop)
        .and_then(|style| style.ComputedStyle())
    else {
        return;
    };
    // PseudoElementLayoutObjectIsNeeded (pseudo_element.cc).
    if style.Display() == style_values::EDisplay::kNone {
        return;
    }
    let image = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&image);
    let id = document.Node(backdrop).Id();
    let object = tree.WithGeneratedPseudoElementOwner(id, |tree| {
        tree.AddBoxFromStyle(
            unsafe { &mut *view },
            id,
            style,
            &resources,
            None,
            "::backdrop".into(),
            NodeKind::kBox,
            false,
        ) as *mut LayoutObject
    });
    LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(backdrop));
}

/// PseudoElement::AttachLayoutTree for a ScrollMarkerGroupPseudoElement
/// (kPseudoIdScrollMarkerGroupBefore / After) under `parent`: the scroller's
/// layout parent (PseudoElement::IsLayoutSiblingOfOriginatingElement,
/// pseudo_element.cc:399-414), or the document element's own box. Its
/// ::scroll-marker children are attached once the scroller's subtree is
/// (PopulateScrollMarkerGroup). Returns the group's box.
fn AppendScrollMarkerGroup(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    group: usize,
    parent: *mut LayoutObject,
) -> Option<*mut LayoutObject> {
    if !unsafe { &*parent }.CanHaveChildren() {
        return None;
    }
    let style = document
        .ResolvedStyleFor(group)
        .and_then(|style| style.ComputedStyle())?;
    // PseudoElementLayoutObjectIsNeeded (pseudo_element.cc:826-836).
    if style.Display() == style_values::EDisplay::kNone {
        return None;
    }
    let image = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&image);
    let id = document.Node(group).Id();
    let object = tree.WithGeneratedPseudoElementOwner(id, |tree| {
        tree.TryAddBoxFromStyle(
            unsafe { &mut *parent },
            id,
            style,
            &resources,
            None,
            "::scroll-marker-group".into(),
            NodeKind::kBox,
            false,
        )
        .map(|object| object as *mut LayoutObject)
    })?;
    LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(group));
    Some(object)
}

/// ScrollMarkerPseudoElement::AttachLayoutTree with the ::scroll-marker-group
/// box as context.parent (scroll_marker_pseudo_element.cc:229-236): the
/// marker's box is a child of the group, its style adjusted against the
/// group's (ScrollMarkerPseudoElement::AdjustedLayoutStyle, cc:291-310:
/// StyleAdjuster::AdjustStyleForDisplay with the group as layout parent),
/// and its ContentData generates its children as ::before/::after do.
fn AppendScrollMarker(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    marker: usize,
    group_box: *mut LayoutObject,
) -> bool {
    let Some(facts) = document.PseudoElementFacts(marker) else {
        return false;
    };
    let Some(pseudo) = document
        .ResolvedStyleFor(facts.originating_element)
        .and_then(|style| style.scroll_marker.as_ref())
    else {
        return false;
    };
    let Some(source) = (unsafe { pseudo.computed_style_owner.Get().as_ref() }) else {
        return false;
    };
    // PseudoElementLayoutObjectIsNeeded (pseudo_element.cc:855-860).
    if source.Display() == style_values::EDisplay::kNone || source.ContentBehavesAsNormal() {
        return false;
    }
    let group_style = unsafe { &*group_box }.StyleRef();
    let mut builder = ComputedStyleBuilder::from_style(source);
    layout_style::style::display_adjustment::AdjustComputedDisplayForLayout(
        &mut builder,
        group_style,
        &foundation::DisplayAdjustmentContext::default(),
    );
    let adjusted = builder.TakeStyle();
    let style = unsafe { &*adjusted };
    let no_image = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&no_image);
    let id = document.Node(marker).Id();
    tree.WithGeneratedPseudoElementOwner(id, |tree| {
        let object = tree.AddBoxFromStyle(
            unsafe { &mut *group_box },
            id,
            style,
            &resources,
            None,
            "::scroll-marker".into(),
            NodeKind::kBox,
            false,
        ) as *mut LayoutObject;
        // The marker box's node_ is the ScrollMarkerPseudoElement.
        LayoutTreeBuilder::SetNode(unsafe { &mut *object }, document.NodeHandle(marker));
        let text_bit = 1u64 << 49;
        if pseudo.content.is_empty() && !pseudo.text.is_empty() {
            tree.AddText(
                unsafe { &mut *object },
                id | text_bit,
                pseudo.text.clone(),
                "::scroll-marker-text".into(),
                true,
            );
            return;
        }
        for (ordinal, content) in pseudo.content.iter().enumerate() {
            let sequence = ((ordinal as u64 + 1) & 0x7ff) << 32;
            match content {
                PseudoContent::Counter(data) => tree.AddCounter(
                    unsafe { &mut *object },
                    id | text_bit | sequence,
                    format!("::scroll-marker-counter-{ordinal}"),
                    data,
                    style,
                    &resources,
                ),
                PseudoContent::Text(value) if !value.is_empty() => {
                    tree.AddText(
                        unsafe { &mut *object },
                        id | text_bit | sequence,
                        value.clone(),
                        format!("::scroll-marker-text-{ordinal}"),
                        true,
                    );
                }
                PseudoContent::Image {
                    resource_id,
                    shader,
                    style_image,
                    ..
                } if *resource_id != 0 || shader.is_some() => {
                    let image_bit = 1u64 << 44;
                    let image_resources = layout::values::StyleResourceBindings::FromParts(shader);
                    tree.AddGeneratedReplacedFromStyle(
                        unsafe { &mut *object },
                        id | image_bit | sequence,
                        style,
                        &image_resources,
                        (*resource_id != 0).then_some(*resource_id),
                        *style_image,
                        false,
                        format!("::scroll-marker-image-{ordinal}"),
                    );
                }
                _ => {}
            }
        }
    });
    true
}

/// AttachScrollMarkers (block_node.cc:315-397): look for scroll markers
/// inside `parent`'s layout subtree and attach them into `group_box`, in
/// layout order. Out-of-flow boxes whose containing block is outside the
/// scroller's containment are skipped, as are subtrees locked by a
/// non-auto content-visibility, other scroll marker groups and scrollers
/// that establish their own group. The ::column::scroll-marker branch
/// (block_node.cc:383-396) has no ::column owner here.
fn AttachScrollMarkers(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    parent: *mut LayoutObject,
    group_box: *mut LayoutObject,
    mut has_absolute_containment: bool,
    mut has_fixed_containment: bool,
    markers: &mut Vec<usize>,
) {
    use layout_style::style::computed_style_constants::PseudoId;
    let element_of = |object: &LayoutObject| {
        object
            .DOMNodeHandle()
            .and_then(|node| node.Index(document))
            .filter(|&index| document.Node(index).Type() == DOMNodeType::kElement)
    };
    // display_lock_blocks_markers (block_node.cc:321-332).
    let display_lock_blocks_markers = |object: &LayoutObject| {
        element_of(object).is_some_and(|element| {
            document.DisplayLockIsLocked(element)
                && (document.DisplayLockRequestedState(element)
                    != Some(style_values::EContentVisibility::kAuto)
                    || !document.DisplayLockShouldStyleChildren(element))
        })
    };
    let parent_ref = unsafe { &*parent };
    if display_lock_blocks_markers(parent_ref) {
        return;
    }
    if parent_ref.CanContainAbsolutePositionObjects() {
        has_absolute_containment = true;
        if parent_ref.CanContainFixedPositionObjects() {
            has_fixed_containment = true;
        }
    }
    let mut child = parent_ref.SlowFirstChild();
    while let Some(current) = unsafe { child.as_ref() } {
        let next = current.NextSibling();
        if (current.IsFixedPositioned() && !has_fixed_containment)
            || (current.IsAbsolutePositioned() && !has_absolute_containment)
            || display_lock_blocks_markers(current)
        {
            child = next;
            continue;
        }
        let element = element_of(current);
        if let Some(marker) = element
            .and_then(|element| document.GeneratedPseudoElement(element, PseudoId::kPseudoIdScrollMarker))
        {
            if AppendScrollMarker(tree, document, marker, group_box) {
                markers.push(marker);
            }
        }
        // Descend unless the child is a scroll marker group or establishes
        // one (LayoutBox::GetScrollMarkerGroup).
        let is_group = element.is_some_and(|element| {
            document.PseudoElementFacts(element).is_some_and(|facts| {
                matches!(
                    facts.pseudo_id,
                    PseudoId::kPseudoIdScrollMarkerGroupBefore
                        | PseudoId::kPseudoIdScrollMarkerGroupAfter
                )
            })
        });
        let establishes_group = element.is_some_and(|element| {
            current.IsBox()
                && (current.IsScrollContainer() || document.DocumentElement() == Some(element))
                && document.ScrollMarkerGroupPseudoElement(element).is_some()
        });
        if !is_group && !establishes_group {
            AttachScrollMarkers(
                tree,
                document,
                child,
                group_box,
                has_absolute_containment,
                has_fixed_containment,
                markers,
            );
        }
        child = next;
    }
}

/// BlockNode::PopulateScrollMarkerGroup (block_node.cc:1366-1405) for the
/// group of the scroller whose subtree was just attached: attach every
/// ::scroll-marker under the scroller into the group's box, and record the
/// focus group the Document takes after the transaction (ClearFocusGroup
/// then AddToFocusGroup per marker). Rechrom's LayoutTreeBuilder runs this at
/// attachment rather than inside layout: the group's whole box tree is then
/// in place before BlockNode::HandleScrollMarkerGroup lays it out.
fn PopulateScrollMarkerGroup(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
    group: usize,
    group_box: *mut LayoutObject,
    scroller_box: *mut LayoutObject,
) {
    let mut markers = Vec::new();
    AttachScrollMarkers(tree, document, scroller_box, group_box, false, false, &mut markers);
    document.RecordScrollMarkerGroupPopulation(group, markers);
}

/// The Document's LayoutView: Document::Initialize creates it over the
/// Document with StyleResolver::StyleForViewport
/// (third_party/blink/renderer/core/dom/document.cc:3298-3306,
/// core/css/resolver/style_resolver.cc:1315-1332, Chromium
/// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). StyleEngine keeps that
/// viewport style on the Document (StyleEngine::UpdateViewportStyle); before
/// the first style update the view takes the initial style
/// (ComputedStyle::GetInitialStyleSingleton) it is derived from. The view
/// binds no document resources.
fn CreateLayoutView(
    tree: &mut LayoutTreeBuilder<'_>,
    document: &Document,
) -> *mut LayoutObject {
    let style = document.ViewportStyle().map_or_else(
        StyleComputedStyle::GetInitialStyleSingleton,
        |style| style.Get().cast_const(),
    );
    let replaced_image_shader = None;
    let resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
    let view = tree.CreateRootFromStyle(
        document.Node(document.Root()).Id(),
        unsafe { &*style },
        &resources,
        None,
        String::new(),
    ) as *mut LayoutObject;
    // LayoutView(ContainerNode* document): node_ is the Document
    // (layout_view.cc LayoutView::LayoutView).
    LayoutTreeBuilder::SetNode(unsafe { &mut *view }, document.RootHandle());
    view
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
        // Document::Initialize (document.cc:3298-3306) creates the LayoutView
        // over the Document with StyleForViewport before, and independently
        // of, any document element; Document::AttachLayoutTree then attaches
        // the document element as the view's child through the ordinary
        // LayoutTreeBuilderForElement path (ContainerNode::AttachLayoutTree
        // over the Document's children), and the top layer after it.
        // Synchronous geometry/scroll getters can enter this lifecycle while
        // response bytes have not yet produced any HTML nodes: the view then
        // has no child.
        let view = CreateLayoutView(tree, document);
        LayoutTreeBuilder::BeginElementLayoutTreeAttachment(unsafe { &mut *view });
        let document_element = document
            .Node(document.Root())
            .Children()
            .iter()
            .copied()
            .find(|&i| document.Node(i).Type() == DOMNodeType::kElement);
        LayoutTreeBuilder::SetDocumentElement(
            unsafe { &mut *view },
            document_element.map(|index| document.NodeHandle(index)),
        );
        if let Some(index) = document_element {
            // A document element rendered in the top layer (a fullscreen
            // <html>) is a LayoutView child in top-layer order, after its
            // ::backdrop (LayoutTreeBuilderForElement::ParentLayoutObject and
            // NextLayoutObject, layout_tree_builder.cc:70-88); AppendTopLayer
            // places it.
            if !document.IsRenderedInTopLayer(index) {
                AppendSelectedChildren(
                    &mut tree,
                    document,
                    interaction,
                    document.Root(),
                    view,
                    None,
                    None,
                    &[index],
                );
            }
        }
        AppendTopLayer(&mut tree, document, interaction, view);
        LayoutTreeBuilder::FinishElementLayoutTreeAttachment(unsafe { &mut *view });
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
                        .is_some_and(|style| style.Display() != style_values::EDisplay::kInline)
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

// Node::MarkAncestorsWithChildNeedsReattachLayoutTree (core/dom/node.cc:
// 1634-1675). Keep the paths of the pending inputs before coalescing their
// roots. Style recalc and synchronous layout consume different batches.
fn LayoutTreeRebuildPaths(document: &Document) -> HashSet<usize> {
    let state = document.StyleState();
    let mut paths = HashSet::new();
    for &id in state.layout_tree_roots.iter()
        .chain(state.layout_style_nodes.iter())
        .chain(&state.geometry_input_nodes)
        .chain(&state.layout_reattach_nodes)
    {
        let mut node = document.FindNodeById(id);
        while let Some(index) = node {
            if !paths.insert(index) {
                break;
            }
            node = document.FlatTreeParentElement(index);
        }
    }
    paths
}

// Element::RebuildLayoutTree (element.cc:6096-6186) and
// ContainerNode::RebuildChildrenLayoutTrees (container_node.cc:1622-1661).
// The ordinary child walk may leave clean branches attached. Contexts with
// their own attachment ordering still use their enclosing attachment root.
fn RebuildChildrenLayoutTrees(
    document: &Document,
    interaction: &UserInteractionState,
    root: usize,
    parent: usize,
    paths: &HashSet<usize>,
    reattach: &[u64],
    update: &mut LayoutTreeUpdate<'_>,
) -> bool {
    let node = document.Node(root);
    let id = node.Id();
    let state = document.StyleState();
    if !state.child_needs_reattach_layout_tree.contains(&id)
        || state.layout_reattach_nodes.contains(&id)
        || state.layout_style_nodes.contains(&id)
        || state.geometry_input_nodes.contains(&id)
        || node.Namespace() != DOMNamespace::kHTML
        || parent == document.Root()
        || document.HasScrollMarkerGroups()
        || document.ShadowRoot(root).is_some()
        || document.IsSlotSupportingAssignment(root)
        || document.OverscrollMembersDOMSorted(root).is_some()
    {
        return false;
    }
    let Some(resolved) = document.ResolvedStyleFor(root) else { return false };
    let Some(style) = resolved.ComputedStyle() else { return false };
    if resolved.first_letter.is_some() || resolved.marker.is_some()
        || ElementKind(document, root, style) != NodeKind::kBox
    {
        return false;
    }
    let can_visit = |child_id, attached: &StyleComputedStyle| {
        let Some(child) = document.FindNodeById(child_id) else { return false };
        !paths.contains(&child)
            && document.Node(child).Type() == DOMNodeType::kElement
            // Element::RebuildLayoutTree visits pseudo-elements separately
            // from ContainerNode's child list (element.cc:6148-6177). They
            // have an originating parent but no ordinary child-list entry.
            && document.PseudoElementFacts(child).is_none()
            && document.Node(child).Parent() == Some(root)
            && !document.IsRenderedInTopLayer(child)
            && document.ResolvedStyleFor(child).is_some_and(|current| {
                current.own_generates_box && !current.display_contents
                    && current.ComputedStyle().is_some_and(|style| std::ptr::eq(style, attached))
            })
    };
    update.RebuildChildrenLayoutTrees(
        id,
        document.Node(parent).Id(),
        style,
        &can_visit,
        |tree, object| {
            tree.Reattach(reattach);
            LayoutTreeBuilder::BeginElementLayoutTreeAttachment(object);
            AppendPseudoElement(
                tree, document, root, id, object, resolved.before.as_ref(), true, None,
            );
            // Blink inserts before the following sibling in reverse order.
            // Our builder keeps the preceding sibling in attachment order
            // (NeedsCollapsibleWhitespace), including on a clean visit.
            for &child in node.Children() {
                let current = document.Node(child);
                if current.Type() == DOMNodeType::kElement
                    && tree.DidVisitElement(object, current.Id())
                {
                    continue;
                }
                AppendSelectedChildren(
                    tree, document, interaction, root, object, None, None, &[child],
                );
            }
            AppendPseudoElement(
                tree, document, root, id, object, resolved.after.as_ref(), false, None,
            );
            LayoutTreeBuilder::FinishElementLayoutTreeAttachment(object);
        },
    )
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
    // The Document's own LayoutView (a viewport style its in-place SetStyle
    // did not apply) has no element attachment root; only the
    // whole-document attach re-creates or re-styles it.
    let document_id = document.Node(document.Root()).Id();
    if state.layout_tree_roots.contains(&document_id)
        || state.layout_style_nodes.contains(&document_id)
    {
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
    roots.stable_sort();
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
    // A subtree inside (or at) a scroller with a ::scroll-marker-group feeds
    // that group's boxes, which live outside the subtree (a sibling of the
    // scroller): ScrollMarkerPseudoElement::AttachLayoutTree marks the
    // scroller so layout repopulates the group (scroll_marker_pseudo_element.
    // cc:229-244, BlockNode::HandleScrollMarkerGroup). Rechrom populates
    // groups at attachment, so such a rebuild takes the whole-document
    // attach, which attaches the scroller, its group and its markers again.
    if document.HasScrollMarkerGroups()
        && roots.iter().any(|&root| {
            let mut current = Some(root);
            while let Some(node) = current {
                if document.ScrollMarkerGroupPseudoElement(node).is_some() {
                    return true;
                }
                current = document.FlatTreeParentElement(node);
            }
            false
        })
    {
        return false;
    }
    let _apply_trace = browser_tracing::span("layout", "DOM.ApplyAttachmentSubtrees");
    let mut reattach = state
        .layout_reattach_nodes
        .iter()
        .copied()
        .collect::<Vec<_>>();
    let rebuild_paths = (!state.child_needs_reattach_layout_tree.is_empty())
        .then(|| LayoutTreeRebuildPaths(document));
    let mut completed = HashSet::new();
    for mut root in roots {
        if IsWithinAttachmentRoots(document, &completed, root) {
            continue;
        }
        loop {
            // A top-layer box's layout parent is the LayoutView, not its
            // flat-tree parent's box (LayoutTreeBuilderForElement::
            // ParentLayoutObject, layout_tree_builder.cc:85-88). Its
            // reattachment, with its ::backdrop, takes the whole-document
            // attach, which places both in top-layer order.
            if document.IsRenderedInTopLayer(root) {
                return false;
            }
            // The document element's layout parent is the Document's
            // LayoutView (Document::AttachLayoutTree), keyed by the
            // Document node; Element::ReattachLayoutTree of <html> reattaches
            // under it.
            let Some(parent_index) = document.FlatTreeParentElement(root).or_else(|| {
                (document.DocumentElement() == Some(root)).then(|| document.Root())
            }) else {
                return false;
            };
            // Element::ReattachLayoutTree: Layout detaches the root's
            // resident subtree and attaches it again under the parent's
            // LayoutObject through the lent LayoutTreeBuilder.
            let mut reattached = false;
            receive(document, LayoutMutation::TreeUpdate(&mut |update: &mut LayoutTreeUpdate<'_>| {
                if let Some(paths) = &rebuild_paths {
                    if RebuildChildrenLayoutTrees(
                        document, interaction, root, parent_index, paths, &reattach, update,
                    ) {
                        reattached = true;
                        return;
                    }
                }
                reattached = update.ReattachLayoutTree(
                    document.Node(root).Id(),
                    document.Node(parent_index).Id(),
                    |tree: &mut LayoutTreeBuilder<'_>, parent: &mut LayoutObject| {
                        tree.Reattach(&reattach);
                        // The document element (re)attaching under the
                        // Document's LayoutView: a <html> inserted after the
                        // view was created (streamed markup, a replaced
                        // documentElement) or restored from display:none.
                        // Record it on the view as the whole-document attach
                        // does, so the scrolling element's scroll APIs reach
                        // the view's PaintLayerScrollableArea
                        // (LocalFrameView::LayoutViewport) and the view's
                        // scroller is named by it.
                        if parent_index == document.Root() {
                            LayoutTreeBuilder::SetDocumentElement(
                                &mut *parent,
                                document
                                    .DocumentElement()
                                    .map(|index| document.NodeHandle(index)),
                            );
                        }
                        AppendSelectedChildren(
                            tree,
                            document,
                            interaction,
                            parent_index,
                            parent,
                            None,
                            None,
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
