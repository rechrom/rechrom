// Copyright (C) 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/ime/input_method_controller.h:56-78,89-117,186-230
// Source: third_party/blink/renderer/core/editing/ime/input_method_controller.cc:351-516,563-598,611-717,767-808,892-1203,1280-1292,1358-1375,1377-1440,1483-1490,2051-2068
// Geometry preparation remains at each annotated source synchronization point;
// the embedding synchronizes lifecycle after any preceding listener mutations.

use composition_markers::ImeTextSpan;
use interaction_editing_core::core::editing::{
    commands::typing_command::TextCompositionType, ime::active_edit_context::ActiveEditContext,
    plain_text_range::PlainTextRange,
};
type TextString = Vec<u16>;
use interaction_event_dispatch::core::{
    dom::events::{event::EventTargetRef, event_dispatch_result::DispatchEventResult},
    events::input_event::InputType,
};
use std::{
    cell::{Cell, RefCell},
    ops::Deref,
    rc::Rc,
};

// Source: input_method_controller.h:60-63; .cc:351.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConfirmCompositionBehavior {
    kDoNotKeepSelection,
    kKeepSelection,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TypingContinuation {
    kContinue,
    kEnd,
}

use super::{
    frame::{FrameComposition, PageCompositionEvents, PageCompositionGeometry},
    range::PageCompositionRange,
};

// Source: input_method_controller.h:189-194; .cc:353-383.
pub struct InputMethodController<'scope> {
    state: Rc<InputMethodControllerState>,
    events: PageCompositionEvents<'scope>,
    commands: FrameComposition<'scope>,
}

/// The fields retained by LocalFrame across native IME callbacks. Page builds
/// call-scoped event/command projections around this exact state so listener
/// reentry never has to be stored in the long-lived controller owner.
// Source: input_method_controller.h:189-194; .cc:353-383.
pub struct InputMethodControllerState {
    // Source input_method_controller.h:193; value-initialized null.
    active_edit_context: RefCell<Option<Rc<dyn ActiveEditContext>>>,
    pub has_composition: Cell<bool>,
    composition_range: RefCell<Option<Rc<PageCompositionRange>>>,
}

impl Default for InputMethodControllerState {
    fn default() -> Self {
        Self {
            active_edit_context: RefCell::new(None),
            has_composition: Cell::new(false),
            composition_range: RefCell::new(None),
        }
    }
}
impl InputMethodControllerState {
    /// Only the active EditContext crosses back to keyboard and command dispatch.
    // Source input_method_controller.h:148-154. Retain the same EditContext.
    pub fn SetActiveEditContext(&self, context: Option<Rc<dyn ActiveEditContext>>) {
        *self.active_edit_context.borrow_mut() = context;
    }
    pub fn GetActiveEditContext(&self) -> Option<Rc<dyn ActiveEditContext>> {
        self.active_edit_context.borrow().clone()
    }
}

