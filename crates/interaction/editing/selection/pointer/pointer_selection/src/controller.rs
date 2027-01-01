// Copyright (C) 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.h:55-62,116-123,132-153
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-136,162-262,271-413,417-826,881-900,951-1356,1430-1489,1495-1499,1517-1524
// Positions and selections below are the owning DOM engine's native values;
// only source dispatch flags and the original bidi anchor are retained here.

use crate::{
    PointerSelectionCommit, PointerSelectionEngine, PointerSelectionExpansion as Expansion,
    PointerSelectionExtension as Extension,
};
use interaction_editing_core::core::editing::frame_selection_positions::PointerHitResult as H;
use interaction_editing_core::core::editing::{
    gesture_selection::GestureSelectionState,
    selection_controller::{
        MouseEventWithSelectionHit, PreparedSelectionGeometry, SelectionContextMenu,
        SelectionContextMenuEvent, SelectionControllerState, SelectionGeometryPreparation,
        SelectionState,
    },
};
use interaction_editing_core::core::editing::{
    set_selection_options::SetSelectionOptions, text_granularity::TextGranularity,
};
use interaction_event_dispatch::{
    core::dom::events::{event::EventTargetRef, event_dispatch_result::DispatchEventResult},
    public::platform::web_input_event_result::WebInputEventResult,
};
use interaction_input::public::common::input::{
    web_input_event::{Type, WebInputEvent},
    web_mouse_event::WebMouseEvent,
    web_pointer_properties::Button,
};
use pointer_selection_frame::{FrameFlatSelection as S, FrameMouseSelection};
use std::cell::Cell;

/// One synchronous call. Nested dispatch can update the frame's cells, so
/// never hold a mutable state borrow across selectstart or a focus change.
pub struct SelectionController<'a, 'scope> {
    pub(super) frame: &'a FrameMouseSelection<'scope>,
    pub(super) engines: &'a PointerSelectionEngine,
    input_state: &'a SelectionControllerState,
    pub(super) gesture: &'a GestureSelectionState,
    left_click_to_handle_suggestion: bool,
}

impl<'a, 'scope> SelectionController<'a, 'scope> {
    pub fn new(
        frame: &'a FrameMouseSelection<'scope>,
        engines: &'a PointerSelectionEngine,
    ) -> Self {
        let input_state = frame.positions.selection.as_ref();
        Self {
            frame,
            engines,
            input_state,
            gesture: &input_state.gesture_state,
            left_click_to_handle_suggestion: frame.LeftClickToHandleSuggestion(),
        }
    }

