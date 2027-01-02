// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Storing computed styles on elements, reattach decisions and the
//! post-update effects (Blink Element::SetComputedStyle, StyleRecalcChange,
//! ComputedStyle::ComputeDifference, PostStyleUpdateScope).
#![allow(non_snake_case)]
use super::*;

pub(super) fn PseudoUsesViewportUnits(pseudo: &style_contracts::values::PseudoElement) -> bool {
    unsafe { pseudo.computed_style_owner.Get().as_ref() }
        .is_some_and(|style| style.HasViewportUnits())
        || pseudo
            .marker
            .as_deref()
            .is_some_and(PseudoUsesViewportUnits)
}

pub(super) fn ResolvedStyleUsesViewportUnits(
    style: &style_contracts::values::ResolvedNodeStyle,
) -> bool {
    unsafe { style.computed_style_owner.Get().as_ref() }
        .is_some_and(|style| style.HasViewportUnits())
        || [
            style.before.as_ref(),
            style.after.as_ref(),
            style.first_letter.as_ref(),
            style.placeholder.as_ref(),
            style.marker.as_ref(),
            style.backdrop.as_ref(),
            style.scroll_marker_group_before.as_ref(),
            style.scroll_marker_group_after.as_ref(),
            style.scroll_marker.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(PseudoUsesViewportUnits)
}

pub(super) fn ResolvedStyleChange(
    viewport_dependent_elements: &mut HashSet<usize>,
    index: usize,
    style: ResolvedNodeStyle,
    visual_impact: Option<(StyleUpdateImpact, bool)>,
) -> ComputedStyleChange {
    if ResolvedStyleUsesViewportUnits(&style) {
        viewport_dependent_elements.insert(index);
    } else {
        viewport_dependent_elements.remove(&index);
    }
    match visual_impact {
        Some((impact, reattach)) => ComputedStyleChange::Resolved { style, impact, reattach },
        None => ComputedStyleChange::Ensured(style),
    }
}

// cpp: Element::ShouldStoreComputedStyle, SVGGElement/SVGMarkerElement::
// LayoutObjectIsNeeded. Resource containers still inherit and style descendants
// inside display:none <g>; SVGStopElement retains style without a layout object.
pub(super) fn UsesSVGHiddenContainer(
    document: &StyleDocument,
    index: usize,
    style: &ComputedStyle,
) -> bool {
    let node = document.Query(index).node;
    style.Display() == EDisplay::kNone
        && node.IsElement("g", DOMNamespace::kSVG)
        && FlatTreeStyleParentElement(document, index)
            .is_some_and(|parent| document.Query(parent).node.Namespace() == DOMNamespace::kSVG)
}

pub(super) fn ShouldStoreComputedStyle(
    document: &StyleDocument,
    index: usize,
    style: &ComputedStyle,
) -> bool {
    if style.Display() != EDisplay::kNone {
        return true;
    }
    let view = document.Query(index);
    // Element::ShouldStoreComputedStyle cc:10526-10558. Cache picker
    // appearance before display:none discards the style.
    if view.SelectPartKind() == Some(style_contracts::values::DOMSelectUAPartKind::Picker) {
        if let Some(select) = document.Traverse(index, StyleRelation::SelectPartOwner).First() {
            if let Some(host) = document.Query(select).style.and_then(|s| s.ComputedStyle()) {
                let supports = |appearance| crate::resolver::document_cascade::SupportsBaseAppearance(
                    document, select, appearance,
                );
                let base = supports(style.EffectiveAppearance()) && supports(host.EffectiveAppearance());
                document.RecordPickerAppearance(select, base);
                return !base;
            }
        }
    }
    if view.IsDataList() && crate::resolver::document_cascade::SupportsBaseAppearance(
        document, index, style.EffectiveAppearance(),
    ) {
        return true;
    }
    let node = view.node;
    if node.IsHTMLElement("area") {
        return true;
    }
    if node.Namespace() == DOMNamespace::kSVG {
        let has_svg_parent = FlatTreeStyleParentElement(document, index)
            .is_some_and(|parent| document.Query(parent).node.Namespace() == DOMNamespace::kSVG);
        return has_svg_parent && matches!(node.Name(), "g" | "marker" | "stop");
    }
    false
}

pub(super) struct ReattachElement<'a> {
    pub(super) document: &'a StyleDocument,
    pub(super) index: usize,
}

impl layout_style::style::computed_style::LayoutTreeElement for ReattachElement<'_> {
    fn IsHTMLProgressElement(&self) -> bool {
        self.document.Query(self.index).node.IsHTMLElement("progress")
    }
    fn IsHTMLLegendElement(&self) -> bool {
        self.document.Query(self.index).node.IsHTMLElement("legend")
    }
    fn SupportsBaseAppearance(
        &self,
        appearance: layout_style::style::appearance::AppearanceValue,
    ) -> bool {
        crate::resolver::document_cascade::SupportsBaseAppearance(
            self.document,
            self.index,
            appearance,
        )
    }
}

