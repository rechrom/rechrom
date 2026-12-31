//! LocalFrame::GetInputMethodController() over the frame's live owners: the
//! retained InputMethodController (`input_method_controller`) bound per call
//! to the frame's Document, FrameSelection, text-control SelectionState and
//! Editor, with TypingCommand and the structural editing commands it shares
//! with Editor::Command (`typing`). Events leave through the frame's
//! [`EditingEventDispatch`]; the translated controller owns event order and
//! composition replacement.

use crate::core::editing::editing_event_dispatch::{
    EditingEventDispatch, EditorCommandError, WidgetInputHandlingFlag,
};
use crate::core::editing::local_frame_selection::{
    CompositionTextQuery as Query, CompositionTextResult as ResultValue, PageFrameSelection,
};
use crate::core::editing::editing_owners::{
    InteractionDOMMutationEmitter, InteractionDocument, PageEditingOwners, ReadNode, Selection,
    SelectionState,
};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType},
    DOMStaticRange,
};
use dom::{DOMBoundaryPoint, DOMNodeType, DOMRangeHandle, UserInteractionState};
use crate::core::editing::set_selection_options::SetSelectionOptions;
use crate::core::editing::{
    commands::typing_command::TextCompositionType,
    ime::input_method_controller::{
        CompositionEndpoint, CompositionRangeRef,
        InputMethodController, InputMethodControllerState, PlainTextRange, TypingContinuation,
        UndoCompositionSelection,
    },
};
use interaction_event_dispatch::core::{
    dom::events::{
        event::EventTargetRef, event_dispatch_result::DispatchEventResult as NativeResult,
    },
    events::input_event::InputType,
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};
use std::{cell::RefCell, rc::Rc};

/// Editor::HandleTextEvent / Editor::CanEdit for EventHandler's text input
/// (editor.cc:114-201,491-559), sharing TypingCommand with composition.
pub mod editor_text_event;

mod typing;
pub(crate) use typing::Host as TypingHost;
pub(crate) use typing::History as TypingHistory;
pub(crate) use typing::{FragmentPreparation, FrameEditingLifecycle};
pub use typing::{MovingParagraphHost, StructuralCommand};
pub(crate) use typing::ImeTypingSelection;

/// A composition endpoint's DOM node (Blink Node).
pub struct PageCompositionNode {
    _document: InteractionDocument,
    id: u64,
}
impl PageCompositionNode {
    pub(crate) fn NodeId(&self) -> u64 {
        self.id
    }
}

fn Endpoint(document: &InteractionDocument, point: DOMBoundaryPoint) -> CompositionEndpoint {
    CompositionEndpoint {
        node: Rc::new(PageCompositionNode {
            _document: document.clone(),
            id: point.node_id,
        }),
        offset: point.offset,
    }
}

