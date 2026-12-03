// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: editing_utilities.cc:1344-1435.
use crate::core::editing::editing_position_context::EditingPositionContext;
use crate::core::editing::editing_position_context::MouseSpellCheckingContext;
use crate::core::editing::editing_position_context::MouseSelectionHit;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    position::{Position, PositionWithAffinity},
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

/// Source selection_controller.cc:1360-1370. Spellcheck's enablement sees the
/// original DOM parent-anchored position; marker lookup then uses flat strategy.
pub fn HitTestResultIsMisspelled(
    dom: &MouseSpellCheckingContext<'_>,
    flat: &EditingPositionContext<'_>,
    markers: &super::markers::document_marker_controller::DocumentMarkerController<u64>,
    position: &super::position::Position<u64>,
    page_default: bool,
) -> bool {
    if position.IsNull() {
        return false;
    }
    let position = position.ParentAnchoredEquivalent(dom);
    if !super::spellcheck::spell_checker::IsSpellCheckingEnabledAt(dom, &position, page_default) {
        return false;
    }
    let position = super::position_conversion::ToPositionInFlatTree(dom, flat, &position);
    markers
        .FirstMarkerGroupAroundPosition(
            flat,
            &position,
            super::markers::document_marker_controller::MarkerTypes::Misspelling(),
        )
        .is_some()
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarkerAnnotationType {
    Glic,
    SharedHighlight,
}
/// Source annotation_agent_impl.cc:199-215,468-484, with source Glic priority.
pub fn AnnotationAtHitPosition(
    dom: &EditingPositionContext<'_>,
    flat: &EditingPositionContext<'_>,
    markers: &super::markers::document_marker_controller::DocumentMarkerController<u64>,
    has_inner_node: bool,
    has_frame: bool,
    position: &super::position::Position<u64>,
) -> Option<MarkerAnnotationType> {
    use super::markers::document_marker_controller::{MarkerType, MarkerTypes};
    if !has_inner_node || !has_frame {
        return None;
    }
    let position = super::position_conversion::ToPositionInFlatTree(dom, flat, position);
    if !markers
        .MarkersAroundPosition(flat, &position, MarkerTypes::Single(MarkerType::Glic))
        .is_empty()
    {
        return Some(MarkerAnnotationType::Glic);
    }
    if !markers
        .MarkersAroundPosition(
            flat,
            &position,
            MarkerTypes::Single(MarkerType::TextFragment),
        )
        .is_empty()
    {
        return Some(MarkerAnnotationType::SharedHighlight);
    }
    None
}
