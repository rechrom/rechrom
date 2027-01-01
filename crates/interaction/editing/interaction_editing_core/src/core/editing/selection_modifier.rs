// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source selection_modifier.h:43-156; selection_modifier.cc:54-1165.
//! Selection motion is synchronous. Only positions and navigation state
//! can outlive a geometry read, including a deletion's paragraph exit.
use super::{
    commands::editor_command_input_type::SelectionModifyDirection,
    editing_position_context::EditingPositionContext, position::PositionWithAffinity,
    text_granularity::TextGranularity, visible_selection::VisibleSelection,
};
use foundation::{LayoutUnit, TextDirection};

pub use super::commands::editor_command_input_type::SelectionModifyDirection as ModifyDirection;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionModifyAlteration {
    Move,
    Extend,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionModifyVerticalDirection {
    Up,
    Down,
}
#[derive(Clone, Debug)]
pub struct VisualCaretMoveResult<N> {
    pub position: PositionWithAffinity<N>,
    pub bidi_level: Option<u8>,
    pub entered_bidi_run: bool,
}
pub fn NoXPosForVerticalArrowNavigation() -> LayoutUnit {
    LayoutUnit::Min()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMove {
    Step {
        direction: SelectionModifyDirection,
        granularity: TextGranularity,
    },
    Page {
        direction: SelectionModifyVerticalDirection,
        distance: i32,
    },
}

/// Both selections are in the flat tree. The prepared range is the basis
/// for accessibility direction. The current range is the next step's input.
pub struct SelectionMovement {
    pub prepared: VisibleSelection<u64>,
    pub current: VisibleSelection<u64>,
    pub x_pos: LayoutUnit,
    pub caret_bidi_level: Option<u8>,
    pub entered_bidi_run: bool,
    pub directional: bool,
}

impl SelectionMovement {
    pub fn new(current: VisibleSelection<u64>, directional: bool) -> Self {
        Self {
            prepared: VisibleSelection::default(),
            current,
            x_pos: NoXPosForVerticalArrowNavigation(),
            caret_bidi_level: None,
            entered_bidi_run: false,
            directional,
        }
    }

    pub fn Selection(&self, geometry: &EditingPositionContext<'_>) -> VisibleSelection<u64> {
        geometry.CreateVisibleSelectionInDOMTree(&self.current)
    }
}

// Kept: frame navigation, target range prediction and typing deletion
// share one installed movement policy. Only the caller publishes a change.
pub trait ISelectionModifierEngine {
    fn Modify(
        &self,
        geometry: &EditingPositionContext<'_>,
        state: &mut SelectionMovement,
        alteration: SelectionModifyAlteration,
        movement: SelectionMove,
    ) -> bool;

    fn DirectionOfSelection(
        &self,
        geometry: &EditingPositionContext<'_>,
        state: &SelectionMovement,
    ) -> TextDirection;
}