pub(super) fn StyleImpact(
    document: &StyleDocument,
    index: usize,
    old: Option<&ResolvedNodeStyle>,
    new: &ResolvedNodeStyle,
) -> (StyleUpdateImpact, bool) {
    // The `style_diff` trace category outlives the former style_diff crate.
    let _trace = trace_event::span("style_diff", "ResolvedStyle.ComputeImpact");
    let Some(old) = old else {
        return (StyleUpdateImpact::TREE, true);
    };
    let (Some(old_computed_style), Some(new_computed_style)) =
        (unsafe { old.computed_style_owner.Get().as_ref() }, unsafe {
            new.computed_style_owner.Get().as_ref()
        })
    else {
        return (StyleUpdateImpact::TREE, true);
    };
    let reattach = ComputedStyle::NeedsReattachLayoutTree(
        &ReattachElement { document, index },
        old_computed_style,
        new_computed_style,
    );
    // The ::scroll-marker-group and ::scroll-marker boxes live outside their
    // originating element's box (a sibling of the scroller, and children of
    // the group: BlockNode::PopulateScrollMarkerGroup); any change to them
    // rebuilds the layout tree, which repopulates the group
    // (ScrollMarkerPseudoElement::AttachLayoutTree marks the scroller,
    // scroll_marker_pseudo_element.cc:229-244).
    for (old, new) in [
        (&old.scroll_marker_group_before, &new.scroll_marker_group_before),
        (&old.scroll_marker_group_after, &new.scroll_marker_group_after),
        (&old.scroll_marker, &new.scroll_marker),
    ] {
        if old != new {
            return (StyleUpdateImpact::TREE, true);
        }
    }
    // ::first-line has a cached ComputedStyle but no generated box.
    let line = old_computed_style.FirstLineStyleDifference(new_computed_style);
    let mut pseudo_impact = StyleUpdateImpact {
        layout: line.NeedsFullLayout(),
        paint: line.NeedsNormalPaintInvalidation(),
        reattach: false,
    };
    // LayoutObject::SetStyle (layout_object.cc:3017-3029). A declaration
    // may override the first line even if the ordinary color is unchanged.
    // Merge that difference before deciding whether to send SetStyle.
    if !std::ptr::eq(old_computed_style, new_computed_style) {
        let cached = old_computed_style.GetCachedPseudoElementStyleWithoutArgument(
            PseudoId::kPseudoIdFirstLineInherited,
        );
        if let Some(line) = unsafe { cached.as_ref() } {
            let fields = ::recalc::style_difference::FieldInvalidationDiff(line, new_computed_style);
            let layout = StyleFieldsNeedLayout(line, new_computed_style, fields);
            pseudo_impact.layout |= layout;
            pseudo_impact.paint |= layout || fields != 0;
        }
    }
    for (old, new) in [
        (&old.before, &new.before),
        (&old.after, &new.after),
        (&old.first_letter, &new.first_letter),
        (&old.placeholder, &new.placeholder),
        (&old.backdrop, &new.backdrop),
    ] {
        match (old, new) {
            (None, None) => {}
            (Some(old), Some(new)) => {
                let old_style = unsafe { old.computed_style_owner.Get().as_ref() };
                let new_style = unsafe { new.computed_style_owner.Get().as_ref() };
                let (Some(old_style), Some(new_style)) = (old_style, new_style) else {
                    return (StyleUpdateImpact::TREE, reattach);
                };
                if old.text != new.text
                    || old.content != new.content
                    || old.display_contents != new.display_contents
                    || old_style.Display() != new_style.Display()
                    || old_style.GetPosition() != new_style.GetPosition()
                    || old_style.Floating() != new_style.Floating()
                {
                    return (StyleUpdateImpact::TREE, reattach);
                }
                let fields = ::recalc::style_difference::FieldInvalidationDiff(old_style, new_style);
                let layout = StyleFieldsNeedLayout(old_style, new_style, fields);
                pseudo_impact.layout |= layout;
                // ComputeDifference controls inheritance propagation. Visual
                // invalidation is driven by the generated field groups and
                // the translated special-case layout comparison instead.
                pseudo_impact.paint |= layout || fields != 0;
            }
            _ => return (StyleUpdateImpact::TREE, reattach),
        }
    }
    if reattach
        || old.generates_box != new.generates_box
        || old.own_generates_box != new.own_generates_box
        || old.own_display_contents != new.own_display_contents
        || old_computed_style.Display() != new_computed_style.Display()
        || ComputedStyle::NeedsReinsertLayoutTree(old_computed_style, new_computed_style)
    {
        return (StyleUpdateImpact::TREE, reattach);
    }
    let fields = ::recalc::style_difference::FieldInvalidationDiff(old_computed_style, new_computed_style);
    // cpp: ComputedStyle::VisualInvalidationDiff, computed_style.cc:753-780.
    let layout = StyleFieldsNeedLayout(old_computed_style, new_computed_style, fields);
    // LayoutObject::StyleDidChange (layout_object.cc:3474-3498) and
    // PrePaintTreeWalk::InvalidatePaintForHitTesting (pre_paint_tree_walk.cc:
    // 284-300). Entering or leaving auto changes hit-test data independently
    // of the visual field diff. Pass that change to the retained paint update.
    let was_auto = old_computed_style.EffectiveTouchAction() == foundation::TouchAction::kAuto;
    let is_auto = new_computed_style.EffectiveTouchAction() == foundation::TouchAction::kAuto;
    (
        StyleUpdateImpact {
            reattach: false,
            layout: pseudo_impact.layout || layout,
            paint: pseudo_impact.paint || fields != 0 || layout || was_auto != is_auto,
        },
        reattach,
    )
}

// cpp: ComputedStyle::VisualInvalidationDiff, computed_style.cc:749-780.
// The shared translated second stage covers the document-independent branches
// from DiffNeedsReshape, DiffNeedsFullLayoutAndPaintInvalidation, and
// DiffNeedsFullLayout. Layout Custom remains document-owned and dormant until
// the LayoutWorklet implementation is present.
pub(super) fn StyleFieldsNeedLayout(old: &ComputedStyle, new: &ComputedStyle, fields: u64) -> bool {
    // core/dom/element.cc:5773-5784. A counter directive may leave
    // this box unchanged while altering text in a following sibling.
    old.VisualInvalidationDiffNeedsLayout(new, fields)
        || !old.CounterDirectivesEqual(new)
        || old.ContainsStyle() != new.ContainsStyle()
}