    pub fn ContextDestroyed(&self) {
        *self.gesture.original_anchor.borrow_mut() = None;
    }
    // Source: selection_controller.cc:88-136.
    pub(super) fn DispatchSelectStart(&self, node: Option<&EventTargetRef>) -> DispatchEventResult {
        let Some(node) = node else {
            return DispatchEventResult::kNotCanceled;
        };
        if !self.frame.HasLayoutObject(node) {
            return DispatchEventResult::kNotCanceled;
        }
        self.frame.DispatchSelectStart(node)
    }
    fn CanMouseDownStartSelect(&self, node: Option<&EventTargetRef>) -> bool {
        node.is_none_or(|node| {
            !self.frame.HasLayoutObject(node) || self.frame.CanStartSelection(node)
        })
    }
    fn IsEditableBoxEmpty(&self, node: &EventTargetRef) -> bool {
        if self.frame.TextAreaEmptyPlaceholderBreakEnabled() {
            if let Some(empty) = self.frame.EnclosingTextControlValueIsEmpty(node) {
                return empty;
            }
        }
        self.frame
            .RootEditableHasChildren(node)
            .is_none_or(|children| !children)
    }
    // Source: selection_controller.cc:417-559.
    pub fn HandleSingleClick(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        let (Some(node), Some(pseudo)) = (
            self.frame.InnerNode(&event.hit),
            self.frame.InnerPossiblyPseudoNode(&event.hit),
        ) else {
            return false;
        };
        if !self.frame.HasLayoutObject(&node)
            || !self.frame.HasLayoutObject(&pseudo)
            || !self.input_state.mouse_down_may_start_select.get()
        {
            return false;
        }
        let extend = event.event.GetModifiers() & WebInputEvent::kShiftKey != 0
            && !self.frame.IsOverLink(&event.hit)
            && !self.frame.HasImage(&event.hit)
            && !self.frame.IsUserNodeDraggable(&event.hit);
        let position = self
            .frame
            .PositionOfHit(&event.hit, false)
            .and_then(|position| self.frame.VisiblePosition(&position))
            .or_else(|| {
                self.frame
                    .FirstPositionInOrBefore(&node)
                    .and_then(|position| self.frame.VisiblePosition(&position))
            });
        let selection = self.frame.Current();
        let editable = self.frame.IsEditable(&node);
        if editable
            && selection.IsCaret()
            && selection
                .Anchor()
                .zip(position.as_ref())
                .is_some_and(|(anchor, pos)| self.frame.PositionIsEquivalent(&anchor, pos))
        {
            self.gesture.mouse_down_was_single_click_on_caret.set(true);
            if event.event.FromTouch() && self.frame.ShouldToggleMenuWhenCaretTapped() {
                self.HandleTapOnCaret(&node, &selection, prepared);
                return false;
            }
        }
        if self.frame.HasView() {
            let point = event.event.PositionInRootFrame();
            let point = self
                .frame
                .ConvertRootPointToContents((point.x().floor() as f64, point.y().floor() as f64));
            if self
                .input_state
                .RecordSingleClickInSelection(extend, self.frame.Contains(point))
            {
                if !event.event.FromTouch() {
                    return false;
                }
                if self.HandleTapInsideSelection(event, &selection, prepared) {
                    return false;
                }
            }
        }
        if extend && !selection.IsNone() {
            let position = self
                .engines
                .ranges
                .AdjustPosition(self.frame, &node, &selection, position);
            let granularity = self.frame.Granularity();
            let new_selection = if let Some(position) = position {
                let direction = if self.frame.ShouldConsiderSelectionAsDirectional() {
                    Extension::Directional
                } else {
                    Extension::NonDirectional
                };
                self.engines
                    .ranges
                    .Extend(self.frame, selection, &position, granularity, direction)
            } else {
                selection
            };
            self.UpdateSelectionForMouseDownDispatchingSelectStart(
                Some(&node),
                &new_selection,
                SetSelectionOptions {
                    granularity,
                    ..Default::default()
                },
                prepared,
            );
            return false;
        }
        if self.gesture.selection_state.get() == SelectionState::kExtendedSelection {
            self.UpdateSelectionForMouseDownDispatchingSelectStart(
                Some(&node),
                &selection,
                Default::default(),
                prepared,
            );
            return false;
        }
        let Some(position) = position else {
            self.UpdateSelectionForMouseDownDispatchingSelectStart(
                Some(&node),
                &self.frame.Empty(),
                Default::default(),
                prepared,
            );
            return false;
        };
        let show_handle = editable
            && (!self.IsEditableBoxEmpty(&node)
                || event.event.pointer_properties.button != Button::kLeft)
            && event.event.FromTouch();
        let selection = self.engines.ranges.Expand(
            self.frame,
            &node,
            self.frame.Collapse(&position),
            Expansion::UserSelectAll,
        );
        if !self.UpdateSelectionForMouseDownDispatchingSelectStart(
            Some(&node),
            &selection,
            SetSelectionOptions {
                should_show_handle: show_handle,
                ..Default::default()
            },
            prepared,
        ) {
            return false;
        }
        let suggestion = event.event.FromTouch()
            || (self.left_click_to_handle_suggestion
                && event.event.pointer_properties.button == Button::kLeft);
        if editable && suggestion && self.frame.PositionIsValid(&position) {
            self.frame.HandlePotentialSuggestionTap(&position);
        }
        false
    }
    // Source: selection_controller.cc:562-618.
    fn HandleTapOnCaret(
        &self,
        node: &EventTargetRef,
        selection: &S,
        prepared: &dyn PreparedSelectionGeometry,
    ) {
        let show = !self.IsEditableBoxEmpty(node) || !self.frame.IsHandleVisible();
        self.frame.MarkSelectionEndpointsForRepaint(selection);
        if self.UpdateSelectionForMouseDownDispatchingSelectStart(
            Some(node),
            selection,
            SetSelectionOptions {
                should_show_handle: show,
                ..Default::default()
            },
            prepared,
        ) {
            self.frame.ShowContextMenu(SelectionContextMenu::Touch);
        }
    }
    fn HandleTapInsideSelection(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        selection: &S,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if self.frame.ShouldShrinkNextTap() {
            if self.SelectClosestWordFromHitTestResult(&event.hit, false, true, prepared) {
                self.frame
                    .ShowContextMenu(SelectionContextMenu::AdjustSelectionReset);
            }
            return true;
        }
        if self.frame.IsHandleVisible() {
            return false;
        }
        self.frame.MarkSelectionEndpointsForRepaint(selection);
        let node = self.frame.InnerNode(&event.hit);
        if self.UpdateSelectionForMouseDownDispatchingSelectStart(
            node.as_ref(),
            selection,
            SetSelectionOptions {
                should_show_handle: true,
                ..Default::default()
            },
            prepared,
        ) {
            self.frame.ShowContextMenu(SelectionContextMenu::Touch);
        }
        true
    }
    // Source: selection_controller.cc:620-710.
    pub fn UpdateSelectionForMouseDrag(
        &self,
        hit: &H,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> WebInputEventResult {
        if !self.input_state.mouse_down_may_start_select.get() {
            return WebInputEventResult::kNotHandled;
        }
        let Some(target) = self.frame.InnerPossiblyPseudoNode(hit) else {
            return WebInputEventResult::kNotHandled;
        };
        prepared.Prepare(SelectionGeometryPreparation::StyleAndLayoutForSelection);
        let position = if self.frame.SelectionHasFocus() {
            self.frame.PositionRespectingEditingBoundary(hit)
        } else {
            None
        };
        let Some(position) = position.and_then(|position| self.frame.VisiblePosition(&position))
        else {
            return WebInputEventResult::kNotHandled;
        };
        if self.gesture.selection_state.get() == SelectionState::kHaveNotStartedSelection
            && self.DispatchSelectStart(Some(&target)) != DispatchEventResult::kNotCanceled
        {
            return WebInputEventResult::kHandledApplication;
        }
        if !self.frame.IsAvailable() || !self.frame.PositionIsValid(&position) {
            return WebInputEventResult::kNotHandled;
        }
        let extend = self.gesture.selection_state.get() == SelectionState::kExtendedSelection;
        self.gesture
            .selection_state
            .set(SelectionState::kExtendedSelection);
        let selection = self.frame.Current();
        if selection.IsNone() {
            return WebInputEventResult::kNotHandled;
        }
        let Some(position) =
            self.engines
                .ranges
                .AdjustPosition(self.frame, &target, &selection, Some(position))
        else {
            return WebInputEventResult::kNotHandled;
        };
        let adjusted = if extend {
            self.engines.ranges.Extend(
                self.frame,
                selection,
                &position,
                self.frame.Granularity(),
                Extension::Directional,
            )
        } else {
            self.frame.Collapse(&position)
        };
        let visible = if adjusted.IsRange() {
            self.frame.VisibleSelection(&adjusted)
        } else {
            adjusted
        };
        if visible.IsNone() {
            return WebInputEventResult::kNotHandled;
        }
        self.engines.commit.Commit(
            self.frame,
            &visible,
            PointerSelectionCommit::Drag(SetSelectionOptions {
                granularity: self.frame.Granularity(),
                is_directional: extend && self.frame.IsDirectional(),
                ..Default::default()
            }),
        );
        WebInputEventResult::kHandledSystem
    }
    fn SelectClosestWordFromMouseEvent(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if !self.input_state.mouse_down_may_start_select.get() {
            return false;
        }
        self.SelectClosestWordFromHitTestResult(
            &event.hit,
            event.event.click_count == 2 && self.frame.IsSelectTrailingWhitespaceEnabled(),
            event.event.FromTouch(),
            prepared,
        )
    }
    // Source: selection_controller.cc:1055-1140.
    pub fn HandleDoubleClick(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if !self.frame.IsAvailable() {
            return false;
        }
        if !self.gesture.mouse_down_allows_multi_click.get() {
            return self.HandleSingleClick(event, prepared);
        }
        if event.event.pointer_properties.button != Button::kLeft {
            return false;
        }
        if self.frame.Current().IsRange() {
            self.gesture
                .selection_state
                .set(SelectionState::kExtendedSelection);
            return true;
        }
        if !self.SelectClosestWordFromMouseEvent(event, prepared) || !self.frame.IsHandleVisible() {
            return true;
        }
        self.frame.ShowContextMenu(SelectionContextMenu::Touch);
        true
    }
    pub fn HandleTripleClick(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if !self.frame.IsAvailable() {
            return false;
        }
        if !self.gesture.mouse_down_allows_multi_click.get() {
            return self.HandleSingleClick(event, prepared);
        }
        if event.event.pointer_properties.button != Button::kLeft {
            return false;
        }
        let (Some(node), Some(pseudo)) = (
            self.frame.InnerNode(&event.hit),
            self.frame.InnerPossiblyPseudoNode(&event.hit),
        ) else {
            return false;
        };
        if !self.frame.HasLayoutObject(&node)
            || !self.frame.HasLayoutObject(&pseudo)
            || !self.input_state.mouse_down_may_start_select.get()
        {
            return false;
        }
        let selection = self.frame.PositionOfHit(&event.hit, false).map_or_else(
            || self.frame.Empty(),
            |position| {
                self.frame.ExpandWithGranularity(
                    &self.frame.Collapse(&position),
                    TextGranularity::kParagraph,
                )
            },
        );
        let should_show_handle = event.event.FromTouch() && selection.IsRange();
        let adjusted =
            self.engines
                .ranges
                .Expand(self.frame, &node, selection, Expansion::Paragraph);
        if !self.UpdateSelectionForMouseDownDispatchingSelectStart(
            Some(&node),
            &adjusted,
            SetSelectionOptions {
                granularity: TextGranularity::kParagraph,
                should_show_handle,
                ..Default::default()
            },
            prepared,
        ) {
            return false;
        }
        if self.frame.IsHandleVisible() {
            self.frame.ShowContextMenu(SelectionContextMenu::Touch);
        }
        true
    }
    // Source: selection_controller.cc:1142-1181.
    pub fn HandleMousePressEvent(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        let node = self.frame.InnerNode(&event.hit);
        let selection_over_link = event.event.GetModifiers() & WebInputEvent::kAltKey != 0
            && self.frame.IsOverLink(&event.hit);
        let may_select = (self.CanMouseDownStartSelect(node.as_ref()) || selection_over_link)
            && !self.frame.IsOverScrollbar(&event.hit);
        self.input_state.mouse_down_may_start_select.set(may_select);
        if may_select
            && self
                .frame
                .InnerPossiblyPseudoNode(&event.hit)
                .is_some_and(|pseudo| {
                    self.frame.IsPseudoElement(&pseudo) && self.frame.HasActivationBehavior(&pseudo)
                })
        {
            self.input_state.mouse_down_may_start_select.set(false);
        }
        self.gesture.mouse_down_was_single_click_on_caret.set(false);
        self.input_state.ResetSingleClickInSelection();
        self.gesture.mouse_down_allows_multi_click.set(
            !event.event.FromTouch()
                || (self.frame.IsAvailable() && self.frame.CurrentStartIsEditable()),
        );
        if event.event.click_count >= 3 {
            return self.HandleTripleClick(event, prepared);
        }
        if event.event.click_count == 2 {
            return self.HandleDoubleClick(event, prepared);
        }
        self.HandleSingleClick(event, prepared)
    }
    // Source: selection_controller.cc:1183-1220.
    pub fn HandleMouseDraggedEvent(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        mouse_down: (f64, f64),
        prepared: &dyn PreparedSelectionGeometry,
    ) -> WebInputEventResult {
        if !self.frame.IsAvailable() {
            return WebInputEventResult::kNotHandled;
        }
        if self.gesture.selection_state.get() != SelectionState::kExtendedSelection {
            let hit = self.frame.HitTestAtContentsPoint(mouse_down, false);
            self.UpdateSelectionForMouseDrag(&hit, prepared);
        }
        self.UpdateSelectionForMouseDrag(&event.hit, prepared)
    }
    // Source: selection_controller.cc:1203-1220. The native frame/view owner
    // supplies its resident hit-test query without materializing another tree.
    pub fn UpdateSelectionForMouseDragInRootFrame(
        &self,
        root_position: (f64, f64),
        has_content_layout: bool,
        prepared: &dyn PreparedSelectionGeometry,
    ) {
        if !self.frame.HasView() || !has_content_layout {
            return;
        }
        let point = self.frame.ConvertRootPointToContents(root_position);
        let hit = self.frame.HitTestAtContentsPoint(point, true);
        self.UpdateSelectionForMouseDrag(&hit, prepared);
    }
    // Source: selection_controller.cc:1222-1319.
    pub fn HandleMouseReleaseEvent(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        drag_start: (f64, f64),
        prepared: &dyn PreparedSelectionGeometry,
    ) -> bool {
        if !self.frame.IsAvailable() {
            return false;
        }
        let mut handled = false;
        self.input_state.mouse_down_may_start_select.set(false);
        let point = event.event.PositionInRootFrame();
        if self
            .input_state
            .mouse_down_was_single_click_in_selection
            .get()
            && self.gesture.selection_state.get() != SelectionState::kExtendedSelection
            && drag_start == (point.x().floor() as f64, point.y().floor() as f64)
            && self.frame.Current().IsRange()
            && event.event.pointer_properties.button != Button::kRight
        {
            prepared.Prepare(SelectionGeometryPreparation::StyleAndLayoutForSelection);
            let selection = self
                .frame
                .InnerNode(&event.hit)
                .filter(|node| self.frame.HasLayoutObject(node) && self.frame.IsEditable(node))
                .and_then(|_| self.frame.PositionOfHit(&event.hit, false))
                .and_then(|position| self.frame.VisiblePosition(&position))
                .map_or_else(
                    || self.frame.Empty(),
                    |position| self.frame.Collapse(&position),
                );
            if self.frame.Current() != self.frame.VisibleSelection(&selection) {
                self.engines.commit.Commit(
                    self.frame,
                    &selection,
                    PointerSelectionCommit::EndTyping,
                );
            }
            handled = true;
        }
        self.frame.NotifyTextControlOfSelectionChange();
        self.frame.SelectFrameElementInParentIfFullySelected();
        if event.event.pointer_properties.button == Button::kMiddle
            && !self.frame.IsOverLink(&event.hit)
        {
            handled = self.HandlePasteGlobalSelection(&event.event) || handled;
        }
        handled
    }
    pub fn HandlePasteGlobalSelection(&self, event: &WebMouseEvent) -> bool {
        if event.GetType() != Type::kMouseUp
            || !self.frame.HasPage()
            || !self.frame.MiddleClickPasteAllowed()
        {
            return false;
        }
        self.frame.IsFocusedOrMainFrame() && self.frame.ExecutePasteGlobalSelection()
    }
    pub fn HandleGestureTwoFingerTap(&self, hit: &H, prepared: &dyn PreparedSelectionGeometry) {
        self.SetCaretAtHitTestResult(hit, prepared);
    }
    /// Source selection_controller.cc:828-880,903-953,1373-1426.
    pub fn UpdateSelectionForContextMenuEvent(
        &self,
        event: SelectionContextMenuEvent,
        hit: &H,
        position: (f64, f64),
        prepared: &dyn PreparedSelectionGeometry,
    ) {
        use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;
        if !self.frame.IsAvailable() {
            return;
        }
        if self.frame.Contains(position)
            || self.frame.IsOverScrollbar(hit)
            || !(self.frame.CurrentStartIsEditable()
                || self
                    .frame
                    .InnerNode(hit)
                    .is_some_and(|node| self.frame.NodeIsText(&node)))
        {
            return;
        }
        struct Reset<'a> {
            cell: &'a Cell<bool>,
            old: bool,
        }
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.cell.set(self.old)
            }
        }
        let _restore = Reset {
            cell: &self.input_state.mouse_down_may_start_select,
            old: self.input_state.mouse_down_may_start_select.replace(true),
        };
        let append = event.click_count == 2 && self.frame.IsSelectTrailingWhitespaceEnabled();
        if event.menu_source != MenuSourceType::kTouchHandle
            && self
                .frame
                .HitTestResultIsMisspelled(hit, self.frame.SpellCheckEnabledByDefault())
        {
            let Some(node) = self.frame.InnerPossiblyPseudoNode(hit) else {
                return;
            };
            if !self.frame.HasLayoutObject(&node) {
                return;
            }
            let position = self
                .frame
                .PositionOfHit(hit, false)
                .and_then(|p| self.frame.VisiblePosition(&p));
            let group = position
                .as_ref()
                .and_then(|p| self.frame.ParentAnchoredPosition(p))
                .and_then(|p| self.frame.SpellCheckMarkerGroupAtPosition(&p));
            let options = SetSelectionOptions {
                granularity: TextGranularity::kWord,
                ..Default::default()
            };
            let Some((start, end)) = group else {
                self.UpdateSelectionForMouseDownDispatchingSelectStart(
                    Some(&node),
                    &self.frame.Empty(),
                    options,
                    prepared,
                );
                return;
            };
            let selection = self.frame.VisibleSelection(&self.frame.Build(&start, &end));
            let adjusted = self.engines.ranges.Expand(
                self.frame,
                &node,
                selection,
                Expansion::Word {
                    append_whitespace: append,
                },
            );
            self.UpdateSelectionForMouseDownDispatchingSelectStart(
                Some(&node),
                &adjusted,
                options,
                prepared,
            );
            return;
        }
        if self.gesture.mouse_down_was_single_click_on_caret.get()
            || !self.frame.ShouldSelectOnContextualMenuClick()
            || self.frame.IsOverAnnotation(hit)
            || matches!(
                event.menu_source,
                MenuSourceType::kLongPress | MenuSourceType::kKeyboard
            )
        {
            return;
        }
        if !self.frame.IsLiveLink(hit) {
            self.SelectClosestWordFromHitTestResult(hit, append, event.from_touch, prepared);
            return;
        }
        let Some(node) = self.frame.InnerNode(hit) else {
            return;
        };
        if !self.frame.HasLayoutObject(&node) {
            return;
        }
        let selection = self
            .frame
            .URLElement(hit)
            .and_then(|url| {
                let position = self
                    .frame
                    .PositionOfHit(hit, false)
                    .and_then(|p| self.frame.VisiblePosition(&p))?;
                self.frame.PositionIsDescendantOf(&position, &url).then(|| {
                    self.frame.Build(
                        &self.frame.FirstPositionInNode(&url),
                        &self.frame.LastPositionInNode(&url),
                    )
                })
            })
            .unwrap_or_else(|| self.frame.Empty());
        self.UpdateSelectionForMouseDownDispatchingSelectStart(
            Some(&node),
            &self
                .engines
                .ranges
                .Expand(self.frame, &node, selection, Expansion::UserSelectAll),
            SetSelectionOptions {
                granularity: TextGranularity::kWord,
                ..Default::default()
            },
            prepared,
        );
    }
    // Source: selection_controller.cc:1428-1453. Collapse the parent selection.
    pub fn PassMousePressEventToSubframe(
        &self,
        event: &MouseEventWithSelectionHit<'_>,
        prepared: &dyn PreparedSelectionGeometry,
    ) {
        prepared.Prepare(SelectionGeometryPreparation::StyleAndLayoutForInput);
        let point = event.event.PositionInRootFrame();
        let contents = self
            .frame
            .ConvertRootPointToContents((point.x().floor() as f64, point.y().floor() as f64));
        if !self.frame.Contains(contents) {
            return;
        }
        let selection = self
            .frame
            .PositionOfHit(event.hit, false)
            .and_then(|position| self.frame.VisiblePosition(&position))
            .map_or_else(
                || self.frame.Empty(),
                |position| self.frame.Collapse(&position),
            );
        self.engines
            .commit
            .Commit(self.frame, &selection, PointerSelectionCommit::EndTyping);
    }
    // Source: selection_controller.cc:1455-1489.
    pub fn InitializeSelectionState(&self) {
        self.gesture
            .selection_state
            .set(SelectionState::kHaveNotStartedSelection);
    }
    // Source: selection_controller.h:79-81.
    pub fn HasExtendedSelection(&self) -> bool {
        self.gesture.selection_state.get() == SelectionState::kExtendedSelection
    }
    pub fn SetMouseDownMayStartSelect(&self, may_start: bool) {
        self.input_state.mouse_down_may_start_select.set(may_start);
    }
    pub fn MouseDownMayStartSelect(&self) -> bool {
        self.input_state.mouse_down_may_start_select.get()
    }
    pub fn MouseDownWasSingleClickInSelection(&self) -> bool {
        self.input_state
            .mouse_down_was_single_click_in_selection
            .get()
    }
}
