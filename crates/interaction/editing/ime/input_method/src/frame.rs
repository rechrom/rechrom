//! Bind InputMethodController to a frame for one listener turn.
//! Composition ranges, markers and events belong to the IME. Selection
//! changes and insertion use the same frame operations as the Editor.
//! Chromium input_method_controller.cc:351-516,563-598,694-717.
use super::{
    controller::{InputMethodController, InputMethodControllerState},
    range::PageCompositionRange,
};
use composition_markers::{
    CompositionMarkerContext, CompositionMarkerUpdate, ICompositionMarkerEngine, ImeTextSpan,
};
use foundation::StableSort;
use interaction_editing_core::core::editing::markers::document_marker_controller::MarkerEffect;
use interaction_editing_core::core::editing::{
    commands::typing_command::TextCompositionType,
    editing_event_dispatch::{EditingEventDispatch, WidgetInputHandlingFlag},
    editing_owners::{IsTextControl, ReadNode, Selection},
    frame_editing::{FrameCommands, FrameEditingCommands, FrameEditingSelection},
};
use interaction_event_dispatch::core::{
    dom::events::{
        event::EventTargetRef, event_dispatch_result::DispatchEventResult as NativeResult,
    },
    events::input_event::InputType,
};
use std::rc::Rc;

/// InputMethodController's RevealSelectionScope token.
pub struct PageRevealSelectionScope;

/// InputMethodController's composition and beforeinput event dispatch.
pub(super) struct PageCompositionEvents<'scope> {
    pub(super) input_frame: Option<Rc<dyn WidgetInputHandlingFlag>>,
    dispatcher: &'scope dyn EditingEventDispatch,
}
// Source: input_method_controller.cc:385-426,436-504.
impl PageCompositionEvents<'_> {
    pub(crate) fn FocusedElement(&self) -> Option<EventTargetRef> {
        self.dispatcher.KeyboardTargets().LiveTarget(
            self.dispatcher
                .KeyboardState()
                .borrow()
                .focused_element?
                .AsNode(),
        )
    }
    pub(crate) fn DispatchComposition(
        &self,
        target: &EventTargetRef,
        kind: &'static str,
        text: &[u16],
        scoped: bool,
    ) {
        self.dispatcher
            .DispatchCompositionEvent(target, kind, text, scoped);
    }
    pub(crate) fn DispatchBeforeInput(
        &self,
        target: &EventTargetRef,
        input_type: InputType,
        text: &[u16],
        composing: bool,
    ) -> NativeResult {
        self.dispatcher
            .DispatchBeforeInputEvent(target, input_type, text, composing)
    }
    pub(crate) fn EventQueueScope(
        &self,
    ) -> interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'_>
    {
        self.dispatcher.CompositionEventQueueScope()
    }
    pub(crate) fn EventsAreScoped(&self) -> bool {
        self.dispatcher.CompositionEventsAreScoped()
    }
    pub(crate) fn RevealSelectionScope(&self) -> PageRevealSelectionScope {
        // The text-control adapter has no implicit reveal operation to suppress.
        PageRevealSelectionScope
    }
}

