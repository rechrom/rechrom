// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: selection_controller.cc:712-826,1026-1053,1321-1356.
// Mouse, long press and two-finger tap share the same live controller.
use crate::{
    controller::SelectionController, FrameFlatSelection as S, PointerSelectionCommit,
    PointerSelectionExpansion as Expansion,
};
use interaction_editing_core::core::editing::{
    frame_selection_positions::PointerHitResult as H,
    selection_controller::{
        PreparedSelectionGeometry, SelectionGeometryPreparation, SelectionState,
    },
    set_selection_options::SetSelectionOptions,
    text_granularity::TextGranularity,
};
use interaction_event_dispatch::core::dom::events::{
    event::EventTargetRef, event_dispatch_result::DispatchEventResult,
};

impl SelectionController<'_, '_> {
    // Source: selection_controller.cc:712-747. No native borrow survives
    // selectstart; positions are checked again in the live document afterward.
    pub fn UpdateSelectionForMouseDownDispatchingSelectStart(
        &self,
        target: Option<&EventTargetRef>,
        selection: &S,
        options: SetSelectionOptions,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if target
            .is_some_and(|node| self.frame.HasLayoutObject(node) && !self.frame.IsSelectable(node))
        {
            return false;
        }
        let dispatch = self.DispatchSelectStart(target);
        let valid = self.frame.IsSelectionValidAfterEvent(selection);
        if dispatch != DispatchEventResult::kNotCanceled || !self.frame.IsAvailable() {
            return false;
        }
        prepared.Prepare(SelectionGeometryPreparation::StyleAndLayoutForSelection);
        let visible = if valid {
            self.frame.VisibleSelection(selection)
        } else {
            self.frame.Empty()
        };
        self.gesture.selection_state.set(if visible.IsRange() {
            SelectionState::kExtendedSelection
        } else {
            SelectionState::kPlacedCaret
        });
        self.engines
            .commit
            .Commit(self.frame, &visible, PointerSelectionCommit::Place(options));
        true
    }
    // Source: selection_controller.cc:749-826,881-900.
    pub fn SelectClosestWordFromHitTestResult(
        &self,
        hit: &H,
        append_whitespace: bool,
        touch: bool,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        let Some(node) = self.frame.InnerPossiblyPseudoNode(hit) else {
            return false;
        };
        if !self.frame.HasLayoutObject(&node) || !self.frame.IsSelectable(&node) {
            return false;
        }
        let position = self
            .frame
            .PositionOfHit(hit, touch && self.frame.HasImage(hit));
        let selection = position.as_ref().map_or_else(
            || self.frame.Empty(),
            |position| {
                self.frame
                    .ExpandWithGranularity(&self.frame.Collapse(position), TextGranularity::kWord)
            },
        );
        if selection.Endpoints().is_none_or(|(start, end)| start > end) {
            return false;
        }
        if touch {
            if !self.frame.HasSelectableWord(&selection) {
                return false;
            }
            if position.as_ref().is_some_and(|position| {
                self.frame
                    .IsLastPositionInEditableRoot(position, &selection)
            }) {
                return false;
            }
        }
        let expanded = self.engines.ranges.Expand(
            self.frame,
            &node,
            selection,
            Expansion::Word { append_whitespace },
        );
        self.UpdateSelectionForMouseDownDispatchingSelectStart(
            Some(&node),
            &expanded,
            SetSelectionOptions {
                granularity: TextGranularity::kWord,
                should_show_handle: touch,
                ..Default::default()
            },
            prepared,
        )
    }
    // Source: selection_controller.cc:1026-1053.
    pub fn SetCaretAtHitTestResult(&self, hit: &H, prepared: &dyn PreparedSelectionGeometry) {
        let Some(node) = self.frame.InnerPossiblyPseudoNode(hit) else {
            return;
        };
        let position = self
            .frame
            .PositionOfHit(hit, false)
            .or_else(|| self.frame.FirstPositionInOrBefore(&node));
        let selection = position.as_ref().map_or_else(
            || self.frame.Empty(),
            |position| {
                self.engines.ranges.Expand(
                    self.frame,
                    &node,
                    self.frame.Collapse(position),
                    Expansion::UserSelectAll,
                )
            },
        );
        self.UpdateSelectionForMouseDownDispatchingSelectStart(
            Some(&node),
            &selection,
            SetSelectionOptions {
                should_show_handle: true,
                ..Default::default()
            },
            prepared,
        );
    }
    // Source: selection_controller.cc:1321-1356.
    pub fn HandleGestureLongPress(
        &self,
        hit: &H,
        long_press_link_select_text: bool,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if !self.frame.IsAvailable() || (!long_press_link_select_text && self.frame.IsLiveLink(hit))
        {
            return false;
        }
        let Some(node) = self.frame.InnerPossiblyPseudoNode(hit) else {
            return false;
        };
        prepared.Prepare(SelectionGeometryPreparation::StyleAndLayoutTree);
        if !(self.frame.IsEditable(&node)
            || self.frame.NodeIsText(&node)
            || self.frame.CanStartSelection(&node))
        {
            return false;
        }
        if self.SelectClosestWordFromHitTestResult(hit, false, true, prepared) {
            return self.frame.IsAvailable();
        }
        if !self.frame.IsConnected(&node) || !self.frame.HasLayoutObject(&node) {
            return false;
        }
        self.SetCaretAtHitTestResult(hit, prepared);
        false
    }
}
