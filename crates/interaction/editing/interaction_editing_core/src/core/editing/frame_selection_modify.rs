// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source frame_selection.cc:583-715; blink_ax_event_intent.cc:214-344.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    commands::editor_command_input_type::SelectionModifyDirection,
    frame_selection::FrameSelection,
    position::TextAffinity,
    selection_modifier::{ISelectionModifierEngine, SelectionModifyAlteration, SelectionMove, SelectionMovement},
    set_selection_options::{SetSelectionBy, SetSelectionOptions},
    text_granularity::TextGranularity,
    visible_selection::VisibleSelection,
};
use foundation::TextDirection;
use interaction_event_dispatch::core::dom::{
    events::event_dispatch_result::DispatchEventResult,
    events::event_dispatcher::{
        AXSelectionCommand, AXSelectionIntent, AXSelectionMoveDirection, AXSelectionTextBoundary,
    },
};
use std::cell::Cell;

/// Values retained by FrameSelection while the call-scoped geometry borrow is
/// released for selectstart. No document or Layout owner crosses dispatch.
#[derive(Clone, Copy)]
pub struct SelectionModificationState {
    pub x_pos: foundation::LayoutUnit,
    pub caret_bidi_level: Option<u8>,
    pub entered_bidi_run: bool,
    pub directional: bool,
    pub bidi_visual_order: bool,
}
pub struct PreparedSelectionModification<S> {
    pub selection: S,
    pub modified: bool,
    pub spatial_navigation: bool,
    pub intent: AXSelectionIntent,
    pub state: SelectionModificationState,
}
/// The same modifier path as Modify below, with only immutable results leaving
/// the resident geometry call. Publication still belongs to FrameSelection.
pub fn PrepareSelectionModification<S>(
    engine: &dyn ISelectionModifierEngine,
    geometry: &EditingPositionContext<'_>,
    selection: VisibleSelection<u64>,
    mut state: SelectionModificationState,
    alter: SelectionModifyAlteration,
    direction: SelectionModifyDirection,
    granularity: TextGranularity,
    build: impl FnOnce(&VisibleSelection<u64>) -> S,
) -> PreparedSelectionModification<S> {
    let mut modifier = SelectionMovement::new(selection, state.directional);
    modifier.x_pos = state.x_pos;
    if state.bidi_visual_order {
        modifier.caret_bidi_level = state.caret_bidi_level;
        modifier.entered_bidi_run = state.entered_bidi_run;
    }
    let modified = engine.Modify(
        geometry,
        &mut modifier,
        alter,
        SelectionMove::Step { direction, granularity },
    );
    let intent = selection_intent(
        alter,
        direction,
        granularity,
        engine.DirectionOfSelection(geometry, &modifier),
        geometry.Behavior().ShouldSkipSpaceWhenMovingRight(),
    );
    let mut result = modifier.Selection(geometry);
    if state.bidi_visual_order {
        let previous = state.caret_bidi_level;
        state.caret_bidi_level = modifier.caret_bidi_level;
        state.entered_bidi_run = modifier.entered_bidi_run;
        if let Some(level) = state.caret_bidi_level {
            result.affinity = if previous == Some(level) && level & 1 == 0 {
                TextAffinity::Upstream
            } else {
                TextAffinity::Downstream
            };
        }
    }
    state.x_pos = modifier.x_pos;
    PreparedSelectionModification {
        selection: build(&result),
        modified,
        spatial_navigation: geometry.IsSpatialNavigationEnabled(),
        intent,
        state,
    }
}
fn selection_intent(
    alter: SelectionModifyAlteration,
    direction: SelectionModifyDirection,
    granularity: TextGranularity,
    text_direction: TextDirection,
    skip_spaces: bool,
) -> AXSelectionIntent {
    use AXSelectionMoveDirection as D;
    use AXSelectionTextBoundary as B;
    let direction = match direction {
        SelectionModifyDirection::Backward => D::Backward,
        SelectionModifyDirection::Forward => D::Forward,
        SelectionModifyDirection::Left => {
            if text_direction == TextDirection::kLtr {
                D::Backward
            } else {
                D::Forward
            }
        }
        SelectionModifyDirection::Right => {
            if text_direction == TextDirection::kLtr {
                D::Forward
            } else {
                D::Backward
            }
        }
    };
    let backward = direction == D::Backward;
    let boundary = match granularity {
        TextGranularity::kCharacter => B::Character,
        TextGranularity::kWord => {
            if backward || skip_spaces {
                B::WordStart
            } else {
                B::WordEnd
            }
        }
        TextGranularity::kSentence => B::SentenceStart,
        TextGranularity::kLine => B::LineStart,
        TextGranularity::kParagraph => B::ParagraphStart,
        TextGranularity::kSentenceBoundary => {
            if backward {
                B::SentenceStart
            } else {
                B::SentenceEnd
            }
        }
        TextGranularity::kLineBoundary => {
            if backward {
                B::LineStart
            } else {
                B::LineEnd
            }
        }
        TextGranularity::kParagraphBoundary => {
            if backward {
                B::ParagraphStart
            } else {
                B::ParagraphEnd
            }
        }
        TextGranularity::kDocumentBoundary => B::WebPage,
    };
    AXSelectionIntent {
        command: if alter == SelectionModifyAlteration::Extend {
            AXSelectionCommand::ExtendSelection
        } else {
            AXSelectionCommand::MoveSelection
        },
        direction,
        boundary,
    }
}
struct ResetModified<'a>(&'a Cell<bool>, bool);
impl Drop for ResetModified<'_> {
    fn drop(&mut self) {
        self.0.set(self.1)
    }
}
impl FrameSelection {
    pub(super) fn ModifySelection(
        &self,
        ctx: &crate::core::editing::commands::local_editor_commands::MovementContext<'_>,
        alter: SelectionModifyAlteration,
        direction: SelectionModifyDirection,
        granularity: TextGranularity,
        by: SetSelectionBy,
    ) -> bool {
        let document = self.selection_editor.DocumentIdentity();
        let Some(result) = ctx.PrepareModification(
            &self.selection_editor.Current(),
            SelectionModificationState {
                x_pos: self.x_pos_for_vertical_arrow_navigation.get(),
                caret_bidi_level: self.caret_bidi_level.get(),
                entered_bidi_run: self.entered_bidi_run.get(),
                directional: self.is_directional.get(),
                bidi_visual_order: self.features.bidi_visual_order_caret_movement,
            },
            alter,
            direction,
            granularity,
        ) else {
            return false;
        };
        if by == SetSelectionBy::kUser && ctx.IsRange(&result.selection) {
            if ctx.CurrentVisibleSelectionIsCaret()
                && ctx.DispatchSelectStart() != DispatchEventResult::kNotCanceled
            {
                return false;
            }
        }
        if !self.selection_editor.IsAvailable()
            || document != self.selection_editor.DocumentIdentity()
        {
            return false;
        }
        if !result.modified {
            return by != SetSelectionBy::kSystem && !result.spatial_navigation;
        }
        let _modified_scope = ResetModified(
            &self.is_being_modified,
            self.is_being_modified.replace(true),
        );
        let _intent = ctx.BeginAXSelectionIntent(result.intent);
        let directional = alter == SelectionModifyAlteration::Extend
            || self
                .Host()
                .EditingBehavior()
                .ShouldConsiderSelectionAsDirectional();
        // Source recomputes the DOM visible conversion after selectstart reentry.
        if self.features.bidi_visual_order_caret_movement {
            self.caret_bidi_level.set(result.state.caret_bidi_level);
            self.entered_bidi_run.set(result.state.entered_bidi_run);
        }
        self.SetSelection(
            ctx.CanonicalizeSelection(&result.selection).0,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                set_selection_by: by,
                is_directional: directional,
                ..Default::default()
            },
        );
        if matches!(
            granularity,
            TextGranularity::kLine | TextGranularity::kParagraph
        ) {
            self.x_pos_for_vertical_arrow_navigation
                .set(result.state.x_pos);
        }
        if by == SetSelectionBy::kUser {
            self.granularity.set(TextGranularity::kCharacter);
        }
        self.ScheduleVisualUpdateForVisualOverflow();
        true
    }
}