impl Deref for InputMethodController<'_> {
    type Target = InputMethodControllerState;
    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl<'scope> InputMethodController<'scope> {
    pub(super) fn new(
        events: PageCompositionEvents<'scope>,
        commands: FrameComposition<'scope>,
        state: Rc<InputMethodControllerState>,
    ) -> Self {
        Self {
            state,
            events,
            commands,
        }
    }

    pub fn RootEditableNodeId(&self) -> Option<u64> {
        self.commands.Selection().RootEditableNodeId()
    }

    pub fn IsAvailable(&self) -> bool {
        self.commands.IsAvailable()
    }
    // Source: input_method_controller.cc:368-371.
    pub fn HasComposition(&self) -> bool {
        self.has_composition.get()
            && self
                .composition_range
                .borrow()
                .as_ref()
                .is_some_and(|range| range.IsActive())
    }
    // Source: input_method_controller.cc:385-426.
    pub fn DispatchCompositionUpdateEvent(&self, text: &[u16]) {
        if let Some(target) = self.events.FocusedElement() {
            self.events
                .DispatchComposition(&target, "compositionupdate", text, false);
        }
    }
    pub fn DispatchCompositionEndEvent(&self, text: &[u16]) {
        debug_assert!(self.events.EventsAreScoped());
        if let Some(target) = self.events.FocusedElement() {
            self.events
                .DispatchComposition(&target, "compositionend", text, true);
        }
    }
    pub fn DispatchBeforeInputFromComposition(
        &self,
        target: Option<&EventTargetRef>,
        input_type: InputType,
        data: &[u16],
    ) {
        if let Some(target) = target {
            self.events
                .DispatchBeforeInput(target, input_type, data, true);
        }
    }
    // Source: input_method_controller.cc:436-504.
    pub fn InsertTextDuringCompositionWithEvents(
        &self,
        text: &[u16],
        select_inserted: bool,
        composition: TextCompositionType,
        geometry: &PageCompositionGeometry<'_>,
    ) {
        debug_assert!(self.events.EventsAreScoped());
        debug_assert!(composition != TextCompositionType::kTextCompositionNone);
        if !self.commands.HasDocument() {
            return;
        }
        let Some(target) = self.events.FocusedElement() else {
            return;
        };
        self.DispatchCompositionUpdateEvent(text);
        if !self.IsAvailable() {
            return;
        }
        self.DispatchBeforeInputFromComposition(
            Some(&target),
            InputType::kInsertCompositionText,
            text,
        );
        if !self.IsAvailable() {
            return;
        }
        geometry.PrepareAt(476);
        let incremental = self.commands.NeedsIncrementalInsertion(text);
        match composition {
            TextCompositionType::kTextCompositionUpdate
            | TextCompositionType::kTextCompositionConfirm => {
                if text.is_empty() {
                    self.commands.DeleteSelection();
                }
                geometry.PrepareAt(488);
                self.commands.InsertCompositionText(
                    text,
                    select_inserted,
                    composition,
                    incremental,
                );
            }
            TextCompositionType::kTextCompositionCancel => {
                self.commands.HandleCompositionTextInput(text)
            }
            TextCompositionType::kTextCompositionNone => unreachable!(),
        }
    }
    // Source: input_method_controller.cc:506-516,1370-1375.
    pub fn Clear(&self) {
        if self.HasComposition() {
            let range = self.composition_range.borrow().as_ref().unwrap().clone();
            self.commands.RemoveSuggestionMarkerInRangeOnFinish(&range);
        }
        self.has_composition.set(false);
        let range = self.composition_range.borrow().clone();
        if let Some(range) = range {
            range.CollapseAtDocumentStart();
        }
        self.commands.RemoveCompositionMarkers();
    }
    // Source: input_method_controller.cc:563-598.
    pub fn SelectComposition(&self) {
        if !self.HasComposition() {
            return;
        }
        let range = self.composition_range.borrow().as_ref().unwrap().clone();
        // Preserve the same widget owner across selection callbacks.
        let Some(frame) = &self.events.input_frame else {
            return self.commands.SelectComposition(&range);
        };
        let handling = frame.HandlingInputEvent();
        frame.SetHandlingInputEvent(false);
        self.commands.SelectComposition(&range);
        frame.SetHandlingInputEvent(handling);
    }
    // Source: input_method_controller.cc:611-692.
    pub fn FinishComposingText(
        &self,
        behavior: ConfirmCompositionBehavior,
        geometry: &PageCompositionGeometry<'_>,
    ) -> bool {
        if !self.HasComposition() {
            return false;
        }
        let range = self.composition_range.borrow().as_ref().unwrap().clone();
        let too_long = self.commands.IsTextTooLongAt(&range);
        geometry.PrepareAt(622);
        let composing = self.ComposingText();
        let _scope = self.events.EventQueueScope();
        if behavior == ConfirmCompositionBehavior::kKeepSelection {
            let handles = self.commands.IsHandleVisible();
            let selection = self.commands.SelectionOffsets();
            let _reveal = self.events.RevealSelectionScope();
            if too_long {
                let _ = self.ReplaceComposition(&self.ComposingText(), geometry);
            } else {
                self.Clear();
                self.DispatchCompositionEndEvent(&composing);
            }
            geometry.PrepareAt(651);
            let Some((offsets, forward)) = selection else {
                return false;
            };
            return self.commands.RestoreSelection(offsets, forward, handles);
        }
        let Some(range) = range.PlainTextRange() else {
            return false;
        };
        if too_long {
            if !self.ReplaceComposition(&self.ComposingText(), geometry) {
                return false;
            }
        } else {
            self.Clear();
            self.DispatchCompositionEndEvent(&composing);
        }
        self.MoveCaret(range.end, geometry)
    }
    // Source: input_method_controller.cc:694-717.
    pub fn CommitText(
        &self,
        text: &[u16],
        spans: &[ImeTextSpan],
        relative_caret: i32,
        geometry: &PageCompositionGeometry<'_>,
    ) -> bool {
        let result = if self.HasComposition() {
            self.ReplaceCompositionAndMoveCaret(text, relative_caret, spans, geometry)
        } else {
            self.InsertTextAndMoveCaret(text, relative_caret, spans, geometry)
        };
        // TODO: input_method_controller.cc:708-713 AX HandleCommitText.
        result
    }
    // Source: input_method_controller.cc:767-801.
    pub fn ReplaceComposition(&self, text: &[u16], geometry: &PageCompositionGeometry<'_>) -> bool {
        debug_assert!(self.events.EventsAreScoped());
        if !self.HasComposition() {
            return false;
        }
        self.SelectComposition();
        if self.commands.IsNone() || !self.IsAvailable() {
            return false;
        }
        self.Clear();
        self.InsertTextDuringCompositionWithEvents(
            text,
            false,
            TextCompositionType::kTextCompositionConfirm,
            geometry,
        );
        if !self.IsAvailable() {
            return false;
        }
        self.DispatchCompositionEndEvent(text);
        true
    }
    // Source: input_method_controller.cc:892-922.
    pub fn ReplaceCompositionAndMoveCaret(
        &self,
        text: &[u16],
        relative_caret: i32,
        spans: &[ImeTextSpan],
        geometry: &PageCompositionGeometry<'_>,
    ) -> bool {
        let Some(root) = self.commands.Selection().RootEditableNodeId() else {
            return false;
        };
        debug_assert!(self.HasComposition());
        let current = self.composition_range.borrow().clone();
        let range = current
            .filter(|range| range.RootEditableNodeId() == Some(root))
            .and_then(|range| range.PlainTextRange());
        let Some(range) = range else {
            return false;
        };
        let _scope = self.events.EventQueueScope();
        if !self.ReplaceComposition(text, geometry) {
            return false;
        }
        geometry.PrepareAt(915);
        self.commands.AddImeTextSpans(spans, root, range.start);
        self.MoveCaret(
            ComputeAbsoluteCaretPosition(range.start, text.len() as i32, relative_caret),
            geometry,
        )
    }
    // Source: input_method_controller.cc:924-964.
    pub fn InsertText(&self, text: &[u16]) -> bool {
        if let Some(target) = self.events.FocusedElement() {
            if self
                .events
                .DispatchBeforeInput(&target, InputType::kInsertText, text, false)
                != DispatchEventResult::kNotCanceled
            {
                return false;
            }
        }
        if !self.IsAvailable() {
            return false;
        }
        self.commands.EditorInsertText(text);
        true
    }
    pub fn InsertTextAndMoveCaret(
        &self,
        text: &[u16],
        relative_caret: i32,
        spans: &[ImeTextSpan],
        geometry: &PageCompositionGeometry<'_>,
    ) -> bool {
        let Some((range, _)) = self.commands.SelectionOffsets() else {
            return false;
        };
        let _scope = self.events.EventQueueScope();
        if (!text.is_empty() || range.len() > 0) && !self.InsertText(text) {
            return false;
        }
        geometry.PrepareAt(954);
        if let Some(root) = self.commands.Selection().RootEditableNodeId() {
            self.commands.AddImeTextSpans(spans, root, range.start);
        }
        self.MoveCaret(
            ComputeAbsoluteCaretPosition(range.start, text.len() as i32, relative_caret),
            geometry,
        )
    }
    // Source: input_method_controller.cc:966-1007.
    pub fn CancelComposition(&self, geometry: &PageCompositionGeometry<'_>) {
        if !self.HasComposition() {
            return;
        }
        geometry.PrepareAt(972);
        let _reveal = self.events.RevealSelectionScope();
        if self.commands.IsNone() {
            return;
        }
        self.Clear();
        self.InsertTextDuringCompositionWithEvents(
            &[],
            false,
            TextCompositionType::kTextCompositionCancel,
            geometry,
        );
        if !self.IsAvailable() {
            return;
        }
        self.commands.edit.CloseTyping();
        self.DispatchCompositionEndEvent(&[]);
    }
    pub fn DispatchCompositionStartEvent(&self, text: &[u16]) -> bool {
        let Some(target) = self.events.FocusedElement() else {
            return self.IsAvailable();
        };
        self.events
            .DispatchComposition(&target, "compositionstart", text, false);
        self.IsAvailable()
    }
    // Source: input_method_controller.cc:1009-1192.
    pub fn SetComposition(
        &self,
        text: &[u16],
        spans: &[ImeTextSpan],
        selection_start: i32,
        selection_end: i32,
        geometry: &PageCompositionGeometry<'_>,
    ) {
        let _reveal = self.events.RevealSelectionScope();
        geometry.PrepareAt(1020);
        self.SelectComposition();
        geometry.PrepareAt(1026);
        if self.commands.IsNone() || self.events.FocusedElement().is_none() {
            return;
        }
        let selected =
            self.CreateSelectionRangeForSetComposition(selection_start, selection_end, text.len());
        if text.is_empty() {
            let _scope = self.events.EventQueueScope();
            if self.HasComposition() {
                let _inner_reveal = self.events.RevealSelectionScope();
                if !self.ReplaceComposition(&[], geometry) {
                    return;
                }
            } else if !self.DeleteSelection(geometry) {
                return;
            }
            geometry.PrepareAt(1074);
            if let Some(selected) = selected {
                self.SetEditableSelectionOffsets(selected, TypingContinuation::kEnd);
            }
            return;
        }
        if !self.HasComposition()
            && !self.DispatchCompositionStartEvent(&self.commands.SelectedText())
        {
            return;
        }
        self.Clear();
        let _scope = self.events.EventQueueScope();
        self.InsertTextDuringCompositionWithEvents(
            text,
            true,
            TextCompositionType::kTextCompositionUpdate,
            geometry,
        );
        if !self.IsAvailable() {
            return;
        }
        geometry.PrepareAt(1103);
        let existing = self.composition_range.borrow().clone();
        let Some(range) = self.commands.CompositionRangeForSelection(existing) else {
            return;
        };
        self.has_composition.set(true);
        *self.composition_range.borrow_mut() = Some(range.clone());
        // TODO: input_method_controller.cc:1137-1141 AX HandleSetComposition.
        self.commands.InvalidateCompositionAnchor();
        geometry.PrepareAt(1149);
        if let Some(selected) = selected {
            self.SetEditableSelectionOffsets(selected, TypingContinuation::kContinue);
        }
        self.commands.edit.UpdateOpenTypingCommandSelection();
        if !self.HasComposition() {
            return;
        }
        // The editable range backs TextInputInfo regardless of how the
        // platform styles its preedit (input_method_controller.cc:1130-1192).
        self.commands.PublishComposition(&range, spans);
    }
    // Source: input_method_controller.cc:1194-1203.
    pub fn CreateSelectionRangeForSetComposition(
        &self,
        start: i32,
        end: i32,
        text_length: usize,
    ) -> Option<PlainTextRange> {
        let (offsets, _) = self.commands.SelectionOffsets()?;
        self.CreateRangeForSelection(offsets.start + start, offsets.start + end, text_length)
    }
    // Source: input_method_controller.cc:1280-1292.
    pub fn ComposingText(&self) -> TextString {
        if !self.HasComposition() {
            return Vec::new();
        }
        let range = self.composition_range.borrow().clone();
        range.map_or_else(Vec::new, |range| range.OriginalText())
    }
    // Source: input_method_controller.cc:1358-1368.
    pub fn SetEditableSelectionOffsets(
        &self,
        offsets: PlainTextRange,
        continuation: TypingContinuation,
    ) -> bool {
        self.commands.Selection().CanEdit()
            && self.commands.SetSelectionOffsets(offsets, continuation)
    }
    // Source: input_method_controller.cc:1377-1415.
    pub fn CreateRangeForSelection(
        &self,
        mut start: i32,
        mut end: i32,
        text_length: usize,
    ) -> Option<PlainTextRange> {
        start = start.max(0);
        end = end.max(start);
        let mut boundary = self.commands.RootEditableTextLength()?;
        if self.HasComposition() {
            let range = self.composition_range.borrow().clone()?;
            boundary = boundary.checked_sub(range.OriginalTextLength()?)?;
        }
        boundary = boundary.checked_add(i32::try_from(text_length).ok()?)?;
        Some(PlainTextRange {
            start: start.min(boundary),
            end: end.min(boundary),
        })
    }
    // Source: input_method_controller.cc:1417-1440.
    pub fn DeleteSelection(&self, geometry: &PageCompositionGeometry<'_>) -> bool {
        if !self.commands.Selection().IsRange() {
            return true;
        }
        if let Some(target) = self.events.FocusedElement() {
            self.events
                .DispatchBeforeInput(&target, InputType::kDeleteContentBackward, &[], false);
            if !self.IsAvailable() {
                return false;
            }
        }
        geometry.PrepareAt(1435);
        self.commands.DeleteSelection();
        self.IsAvailable()
    }
    // Source: input_method_controller.cc:1483-1490.
    pub fn MoveCaret(&self, position: i32, geometry: &PageCompositionGeometry<'_>) -> bool {
        geometry.PrepareAt(1484);
        let Some(range) = self.CreateRangeForSelection(position, position, 0) else {
            return false;
        };
        self.SetEditableSelectionOffsets(range, TypingContinuation::kEnd)
    }
    // Source: input_method_controller.cc:2051-2060. Rc/Drop handles 2062-2068.
    pub fn WillChangeFocus(&self, geometry: &PageCompositionGeometry<'_>) {
        self.FinishComposingText(ConfirmCompositionBehavior::kKeepSelection, geometry);
        if !self.IsAvailable() {
            return;
        }
        self.commands.RemoveAutocorrectSuggestionMarkers();
    }
}
// Source: input_method_controller.cc:803-808.
pub fn ComputeAbsoluteCaretPosition(start: i32, length: i32, relative: i32) -> i32 {
    start + length + relative
}
