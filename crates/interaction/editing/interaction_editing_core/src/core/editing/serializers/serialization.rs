// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! serialization.cc:544–685 and editing_utilities.cc:1319–1338, pinned
//! 6c1d401fcca5. Fragment nodes belong to the destination Document throughout.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};

/// Values read from the live context range after preparing layout. The block
/// identity is borrowed from that document, not a cloned editing model.
#[derive(Clone, Debug)]
pub struct TextFragmentContext<N> {
    pub richly_editable: bool,
    pub preserve_newlines: bool,
    pub enclosing_block_to_clone: Option<N>,
    pub default_paragraph_separator: super::super::editor::EditorParagraphSeparator,
}
/// FrameSelection::ComputeRangeForSerialization, frame_selection.cc:1307–1329.
/// DOM endpoints convert to flat-tree positions before visible canonicalization;
/// rendering normalization uses the original caret owners for both endpoints.
pub fn ComputeRangeForSerialization(
    dom: &EditingPositionContext<'_>,
    flat: &EditingPositionContext<'_>,
    anchor: &super::super::position::Position<u64>,
    focus: &super::super::position::Position<u64>,
) -> Option<(
    super::super::position::Position<u64>,
    super::super::position::Position<u64>,
)> {
    use super::super::{
        compare_positions,
        position::{PositionWithAffinity, TextAffinity},
        position_conversion,
        visible_position::VisiblePosition,
        visible_selection,
    };
    let anchor = position_conversion::ToPositionInFlatTree(dom, flat, anchor);
    let focus = position_conversion::ToPositionInFlatTree(dom, flat, focus);
    if anchor.IsNull() || focus.IsNull() {
        return None;
    }
    let (start, end) = if compare_positions::CompareFlatPositions(flat, &anchor, &focus)?
        == std::cmp::Ordering::Greater
    {
        (focus, anchor)
    } else {
        (anchor, focus)
    };
    let start = VisiblePosition::Create(
        flat,
        PositionWithAffinity {
            position: start,
            affinity: TextAffinity::Downstream,
        },
    )
    .DeepEquivalent()
    .clone();
    let end = VisiblePosition::Create(
        flat,
        PositionWithAffinity {
            position: end,
            affinity: TextAffinity::Downstream,
        },
    )
    .DeepEquivalent()
    .clone();
    if start.IsNull()
        || end.IsNull()
        || compare_positions::CompareFlatPositions(flat, &start, &end)? != std::cmp::Ordering::Less
    {
        return None;
    }
    visible_selection::NormalizeSelectionRange(flat, &start, &end)
}
