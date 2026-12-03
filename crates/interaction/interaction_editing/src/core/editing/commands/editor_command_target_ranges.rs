// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source editor_command.cc:221-259; editing_utilities.cc:761-774,846-868.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::editor_command_input_type::SelectionModifyDirection;
use crate::core::editing::{
    backspace_state_machine::PreviousBackwardDeletionOffset,
    position::{Position, PositionDOM, PositionTree, TextAffinity},
    selection_modifier::{
        NoXPosForVerticalArrowNavigation, SelectionModifier, SelectionModifyAlteration,
    },
    text_granularity::TextGranularity,
    visible_selection::VisibleSelection,
};
use std::rc::Rc;
// TODO(I2): one impl (EditingPositionContext or its call-scoped wrappers in
// editing_position_context/). The VisibleUnits / VisiblePosition /
// SelectionModifier translations are generic over these facets and the
// PositionTree Node; folding the ~30 facets into inherent methods needs a
// compiler pass (facets share method names such as IsEditable, and C::Node
// becomes u64 across ~40 files).
pub trait BackwardDeletionContext: PositionDOM {
    /// Retain the canonical CharacterData UTF-16 owner, without flattening DOM.
    fn CharacterDataUTF16ForDeletion(&self, node: &Self::Node) -> Rc<[u16]>;
}
pub fn PreviousBackwardDeletionPosition(
    ctx: &EditingPositionContext<'_>,
    position: &Position<u64>,
) -> Position<u64> {
    position.PreviousWithOffset(ctx, |node, offset| {
        if offset <= 1 {
            return 0;
        }
        if !ctx.IsText(node) {
            return offset - 1;
        }
        PreviousBackwardDeletionOffset(&ctx.CharacterDataUTF16ForDeletion(node), offset)
    })
}
pub fn NarrowSelectionToBackwardDeletionUnit(
    ctx: &EditingPositionContext<'_>,
    selection: &VisibleSelection<u64>,
) -> VisibleSelection<u64> {
    if selection.anchor.IsNull() || selection.anchor == selection.focus {
        return selection.clone();
    }
    if selection.anchor.ComputeContainerNode(ctx) != selection.focus.ComputeContainerNode(ctx) {
        return selection.clone();
    }
    let anchor_offset = selection.anchor.ComputeOffsetInContainerNode(ctx);
    let focus_offset = selection.focus.ComputeOffsetInContainerNode(ctx);
    // C++ subtraction is signed: a forward selection does not enter this path.
    if anchor_offset <= focus_offset || anchor_offset - focus_offset <= 1 {
        return selection.clone();
    }
    let end = if ctx.ComparePositions(&selection.anchor, &selection.focus)
        == Some(std::cmp::Ordering::Greater)
    {
        &selection.anchor
    } else {
        &selection.focus
    };
    VisibleSelection {
        anchor: end.clone(),
        focus: PreviousBackwardDeletionPosition(ctx, end),
        affinity: TextAffinity::Downstream,
    }
}
/// The read-only selection stage of editor_command.cc:235-258. The modifier
/// owns flat-tree movement and its Selection() performs the source DOM-tree
/// conversion before backward-code-point narrowing. Native assembly may borrow
/// resident geometry here without implementing mutation or event-dispatch ports.
pub fn ComputeTargetRangeSelection(
    geometry: &EditingPositionContext<'_>,
    dom_geometry: &EditingPositionContext<'_>,
    flat_selection: VisibleSelection<u64>,
    directional: bool,
    direction: SelectionModifyDirection,
    granularity: TextGranularity,
) -> Option<VisibleSelection<u64>> {
    let mut modifier = SelectionModifier::new(flat_selection, NoXPosForVerticalArrowNavigation());
    modifier.SetSelectionIsDirectional(directional);
    let before = modifier.Selection(geometry);
    let extended_caret = !before.anchor.IsNull() && before.anchor == before.focus;
    if extended_caret {
        modifier.Modify(
            geometry,
            SelectionModifyAlteration::Extend,
            direction,
            granularity,
        );
    }
    let mut selection = modifier.Selection(geometry);
    if selection.anchor.IsNull() {
        return None;
    }
    if foundation::RuntimeEnabledFeatures::TargetRangesForBackwardDeletionUnitEnabled()
        && extended_caret
        && direction == SelectionModifyDirection::Backward
        && granularity == TextGranularity::kCharacter
    {
        selection = NarrowSelectionToBackwardDeletionUnit(dom_geometry, &selection);
    }
    Some(selection)
}