/// One editing transaction, paired with the marker policy installed for this page.
pub(super) struct FrameComposition<'scope> {
    pub(super) edit: FrameEditingCommands<'scope>,
    markers: &'scope dyn ICompositionMarkerEngine,
}
impl FrameComposition<'_> {
    pub(super) fn Selection(&self) -> &FrameEditingSelection {
        self.edit.Selection()
    }

    // input_method_controller.cc:810-887,1370-1375. A synchronous lifecycle
    // update may replace the document. Never publish into the replacement.
    fn ApplyMarkerUpdate(&self, update: CompositionMarkerUpdate<'_>) {
        let selection = self.Selection();
        let Some(frame) = selection.Frame() else {
            return;
        };
        let document = selection.Document();
        let identity = document.borrow().GetDocument().RootHandle().Identity();
        let owner = selection.Editor().ime_typing.MarkerOwner(identity);
        let markers = owner.SourceController();
        let effects = frame
            .SelectionView()
            .WithEditingPositions(document, |positions| {
                self.markers
                    .Update(&CompositionMarkerContext { positions, markers }, update)
            });
        let Some(effects) = effects else { return };
        // End the layout read before invalidating any display-item client.
        let mut invalidated: Vec<_> = effects
            .into_iter()
            .filter_map(|effect| match effect {
                MarkerEffect::InvalidatePaint(node) => Some(node),
                _ => None,
            })
            .collect();
        invalidated.stable_sort();
        invalidated.dedup();
        selection
            .Selections()
            .SetDocumentCompositionMarkers(markers.CompositionMarkersForPaint());
        for node in invalidated {
            frame.InvalidateCompositionMarkerPaint(node);
        }
    }
}
// Source: input_method_controller.cc:476-499,1103-1157,1358-1375.
impl FrameComposition<'_> {
    pub(crate) fn IsAvailable(&self) -> bool {
        self.Selection().RootEditableNodeId().is_some_and(|root| {
            ReadNode(self.Selection().Document(), root, |document, _, index| {
                document.IsConnectedToDocument(index)
            })
            .unwrap_or(false)
        })
    }
    pub(crate) fn HasDocument(&self) -> bool {
        true
    }
    pub(crate) fn NeedsIncrementalInsertion(&self, _text: &[u16]) -> bool {
        // Rechrom's control editor does not install an incremental insertion owner.
        false
    }
    pub(crate) fn DeleteSelection(&self) {
        if self.Selection().IsRange() {
            self.edit
                .Insert(&[], false, TextCompositionType::kTextCompositionUpdate);
        }
    }
    pub(crate) fn InsertCompositionText(
        &self,
        text: &[u16],
        select_inserted: bool,
        composition: TextCompositionType,
        _incremental: bool,
    ) {
        // Source: typing_command.cc:433-444 TypingCommand::InsertText: a
        // confirmed composition dispatches DispatchTextInputEvent's
        // IncrementalInsertion TextEvent at the focused element
        // (typing_command.cc:100-118), whose default Editor::HandleTextEvent
        // leaves to this TypingCommand. The rich-text TypingCommand
        // (`typing::Insert`) dispatches its own.
        if composition == TextCompositionType::kTextCompositionConfirm
            && self.Selection().Selections().ActiveControl().is_some()
        {
            let focused = self
                .edit
                .Dispatch()
                .KeyboardState()
                .borrow()
                .focused_element;
            let Some(target) = focused.and_then(|focused| {
                self.edit
                    .Dispatch()
                    .KeyboardTargets()
                    .LiveTarget(focused.AsNode())
            }) else {
                return;
            };
            if self
                .edit
                .Dispatch()
                .DispatchIncrementalTextEvent(&target, text)
                != NativeResult::kNotCanceled
            {
                return;
            }
        }
        self.edit.Insert(text, select_inserted, composition);
    }
    pub(crate) fn HandleCompositionTextInput(&self, text: &[u16]) {
        // Source: input_method_controller.cc:494-499: frame.GetEventHandler().
        // HandleTextInputEvent(text, nullptr, kTextEventInputComposition)
        // (event_handler.cc:2504-2530); the TextEvent's default
        // (Editor::HandleTextEvent -> InsertTextWithoutSendingTextEvent)
        // inserts.
        let focused = self
            .edit
            .Dispatch()
            .KeyboardState()
            .borrow()
            .focused_element;
        let Some(target) = self
            .edit
            .Dispatch()
            .KeyboardTargets()
            .EventTargetNodeForDocument(focused)
        else {
            return;
        };
        self.edit.Dispatch().DispatchTextEvent(&target, text, true);
    }
    pub(crate) fn EditorInsertText(&self, text: &[u16]) {
        // Source: editor.cc:486-489 Editor::InsertText -> EventHandler::
        // HandleTextInputEvent(text, nullptr) (event_handler.cc:2504-2530):
        // the keyboard TextEvent's default (Editor::HandleTextEvent) inserts.
        let focused = self
            .edit
            .Dispatch()
            .KeyboardState()
            .borrow()
            .focused_element;
        let Some(target) = self
            .edit
            .Dispatch()
            .KeyboardTargets()
            .EventTargetNodeForDocument(focused)
        else {
            return;
        };
        self.edit.Dispatch().DispatchTextEvent(&target, text, false);
    }
    pub(super) fn IsTextTooLongAt(&self, range: &PageCompositionRange) -> bool {
        // Source input_method_controller.cc:600-609. The element retains
        // dirty/user-edit state and its native TooLong predicate in DOM.
        let Some(range) = range.DOMRange() else {
            return false;
        };
        let owner = self.Selection().Document().borrow();
        let document = owner.GetDocument();
        let mut node = document.FindNodeById(range.start.node_id);
        while let Some(index) = node {
            if document.Node(index).IsHTMLElement("input")
                || document.Node(index).IsHTMLElement("textarea")
            {
                return document.TextControlTooLong(index);
            }
            node = document.ParentOrShadowHostElement(index);
        }
        false
    }
    pub(super) fn RemoveSuggestionMarkerInRangeOnFinish(&self, range: &PageCompositionRange) {
        // input_method_controller.cc:1370-1375.
        if let Some(range) = range.DOMRange() {
            self.ApplyMarkerUpdate(CompositionMarkerUpdate::RemoveSuggestionsOnFinish(range));
        }
    }
    pub(crate) fn RemoveCompositionMarkers(&self) {
        let control = self
            .Selection()
            .Selections()
            .ActiveControl()
            .filter(|root| self.Selection().Selections().Composition(*root).is_some());
        self.Selection().Selections().ClearCompositions();
        self.ApplyMarkerUpdate(CompositionMarkerUpdate::ReplaceComposition(None));
        // Text-control composition ranges live on SelectionState rather than
        // DocumentMarkerController, but their underline is recorded by the
        // generated inner-editor text client. Removal must invalidate that
        // original marker owner just like DocumentMarkerController::Remove.
        if let (Some(frame), Some(control)) = (self.Selection().Frame(), control) {
            frame.InvalidateCompositionMarkerPaint(control);
        }
    }
    pub(crate) fn RemoveAutocorrectSuggestionMarkers(&self) {
        // Source input_method_controller.cc:2051-2060.
        self.ApplyMarkerUpdate(CompositionMarkerUpdate::RemoveAutocorrect);
    }
    // input_method_controller.cc:1130-1192. TextInputInfo and the span
    // policy use the same offsets, including when a control owns the text.
    pub(super) fn PublishComposition(&self, range: &PageCompositionRange, spans: &[ImeTextSpan]) {
        let Some(root) = range.RootEditableNodeId() else {
            return;
        };
        let offsets = range.PlainTextRange();
        if let Some(offsets) = offsets {
            self.Selection().Selections().SetComposition(
                root,
                Some(Selection {
                    anchor: offsets.start as usize,
                    focus: offsets.end as usize,
                }),
            );
        }
        if !spans.is_empty() {
            if let Some(offsets) = offsets {
                self.AddImeTextSpans(spans, root, offsets.start);
            }
        } else if !IsTextControl(self.Selection().Document(), root) {
            if let Some(range) = range.DOMRange() {
                self.ApplyMarkerUpdate(CompositionMarkerUpdate::ReplaceComposition(Some(range)));
            }
        }
    }
    pub(crate) fn AddImeTextSpans(&self, spans: &[ImeTextSpan], root: u64, offset: i32) {
        if spans.is_empty() {
            return;
        }
        self.ApplyMarkerUpdate(CompositionMarkerUpdate::AddImeSpans {
            root,
            offset: offset.try_into().expect("nonnegative IME text span offset"),
            spans,
        });
    }
    pub(super) fn InvalidateCompositionAnchor(&self) {
        self.Selection()
            .Document()
            .borrow_mut()
            .GetDocumentMut()
            .StyleStateMut()
            .impact
            .Merge(dom::style_state::StyleUpdateImpact {
                paint: true,
                ..Default::default()
            });
    }
}

/// Bind the retained controller to this listener turn. Read every owner
/// from the same LocalFrame (input_method_controller.cc:694-717).
pub fn ControllerForFrame<'scope>(
    dispatcher: &'scope dyn EditingEventDispatch,
    retained: Rc<InputMethodControllerState>,
    markers: &'scope dyn ICompositionMarkerEngine,
) -> InputMethodController<'scope> {
    InputMethodController::new(
        PageCompositionEvents {
            dispatcher,
            input_frame: dispatcher.WidgetInputHandling(),
        },
        FrameComposition {
            edit: FrameCommands(dispatcher),
            markers,
        },
        retained,
    )
}

/// Page supplies the lifecycle barrier at each annotated controller source line.
pub struct PageCompositionGeometry<'scope>(pub &'scope dyn Fn(u32));
impl PageCompositionGeometry<'_> {
    pub fn PrepareAt(&self, source_line: u32) {
        (self.0)(source_line);
    }
}