/// Retains the DOM's registered live Range, including its mutation adjustments.
// Source: input_method_controller.h:192-194; input_method_controller.cc:1128-1134.
pub struct PageCompositionRange {
    document: InteractionDocument,
    root: u64,
    range: DOMRangeHandle,
    frame: Option<Rc<PageFrameSelection>>,
}
impl PageCompositionRange {
    pub(crate) fn RootEditableNodeId(&self) -> Option<u64> {
        self.IsConnected().then_some(self.root)
    }
    pub(crate) fn Collapsed(&self) -> bool {
        self.document
            .borrow()
            .GetDocument()
            .Range(&self.range)
            .is_none_or(|range| range.Collapsed())
    }
    pub(crate) fn IsConnected(&self) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.Range(&self.range).is_some_and(|range| {
            [range.start, range.end].iter().all(|point| {
                document
                    .FindNodeById(point.node_id)
                    .is_some_and(|node| document.IsConnectedToDocument(node))
            })
        })
    }
    pub(crate) fn CollapseAtDocumentStart(&self) {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let point = DOMBoundaryPoint {
            node_id: document.Node(document.Root()).Id(),
            offset: 0,
        };
        let _ = document.SetRange(&self.range, point, point);
    }
    pub(crate) fn Text(&self) -> Vec<u16> {
        self.PlainTextEmittingOriginalText()
    }
    pub(crate) fn PlainTextEmittingOriginalText(&self) -> Vec<u16> {
        if !crate::core::editing::editing_owners::IsTextControl(&self.document, self.root) {
            let range = self.document.borrow().GetDocument().Range(&self.range);
            return range
                .and_then(|range| {
                    self.frame.as_ref()?.CompositionText(Query::Text {
                        range,
                        original: true,
                    })
                })
                .and_then(|value| {
                    if let ResultValue::Text(text) = value {
                        Some(text)
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
        }
        let Some(offsets) = self.PlainTextRange() else {
            return Vec::new();
        };
        ReadNode(&self.document, self.root, |document, _, root| {
            let text = document.TextControlInnerEditorValueUTF16(root);
            text.get(offsets.start as usize..offsets.end as usize)
                .unwrap_or_default()
                .to_vec()
        })
        .unwrap_or_default()
    }
    pub(crate) fn PlainTextRange(&self) -> Option<PlainTextRange> {
        if !crate::core::editing::editing_owners::IsTextControl(&self.document, self.root) {
            let range = self.document.borrow().GetDocument().Range(&self.range)?;
            return match self.frame.as_ref()?.CompositionText(Query::Offsets {
                root: self.root,
                range,
            })? {
                ResultValue::Offsets(range) => Some(range),
                _ => None,
            };
        }
        ReadNode(&self.document, self.root, |document, _, root| {
            let range = document.Range(&self.range)?;
            Some(PlainTextRange {
                start: i32::try_from(document.TextControlInnerEditorOffset(root, range.start)?)
                    .ok()?,
                end: i32::try_from(document.TextControlInnerEditorOffset(root, range.end)?).ok()?,
            })
        })
        .flatten()
    }
    pub(crate) fn DOMEndpoints(&self) -> Option<(CompositionEndpoint, CompositionEndpoint)> {
        let range = self.document.borrow().GetDocument().Range(&self.range)?;
        Some((
            Endpoint(&self.document, range.start),
            Endpoint(&self.document, range.end),
        ))
    }
    pub(crate) fn SetStart(&self, endpoint: &CompositionEndpoint) {
        let _ = self.document.borrow().GetDocument().SetRangeStart(
            &self.range,
            DOMBoundaryPoint {
                node_id: endpoint.node.NodeId(),
                offset: endpoint.offset,
            },
        );
    }
    pub(crate) fn SetEnd(&self, endpoint: &CompositionEndpoint) {
        let _ = self.document.borrow().GetDocument().SetRangeEnd(
            &self.range,
            DOMBoundaryPoint {
                node_id: endpoint.node.NodeId(),
                offset: endpoint.offset,
            },
        );
    }
}

/// InputMethodController's FrameSelection reads and writes.
pub struct PageCompositionSelection {
    document: InteractionDocument,
    selections: Rc<SelectionState>,
    interaction: Rc<RefCell<UserInteractionState>>,
    editor: Rc<PageEditingOwners>,
    frame: Option<Rc<PageFrameSelection>>,
    input_frame: Option<Rc<dyn WidgetInputHandlingFlag>>,
}
impl PageCompositionSelection {
    fn Root(&self) -> Option<u64> {
        if let Some(root) = self.selections.ActiveControl() {
            return (self.interaction.borrow().focused_element.map(dom::Element::Id) == Some(root)).then_some(root);
        }
        let frame = self.frame.as_ref()?;
        let control = {
            let owner = self.document.borrow();
            crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                owner.GetDocument(),
                frame.Current(),
            )
        };
        if let Some(control) = control {
            return (self.interaction.borrow().focused_element.map(dom::Element::Id) == Some(control)).then_some(control);
        }
        frame.VisibleSelectionRootEditableElement()
    }
    fn Current(&self) -> Option<Selection> {
        let root = self.Root()?;
        if crate::core::editing::editing_owners::IsTextControl(&self.document, root) {
            return self.selections.Get(self.document.borrow().GetDocument(), root);
        }
        let range = self.CurrentDOMRange()?;
        let ResultValue::Offsets(offsets) = self
            .frame
            .as_ref()?
            .CompositionText(Query::Offsets { root, range })?
        else {
            return None;
        };
        let selection = self.selections.DOMSelection()?;
        let ResultValue::AnchorFirst(forward) = self
            .frame
            .as_ref()?
            .CompositionText(Query::AnchorFirst(selection))?
        else {
            return None;
        };
        Some(Selection {
            anchor: if forward { offsets.start } else { offsets.end } as usize,
            focus: if forward { offsets.end } else { offsets.start } as usize,
        })
    }
    fn CurrentDOMRange(&self) -> Option<DOMStaticRange> {
        match self
            .frame
            .as_ref()?
            .CompositionText(Query::SelectionRange(self.selections.DOMSelection()?))?
        {
            ResultValue::Range(range) => Some(range),
            _ => None,
        }
    }
    fn SetDOMRange(&self, range: DOMStaticRange, forward: bool, show_handle: bool) -> bool {
        let Some(frame) = &self.frame else {
            return false;
        };
        let start = EditingPosition::new(range.start.node_id, range.start.offset);
        let end = EditingPosition::new(range.end.node_id, range.end.offset);
        frame.SetSelection(
            Some(DOMSelection {
                anchor: if forward { start } else { end },
                focus: if forward { end } else { start },
                affinity: EditingTextAffinity::Downstream,
            }),
            SetSelectionOptions {
                should_show_handle: show_handle,
                do_not_set_focus: true,
                ..Default::default()
            },
        );
        true
    }
}
// Source: input_method_controller.cc:563-598,1358-1368,1377-1415.
impl PageCompositionSelection {
    pub(crate) fn IsNone(&self) -> bool {
        self.Current().is_none()
    }
    pub(crate) fn IsRange(&self) -> bool {
        self.Current()
            .is_some_and(|selection| !selection.Collapsed())
    }
    pub(crate) fn IsAnchorFirst(&self) -> bool {
        self.Current()
            .is_none_or(|selection| selection.anchor <= selection.focus)
    }
    pub(crate) fn IsHandleVisible(&self) -> bool {
        self.selections.SelectionHandlesVisible()
    }
    pub(crate) fn SelectedText(&self) -> Vec<u16> {
        if self.selections.ActiveControl().is_none() {
            return self
                .CurrentDOMRange()
                .and_then(|range| {
                    self.frame.as_ref()?.CompositionText(Query::Text {
                        range,
                        original: false,
                    })
                })
                .and_then(|value| {
                    if let ResultValue::Text(text) = value {
                        Some(text)
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
        }
        let (Some(root), Some(selection)) = (self.Root(), self.Current()) else {
            return Vec::new();
        };
        ReadNode(&self.document, root, |document, _, root| {
            let text = document.TextControlInnerEditorValueUTF16(root);
            text.get(selection.Start()..selection.End())
                .unwrap_or_default()
                .to_vec()
        })
        .unwrap_or_default()
    }
    pub(crate) fn GetSelectionOffsets(&self) -> Option<PlainTextRange> {
        let selection = self.Current()?;
        Some(PlainTextRange {
            start: i32::try_from(selection.Start()).ok()?,
            end: i32::try_from(selection.End()).ok()?,
        })
    }
    pub(crate) fn CanEdit(&self) -> bool {
        self.Root().is_some_and(|root| {
            if crate::core::editing::editing_owners::IsTextControl(&self.document, root) {
                self.editor.CaretFor(&self.document, root).is_some()
            } else {
                self.selections
                    .DOMSelection()
                    .and_then(|selection| selection.anchor.node_id)
                    .is_some_and(|node| {
                        let owner = self.document.borrow();
                        dom_values::editable::IsEditable(
                            &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                            node,
                            Default::default(),
                        )
                    })
            }
        })
    }
    pub fn RootEditableNodeId(&self) -> Option<u64> {
        self.Root()
    }
    pub(crate) fn RootEditableTextLength(&self) -> Option<i32> {
        if self.selections.ActiveControl().is_none() {
            return match self
                .frame
                .as_ref()?
                .CompositionText(Query::Length { root: self.Root()? })?
            {
                ResultValue::Length(length) => length.try_into().ok(),
                _ => None,
            };
        }
        ReadNode(&self.document, self.Root()?, |document, _, root| {
            i32::try_from(document.ControlValueUTF16(root).len()).ok()
        })
        .flatten()
    }
    pub(crate) fn RestoreSelection(&self, range: PlainTextRange, forward: bool, show_handle: bool) -> bool {
        let Some(root) = self.Root() else {
            return false;
        };
        let Some(length) = self.RootEditableTextLength() else {
            return false;
        };
        if range.start < 0 || range.end < range.start || range.end > length {
            return false;
        }
        if self.selections.ActiveControl().is_none() {
            let Some(ResultValue::Range(range)) = self.frame.as_ref().and_then(|frame| {
                frame.CompositionText(Query::Range {
                    root,
                    offsets: range,
                })
            }) else {
                return false;
            };
            return self.SetDOMRange(range, forward, show_handle);
        }
        let (start, end) = (range.start as usize, range.end as usize);
        self.selections.Set(
            self.document.borrow().GetDocument(),
            root,
            Selection {
                anchor: if forward { start } else { end },
                focus: if forward { end } else { start },
            },
        );
        self.selections.SetSelectionHandlesVisible(show_handle);
        true
    }
    pub(crate) fn SetSelectionOffsets(&self, range: PlainTextRange, continuation: TypingContinuation) -> bool {
        let changed = self.RestoreSelection(range, true, self.IsHandleVisible());
        if changed && continuation == TypingContinuation::kEnd {
            self.editor.ime_typing.typing.CloseTyping();
        }
        changed
    }
    pub(crate) fn SelectComposition(&self, range: &CompositionRangeRef) {
        if self.selections.ActiveControl().is_none() {
            if let Some((start, end)) = range.DOMEndpoints() {
                self.SetDOMRange(
                    DOMStaticRange {
                        start: DOMBoundaryPoint {
                            node_id: start.node.NodeId(),
                            offset: start.offset,
                        },
                        end: DOMBoundaryPoint {
                            node_id: end.node.NodeId(),
                            offset: end.offset,
                        },
                    },
                    true,
                    self.IsHandleVisible(),
                );
            }
            return;
        }
        if let Some(offsets) = range.PlainTextRange() {
            self.SetSelectionOffsets(offsets, TypingContinuation::kContinue);
        }
    }
    pub(crate) fn HandlingInputEvent(&self) -> Option<bool> {
        self.input_frame
            .as_ref()
            .map(|frame| frame.HandlingInputEvent())
    }
    pub(crate) fn SetHandlingInputEvent(&self, handling: bool) {
        // Source input_method_controller.cc:564-598. SelectComposition clears
        // this widget flag only around selection and restores the same owner.
        self.input_frame
            .as_ref()
            .expect("composition widget input owner")
            .SetHandlingInputEvent(handling);
    }
}

/// InputMethodController's RevealSelectionScope token.
pub struct PageRevealSelectionScope;

/// InputMethodController's composition and beforeinput event dispatch.
pub struct PageCompositionEvents<'scope> {
    dispatcher: &'scope dyn EditingEventDispatch,
    interaction: Rc<RefCell<UserInteractionState>>,
}
// Source: input_method_controller.cc:385-426,436-504.
impl PageCompositionEvents<'_> {
    pub(crate) fn FocusedElement(&self) -> Option<EventTargetRef> {
        self.dispatcher
            .KeyboardTargets()
            .LiveTarget(self.interaction.borrow().focused_element?.AsNode())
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
    ) -> interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'_> {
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

/// InputMethodController's Editor / TypingCommand / marker leaves.
pub struct PageCompositionCommands<'scope> {
    document: InteractionDocument,
    dispatcher: &'scope dyn EditingEventDispatch,
    selection: Rc<PageCompositionSelection>,
    emit: InteractionDOMMutationEmitter,
    ending: RefCell<Option<(DOMBoundaryPoint, DOMBoundaryPoint)>>,
}
impl PageCompositionCommands<'_> {
    fn MarkerOwner(&self) -> crate::core::editing::local_frame_selection::CompositionMarkerOwner {
        let identity = self.document.borrow().GetDocument().RootHandle().Identity();
        self.selection.editor.ime_typing.MarkerOwner(identity)
    }
    fn ApplyMarkerUpdate(&self, update: crate::core::editing::local_frame_selection::CompositionMarkerUpdate) {
        let frame = self
            .selection
            .frame
            .as_ref()
            .expect("IME markers require the canonical FrameSelection geometry");
        let Some(ResultValue::Markers {
            ranges,
            invalidated,
        }) = frame.CompositionText(Query::Markers(update))
        else {
            panic!("IME marker update requires prepared resident geometry");
        };
        self.selection
            .selections
            .SetDocumentCompositionMarkers(ranges);
        for node in invalidated {
            frame.InvalidateCompositionMarkerPaint(node);
        }
    }
    fn Insert(&self, text: &[u16], select: bool, composition: TextCompositionType) {
        self.InsertWithInputType(text, select, composition, InputType::kNone);
    }
    fn InsertWithInputType(
        &self,
        text: &[u16],
        select: bool,
        composition: TextCompositionType,
        input_type: InputType,
    ) {
        let Some(root) = self.selection.Root().filter(|_| self.selection.CanEdit()) else {
            return;
        };
        // Source: typing_command.cc:446-448. A caret plus empty insertion is
        // already complete; it must not publish a second input after deletion.
        if text.is_empty() && !self.selection.IsRange() {
            return;
        }
        if !crate::core::editing::editing_owners::IsTextControl(&self.document, root) {
            if input_type == InputType::kNone {
                typing::Insert(self, text, select, composition);
            } else {
                typing::InsertWithInputType(self, text, select, composition, input_type);
            }
            return;
        }
        let composing = composition != TextCompositionType::kTextCompositionNone;
        let dispatcher = self.dispatcher;
        let dispatch = move |target: u64, data: &[u16]| {
            dispatcher.DispatchInputEvent(
                target,
                Some(data),
                if composing {
                    InputType::kInsertCompositionText
                } else if input_type != InputType::kNone {
                    input_type
                } else {
                    InputType::kInsertText
                },
                composing,
                None,
            );
        };
        let old = self.selection.frame.as_ref().and_then(|frame| frame.Current());
        *self.ending.borrow_mut() = self.selection.editor.InsertImeText(
            &self.document,
            root,
            text,
            select,
            composing,
            &self.emit,
            &dispatch,
        );
        // SelectionEditor::DidFinishTextChange (selection_editor.cc:229-247):
        // the insertion moved the control's endpoints inside its inner editor
        // text, which schedules selectionchange at the text control.
        if let Some(frame) = self.selection.frame.as_ref() {
            frame.DidPublishTextControlSelection(old);
        }
    }
}
// Source: input_method_controller.cc:476-499,1103-1157,1358-1375.
impl PageCompositionCommands<'_> {
    pub(crate) fn IsAvailable(&self) -> bool {
        self.selection.Root().is_some_and(|root| {
            ReadNode(&self.document, root, |document, _, index| {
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
        if self.selection.IsRange() {
            self.Insert(&[], false, TextCompositionType::kTextCompositionUpdate);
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
            && self.selection.selections.ActiveControl().is_some()
        {
            let focused = self.dispatcher.KeyboardState().borrow().focused_element;
            let Some(target) =
                focused.and_then(|focused| self.dispatcher.KeyboardTargets().LiveTarget(focused.AsNode()))
            else {
                return;
            };
            if self.dispatcher.DispatchIncrementalTextEvent(&target, text)
                != NativeResult::kNotCanceled
            {
                return;
            }
        }
        self.Insert(text, select_inserted, composition);
    }
    pub(crate) fn HandleCompositionTextInput(&self, text: &[u16]) {
        // Source: input_method_controller.cc:494-499: frame.GetEventHandler().
        // HandleTextInputEvent(text, nullptr, kTextEventInputComposition)
        // (event_handler.cc:2504-2530); the TextEvent's default
        // (Editor::HandleTextEvent -> InsertTextWithoutSendingTextEvent)
        // inserts.
        let focused = self.dispatcher.KeyboardState().borrow().focused_element;
        let Some(target) = self
            .dispatcher
            .KeyboardTargets()
            .EventTargetNodeForDocument(focused)
        else {
            return;
        };
        self.dispatcher.DispatchTextEvent(&target, text, true);
    }
    pub(crate) fn EditorInsertText(&self, text: &[u16]) {
        // Source: editor.cc:486-489 Editor::InsertText -> EventHandler::
        // HandleTextInputEvent(text, nullptr) (event_handler.cc:2504-2530):
        // the keyboard TextEvent's default (Editor::HandleTextEvent) inserts.
        let focused = self.dispatcher.KeyboardState().borrow().focused_element;
        let Some(target) = self
            .dispatcher
            .KeyboardTargets()
            .EventTargetNodeForDocument(focused)
        else {
            return;
        };
        self.dispatcher.DispatchTextEvent(&target, text, false);
    }
    pub(crate) fn CloseTyping(&self) {
        self.selection.editor.ime_typing.typing.CloseTyping();
    }
    pub(crate) fn UpdateOpenTypingCommandSelection(&self) {
        typing::UpdateSelection(self);
    }
    pub(crate) fn ValidUndoEndingSelection(&self) -> Option<UndoCompositionSelection> {
        let (start, end) = (*self.ending.borrow())?;
        let anchor_is_text = ReadNode(&self.document, start.node_id, |_, node, _| {
            node.Type() == DOMNodeType::kText
        })?;
        Some(UndoCompositionSelection {
            anchor_is_text,
            most_forward_anchor: Endpoint(&self.document, start),
            focus: Endpoint(&self.document, end),
        })
    }
    // input_method_controller.cc:896-904,1132-1136. Blink reuses a document
    // Range but computes plain-text offsets against the current editable.
    // Rebind our root when the next preedit starts in another control.
    pub(crate) fn CompositionRangeForSelection(
        &self,
        existing: Option<CompositionRangeRef>,
    ) -> Option<CompositionRangeRef> {
        let root = self.selection.Root()?;
        let range = if let Some(previous) =
            existing.filter(|range| Rc::ptr_eq(&range.document, &self.document))
        {
            if previous.root == root {
                return Some(previous);
            }
            previous.range.clone()
        } else {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let point = DOMBoundaryPoint {
                node_id: document.Node(document.Root()).Id(),
                offset: 0,
            };
            document.CreateRange(point, point).expect("document range")
        };
        Some(Rc::new(PageCompositionRange {
            document: self.document.clone(),
            root,
            range,
            frame: self.selection.frame.clone(),
        }))
    }
    pub(crate) fn IsTextTooLongAt(&self, range: &CompositionRangeRef) -> bool {
        // Source input_method_controller.cc:600-609. The element retains
        // dirty/user-edit state and its native TooLong predicate in DOM.
        let Some((start, _)) = range.DOMEndpoints() else {
            return false;
        };
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let mut node = document.FindNodeById(start.node.NodeId());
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
    pub(crate) fn RemoveSuggestionMarkerInRangeOnFinish(&self, range: &CompositionRangeRef) {
        // Source input_method_controller.cc:1370-1375. Read the same live Range
        // owner before removing only suggestions marked remove-on-finish.
        if let Some((start, end)) = range.DOMEndpoints() {
            self.ApplyMarkerUpdate(
                crate::core::editing::local_frame_selection::CompositionMarkerUpdate::RemoveSuggestionsOnFinish(
                    self.MarkerOwner(),
                    DOMStaticRange {
                        start: DOMBoundaryPoint {
                            node_id: start.node.NodeId(),
                            offset: start.offset,
                        },
                        end: DOMBoundaryPoint {
                            node_id: end.node.NodeId(),
                            offset: end.offset,
                        },
                    },
                ),
            );
        }
    }
    pub(crate) fn RemoveCompositionMarkers(&self) {
        let control = self
            .selection
            .selections
            .ActiveControl()
            .filter(|root| self.selection.selections.Composition(*root).is_some());
        self.selection.selections.ClearCompositions();
        typing::UpdateMarkers(self, None);
        // Text-control composition ranges live on SelectionState rather than
        // DocumentMarkerController, but their underline is recorded by the
        // generated inner-editor text client. Removal must invalidate that
        // original marker owner just like DocumentMarkerController::Remove.
        if let (Some(frame), Some(control)) = (self.selection.frame.as_ref(), control) {
            frame.InvalidateCompositionMarkerPaint(control);
        }
    }
    pub(crate) fn RemoveAutocorrectSuggestionMarkers(&self) {
        // Source input_method_controller.cc:2051-2060.
        self.ApplyMarkerUpdate(
            crate::core::editing::local_frame_selection::CompositionMarkerUpdate::RemoveAutocorrect(
                self.MarkerOwner(),
            ),
        );
    }
    pub(crate) fn SetCompositionRange(&self, range: &CompositionRangeRef) {
        if let (Some(root), Some(offsets)) = (range.RootEditableNodeId(), range.PlainTextRange()) {
            self.selection.selections.SetComposition(
                root,
                Some(Selection {
                    anchor: offsets.start as usize,
                    focus: offsets.end as usize,
                }),
            );
        }
    }
    pub(crate) fn AddDefaultCompositionMarker(&self, range: &CompositionRangeRef) {
        if let Some(root) = range.RootEditableNodeId() {
            if !crate::core::editing::editing_owners::IsTextControl(&self.document, root) {
                if let Some((start, end)) = range.DOMEndpoints() {
                    typing::UpdateMarkers(
                        self,
                        Some(DOMStaticRange {
                            start: DOMBoundaryPoint {
                                node_id: start.node.NodeId(),
                                offset: start.offset,
                            },
                            end: DOMBoundaryPoint {
                                node_id: end.node.NodeId(),
                                offset: end.offset,
                            },
                        }),
                    );
                }
            }
        }
    }
    pub(crate) fn AddImeTextSpans(&self, spans: &[crate::core::editing::ime::ime_text_span::ImeTextSpan], root: u64, offset: i32) {
        if spans.is_empty() {
            return;
        }
        self.ApplyMarkerUpdate(
            crate::core::editing::local_frame_selection::CompositionMarkerUpdate::AddImeSpans(
                self.MarkerOwner(),
                root,
                offset.try_into().expect("nonnegative IME text span offset"),
                spans.to_vec(),
            ),
        );
    }
    pub(crate) fn InvalidateCompositionAnchor(&self, _range: &CompositionRangeRef) {
        self.document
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
) -> InputMethodController<'scope> {
    let document = dispatcher.Document().clone();
    let interaction = dispatcher.KeyboardState();
    let editor = dispatcher.EditingOwners();
    let selections = dispatcher.EditingSelectionState();
    let frame = Some(dispatcher.FrameSelection().clone());
    let emit = dispatcher.EditorCommandMutationEmitter();
    let selection = Rc::new(PageCompositionSelection {
        document: document.clone(),
        editor,
        selections,
        interaction: interaction.clone(),
        frame,
        input_frame: dispatcher.WidgetInputHandling(),
    });
    InputMethodController::WithState(
        Rc::new(PageCompositionEvents {
            dispatcher,
            interaction,
        }),
        selection.clone(),
        Rc::new(PageCompositionCommands {
            document,
            dispatcher,
            selection,
            emit,
            ending: RefCell::new(None),
        }),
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

/// Editor::InsertTextWithoutSendingTextEvent (editor_command.cc:1085,1114).
/// Resolve the active frame only after the caller's cancelable event.
pub fn InsertTextWithoutSendingTextEvent(
    dispatcher: &dyn EditingEventDispatch,
    text: &[u16],
    select: bool,
    input_type: InputType,
) {
    FrameCommands(dispatcher).InsertWithInputType(
        text, select, TextCompositionType::kTextCompositionNone, input_type,
    );
}

/// EnabledInEditableText at editor_command.cc:1202-1226. Called after the
/// command lifecycle barrier, using the current shared FrameSelection owner.
pub fn CanExecuteEditingCommand(dispatcher: &dyn EditingEventDispatch) -> bool {
    if dispatcher
        .InputMethodState()
        .as_ref()
        .is_some_and(|state| state.GetActiveEditContext().is_some())
    {
        return true;
    }
    dispatcher.FrameSelection().PrepareEditing();
    let selection = PageCompositionSelection {
        document: dispatcher.KeyboardTargets().DocumentOwner(),
        selections: dispatcher.EditingSelectionState(),
        editor: dispatcher.EditingOwners(),
        interaction: dispatcher.KeyboardState(),
        frame: Some(dispatcher.FrameSelection().clone()),
        input_frame: dispatcher.WidgetInputHandling(),
    };
    selection.CanEdit()
        && matches!(
            dispatcher
                .FrameSelection()
                .CompositionText(Query::SelectionFocus {
                    selection: dispatcher.FrameSelection().Current(),
                    focused: dispatcher.KeyboardState().borrow().focused_element.map(dom::Element::Id)
                }),
            Some(ResultValue::SelectionFocus(true))
        )
}

pub fn ExecuteTypingEditorCommand(
    dispatcher: &dyn EditingEventDispatch,
    command: crate::core::editing::commands::editor_command_table::ExecuteFunction,
    value: &str,
    source: crate::core::editing::commands::editor_command_table::EditorCommandSource,
    triggering_event: Option<&interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef>,
) -> Result<bool, EditorCommandError> {
    use interaction_event_dispatch::core::{
        dom::events::event::EventRef, events::text_event::TextEventInputType,
    };
    use crate::core::editing::commands::editor_command_table::{
        EditorCommandSource, ExecuteFunction as F,
    };
    // Source: insert_commands.cc:88-95,160-189,218-225: InsertTab,
    // InsertBacktab, InsertNewline and the key-binding InsertLineBreak are
    // EventHandler::HandleTextInputEvent; the TextEvent's default
    // (Editor::HandleTextEvent) inserts, and the command returns
    // DefaultHandled() || defaultPrevented() (event_handler.cc:2504-2530).
    // A DOM InsertLineBreak runs TypingCommand::InsertLineBreak directly.
    let text_event = match command {
        F::InsertCommands_ExecuteInsertTab | F::InsertCommands_ExecuteInsertBacktab => {
            Some(([9], false))
        }
        F::InsertCommands_ExecuteInsertLineBreak
            if source == EditorCommandSource::kMenuOrKeyBinding =>
        {
            Some(([10], true))
        }
        F::InsertCommands_ExecuteInsertNewline => Some(([10], !dispatcher.FrameSelection().CanEditRichly())),
        _ => None,
    };
    if let Some((data, line_break)) = text_event {
        let kind = if line_break {
            TextEventInputType::LineBreak
        } else {
            TextEventInputType::Keyboard
        };
        return dispatcher
            .HandleTextInputEvent(&data, triggering_event.map(|e| EventRef::FromShared(e.clone())), kind)
            .map_err(|error| EditorCommandError::RequiredPort(error.Message()));
    }
    let _events = dispatcher.EditorCommandEventQueueScope();
    let commands = EditorSelectionCommands(dispatcher);
    Ok(match command {
        F::ExecuteUndo | F::ExecuteRedo => {
            typing::ReplayHistory(&commands, command == F::ExecuteRedo);
            true
        }
        F::InsertCommands_ExecuteInsertText => {
            typing::InsertWithInputType(
                &commands,
                &value.encode_utf16().collect::<Vec<_>>(),
                false,
                TextCompositionType::kTextCompositionNone,
                InputType::kInsertText,
            );
            true
        }
        F::InsertCommands_ExecuteInsertLineBreak => typing::InsertNewline(&commands, true),
        F::InsertCommands_ExecuteInsertParagraph => typing::InsertNewline(&commands, false),
        F::InsertCommands_ExecuteInsertNewlineInQuotedContent => {
            typing::InsertQuotedNewline(&commands)
        }
        _ => false,
    })
}

fn EditorSelectionCommands<'scope>(
    dispatcher: &'scope dyn EditingEventDispatch,
) -> PageCompositionCommands<'scope> {
    SelectionCommands(dispatcher, dispatcher.KeyboardTargets().DocumentOwner())
}

fn SelectionCommands(
    dispatcher: &dyn EditingEventDispatch,
    document: InteractionDocument,
) -> PageCompositionCommands<'_> {
    PageCompositionCommands {
        document: document.clone(),
        dispatcher,
        selection: Rc::new(PageCompositionSelection {
            document,
            selections: dispatcher.EditingSelectionState(),
            interaction: dispatcher.KeyboardState(),
            editor: dispatcher.EditingOwners(),
            frame: Some(dispatcher.FrameSelection().clone()),
            input_frame: dispatcher.WidgetInputHandling(),
        }),
        emit: dispatcher.EditorCommandMutationEmitter(),
        ending: RefCell::new(None),
    }
}
pub fn ReplaceEditorSelectionText(
    dispatcher: &dyn EditingEventDispatch,
    text: &[u16],
    input_type: InputType,
) -> Result<(), &'static str> {
    let fragment = dispatcher.CreatePasteTextFragment(text)?;
    let commands = EditorSelectionCommands(dispatcher);
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::ReplaceFragmentWithOptions(&commands,fragment.root,crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions {prevent_nesting:true,match_style:true,..Default::default()},input_type,None)
}
pub fn DeleteEditorSelection(
    dispatcher: &dyn EditingEventDispatch,
) -> Result<
    (),
    crate::core::editing::commands::paragraph_editing_context::EditingAborted,
> {
    DeleteSelectionToKillRing(dispatcher, DeleteDirection::Backward)
}

/// PerformDelete and DeleteWithDirection share selection deletion. Never
/// extend a caret here, including one collapsed during beforeinput.
pub fn DeleteSelectionToKillRing(
    dispatcher: &dyn EditingEventDispatch,
    direction: DeleteDirection,
) -> Result<(), crate::core::editing::commands::paragraph_editing_context::EditingAborted> {
    let commands = EditorSelectionCommands(dispatcher);
    let Some(frame) = commands.selection.frame.as_ref() else {
        return Ok(());
    };
    if !commands.selection.CanEdit()
        || !frame
            .CreateVisibleSelection(frame.Current())
            .is_some_and(|s| s.anchor != s.focus)
    {
        return Ok(());
    }
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::DeleteRange(&commands, matches!(direction, DeleteDirection::Forward), true)?;
    commands
        .selection
        .editor
        .ime_typing
        .editor
        .SetStartNewKillRingSequence(false);
    Ok(())
}

/// Apply a resolved style to the current selection with the frame's normal
/// editing transaction, undo stack and typing style (style_commands.cc:56-103).
impl dyn EditingEventDispatch + '_ {
    pub fn ApplyStyleEdit(
        &self,
        edit: crate::core::editing::commands::style_edit::StyleEdit,
        input_type: InputType,
    ) -> Result<bool, &'static str> {
        typing::ExecuteStyle(&EditorSelectionCommands(self), edit, input_type)
    }
}
fn FrameCommands(dispatcher: &dyn EditingEventDispatch) -> PageCompositionCommands<'_> {
    SelectionCommands(dispatcher, dispatcher.Document().clone())
}
pub fn ApplyCommandFragment(
    dispatcher: &dyn EditingEventDispatch,
    fragment: &crate::core::editing::serializers::selection_markup::RetainedFragment,
) -> Result<bool, &'static str> {
    if !fragment.IsCurrent() {
        return Ok(false);
    }
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::ReplaceFragmentWithOptions(&FrameCommands(dispatcher), fragment.root,
        crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions {
            prevent_nesting: true, ..Default::default()
        }, InputType::kNone, None)?;
    Ok(true)
}
pub fn ApplyDragReplacement(
    dispatcher: &dyn EditingEventDispatch,
    fragment: &crate::core::editing::serializers::selection_markup::RetainedFragment,
    smart: bool,
    plain: bool,
    transfer: Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>,
) -> Result<(), &'static str> {
    if !fragment.IsCurrent() {
        return Ok(());
    }
    typing::ReplaceFragmentWithOptions(&FrameCommands(dispatcher),fragment.root,
        crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions {
            select_replacement:true,prevent_nesting:true,smart_replace:smart,match_style:plain,..Default::default()
        },InputType::kInsertFromDrop,Some(transfer))
}
// ClipboardCommands::ExecuteCut and DragController share the deletion
// algorithm. Each caller supplies the input type for its own default action.
impl dyn EditingEventDispatch + '_ {
    pub fn DeleteSelectionWithInputType(
        &self,
        smart: bool,
        input_type: InputType,
    ) -> Result<(), &'static str> {
        typing::DeleteSelectionWithInputType(&FrameCommands(self), smart, input_type)
    }
}
pub fn ApplyParagraphEdit(
    dispatcher: &dyn EditingEventDispatch,
    edit: &dyn crate::core::editing::commands::paragraph_editing_context::ParagraphEdit,
    input_type: InputType,
) -> Result<
    bool,
    crate::core::editing::commands::paragraph_editing_context::EditingAborted,
