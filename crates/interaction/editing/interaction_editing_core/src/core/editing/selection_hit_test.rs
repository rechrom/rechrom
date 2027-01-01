// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: editing_utilities.cc:1344-1435.
use super::position::{Position, PositionWithAffinity};
use crate::core::editing::editing_position_context::EditingPositionContext;
use crate::core::editing::editing_position_context::MouseSelectionHit;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};

pub fn UserSelectContainBoundaryOf(
    ctx: &EditingPositionContext<'_>,
    position: &Position<u64>,
) -> Option<u64> {
    if let Some(control) = ctx.TextControlForPosition(position) {
        if ctx
            .PlaceholderElement(&control)
            .as_ref()
            .zip(position.ComputeContainerNode(ctx).as_ref())
            .is_some_and(|(placeholder, container)| ctx.DOMContains(placeholder, container))
        {
            return None;
        }
        return ctx.InnerEditorElement(&control);
    }
    ctx.RootEditableElementOf(position)
}
pub fn PositionRespectingEditingBoundary(
    ctx: &EditingPositionContext<'_>,
    position: &Position<u64>,
    hit: &MouseSelectionHit,
) -> PositionWithAffinity<u64> {
    let Some(target) = ctx.TargetNode(hit) else {
        return PositionWithAffinity::default();
    };
    if !EditingPositionContext::HasLayoutObject(ctx, &target) {
        return PositionWithAffinity::default();
    }
    let editable = UserSelectContainBoundaryOf(ctx, position);
    if (editable.is_none()
        || !ctx.NoExtendSelectionToUserSelectNoneOutOfFlowUnlessEditableEnabled())
        && ctx.NoExtendSelectionToUserSelectNoneOutOfFlowEnabled()
        && !position.IsNull()
        && !EditingPositionContext::IsSelectable(ctx, &target)
        && !ctx.HaveSameOutOfFlowAncestor(position.AnchorNode().unwrap(), &target)
    {
        return PositionWithAffinity::default();
    }
    if editable
        .as_ref()
        .is_none_or(|editable| ctx.DOMContains(editable, &target))
    {
        return ctx.HitPosition(hit);
    }
    let editable = editable.unwrap();
    if !EditingPositionContext::HasLayoutObject(ctx, &editable)
        || !ctx.VisibleToHitTesting(&editable)
    {
        return PositionWithAffinity::default();
    }
    ctx.PositionForPointInContainBoundary(hit, &target, &editable)
}

use super::markers::document_marker_controller::{
    DocumentMarkerController, MarkerType, MarkerTypes,
};
use interaction_query::markers::{IMarkerGeometryQuery, MarkerProbe};
use layout::values::{EditingPosition, EditingPositionWithAffinity as Caret, EditingTextAffinity};

/// Source selection_controller.cc:1360-1370. Check the DOM parent before
/// looking for a spelling group in the flat tree.
pub fn HitTestResultIsMisspelled(
    geometry: &dyn IMarkerGeometryQuery,
    focused: Option<u64>,
    markers: &DocumentMarkerController<u64>,
    position: Caret,
    page_default: bool,
) -> bool {
    markers
        .FirstMarkerAtHit(
            geometry,
            position,
            MarkerProbe::Spelling {
                focused,
                page_default,
            },
            MarkerTypes::Misspelling(),
        )
        .and_then(|marker| markers.GetMarkerGroupForMarker(&marker))
        .is_some()
}

/// DocumentMarkerGroup::Bounds uses DOM order even on a flat-tree hit.
pub fn SpellCheckMarkerGroupAtPosition(
    geometry: &dyn IMarkerGeometryQuery,
    markers: &DocumentMarkerController<u64>,
    position: Caret,
) -> Option<(Caret, Caret)> {
    let marker = markers.FirstMarkerAtHit(
        geometry,
        position,
        MarkerProbe::Word,
        MarkerTypes::Misspelling(),
    )?;
    let group = markers.GetMarkerGroupForMarker(&marker)?;
    let endpoint = |p: &Position<u64>| {
        EditingPosition::new(
            *p.AnchorNode().expect("marker text node"),
            p.OffsetInAnchor(),
        )
    };
    let (start, end) =
        group.BoundsBy(|a, b| geometry.CompareDOMPositions(endpoint(a), endpoint(b)))?;
    let caret = |p| Caret {
        position: endpoint(p),
        affinity: EditingTextAffinity::Downstream,
    };
    Some((caret(&start), caret(&end)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarkerAnnotationType {
    Glic,
    SharedHighlight,
}
/// Source annotation_agent_impl.cc:199-215,468-484. The caller has checked
/// the inner node and frame. Glic takes precedence across the entire word.
pub fn AnnotationAtHitPosition(
    geometry: &dyn IMarkerGeometryQuery,
    markers: &DocumentMarkerController<u64>,
    position: Caret,
) -> Option<MarkerAnnotationType> {
    if markers.HasAnnotationAtHit(geometry, position, MarkerType::Glic) {
        return Some(MarkerAnnotationType::Glic);
    }
    markers
        .HasAnnotationAtHit(geometry, position, MarkerType::TextFragment)
        .then_some(MarkerAnnotationType::SharedHighlight)
}