> {
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::ApplyParagraphEdit(&FrameCommands(dispatcher), edit, input_type)
}
pub fn BeginDragCommandGroup(dispatcher: &dyn EditingEventDispatch) {
    let Some(selection) = dispatcher.FrameSelection().Current() else {
        return;
    };
    let selection = typing::ImeTypingSelection(selection);
    let group=crate::core::editing::commands::composite_edit_command::CompositeEditCommand::new(selection.clone(),selection);
    group.SetCommandKind(crate::core::editing::commands::composite_edit_command::CompositeCommandKind::DragAndDrop);
    dispatcher
        .EditingOwners()
        .ime_typing
        .editor
        .SetLastEditCommand(Some(group));
}

#[derive(Clone, Copy)]
pub enum DeleteDirection {
    Backward,
    Forward,
}

/// Enter the retained TypingCommand with the current selection, after
/// beforeinput (editor_command.cc:455-472,509-528,701-715).
pub fn DeleteKeyPressed(
    dispatcher: &dyn EditingEventDispatch,
    direction: DeleteDirection,
    granularity: crate::core::editing::text_granularity::TextGranularity,
    kill_ring: bool,
) -> Result<(), crate::core::editing::commands::paragraph_editing_context::EditingAborted> {
    let commands = FrameCommands(dispatcher);
    if commands.selection.CanEdit() {
        typing::Delete(&commands, granularity, matches!(direction, DeleteDirection::Forward), kill_ring)?;
    }
    Ok(())
}
