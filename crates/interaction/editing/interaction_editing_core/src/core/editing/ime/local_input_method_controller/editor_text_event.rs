//! Editor text input over the frame's editing owners: Editor::HandleTextEvent
//! and Editor::CanEdit for EventHandler::HandleTextInputEvent /
//! DefaultTextInputEventHandler. Source: event_handler.cc:2504-2535;
//! node.cc:3406-3437; editor.cc:114-201,491-559. A child of the frame's
//! InputMethodController so text defaults and composition share the original
//! TypingCommand and EditorState. Text selection and commands borrow the frame for
//! one synchronous call. Only EditorState survives the event.
use super::*;
use crate::core::editing::{
    commands::{
        edit_command::PasswordEchoBehavior, replace_selection_command::ReplaceSelectionOptions,
    },
    editor::{Editor, ReplaceSelectionCommandOptions},
    frame_selection::{RevealExtentOption, SelectionAlignment},
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer,
    dom::events::event::EventRef,
};

#[derive(Clone, Copy, Debug)]
pub enum TextInputError {
    DetachedTarget,
    NotTextEvent,
    Editor(&'static str),
}
impl std::fmt::Display for TextInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for TextInputError {}

impl TextInputError {
    pub fn Message(self) -> &'static str {
        match self {
            Self::DetachedTarget => "Editor text input detached target",
            Self::NotTextEvent => "Editor text input event subclass",
            Self::Editor(error) => error,
        }
    }
}

/// Editor::CanEdit needs only the live selection. Do not construct a
/// composition command or acquire a mutation emitter for this query.
pub fn EditorCanEdit(dispatcher: &dyn EditingEventDispatch) -> bool {
    TextSelection { dispatcher }.CanEdit()
}

/// Editor::HandleTextEvent (editor.cc:158). Prepare only an attached
/// selection and lend the editor for this synchronous command. Nested
/// TextEvents have their own error slots and share the same EditorState.
pub fn WithTextEditor(
    dispatcher: &dyn EditingEventDispatch,
    edit: impl FnOnce(&Editor<'_>) -> Result<bool, TextInputError>,
) -> Result<bool, TextInputError> {
    let Some(frame) = dispatcher.BoundFrameSelection() else {
        return Ok(false);
    };
    if !Rc::ptr_eq(frame.DocumentOwner(), dispatcher.Document()) {
        return Ok(false);
    }
    frame.PrepareEditing();
    let commands = TextCommands {
        error: Default::default(),
        dispatcher,
        commands: EditorSelectionCommands(dispatcher),
    };
    let selection = TextSelection { dispatcher };
    let retained = dispatcher.EditingOwners().ime_typing.editor.clone();
    let editor = Editor::WithState(selection, commands, retained);
    let _events = dispatcher.EditorCommandEventQueueScope();
    let handled = edit(&editor)?;
    editor.commands.error.take().map_or(Ok(handled), Err)
}

fn EmptySelection() -> ImeTypingSelection {
    ImeTypingSelection(DOMSelection {
        anchor: EditingPosition::default(),
        focus: EditingPosition::default(),
        affinity: EditingTextAffinity::Downstream,
    })
}
pub(crate) struct TextSelection<'scope> {
    dispatcher: &'scope dyn EditingEventDispatch,
}
impl TextSelection<'_> {
    fn Control(&self, selection: &ImeTypingSelection) -> Option<u64> {
        let document = self.dispatcher.KeyboardTargets().DocumentOwner();
        let owner = document.borrow();
        crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
            owner.GetDocument(),
            Some(selection.0),
        )
    }
    fn Target(&self, event: &EventRef) -> Option<u64> {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(&event.borrow().BaseEvent().RawTarget()?)
    }
    fn Editable(&self, selection: &ImeTypingSelection, rich: bool) -> bool {
        let document = self.dispatcher.KeyboardTargets().DocumentOwner();
        if let Some(control) = self.Control(selection) {
            return !rich
                && self
                    .dispatcher
                    .EditingOwners()
                    .CaretFor(&document, control)
                    .is_some();
        }
        let owner = document.borrow();
        let facts = dom::persistent_document::DOMEditableFacts(owner.GetDocument());
        selection.0.anchor.node_id.is_some_and(|id| {
            if rich {
                dom_values::editable::IsRichlyEditable(&facts, id, Default::default())
            } else {
                dom_values::editable::IsEditable(&facts, id, Default::default())
            }
        })
    }
    fn Reveal(&self) {
        if !self
            .dispatcher
            .EditingOwners()
            .ime_typing
            .editor
            .PreventRevealSelection()
        {
            self.dispatcher.FrameSelection().RevealSelection(
                SelectionAlignment::EdgeIfNeeded,
                RevealExtentOption::kDoNotRevealExtent,
            );
        }
    }
}
// Editor's FrameSelection reads (editor.cc:114-134,203-214).
impl TextSelection<'_> {
    pub(crate) fn IsNone(&self, value: &ImeTypingSelection) -> bool {
        value.0.anchor.IsNull() || value.0.focus.IsNull()
    }
    pub(crate) fn IsRangeForEditing(&self, value: &ImeTypingSelection) -> bool {
        !self.IsNone(value) && value.0.anchor != value.0.focus
    }
    pub(crate) fn CanEdit(&self) -> bool {
        self.IsContentEditable(&self.Current())
    }
    pub(crate) fn IsContentEditable(&self, value: &ImeTypingSelection) -> bool {
        self.Editable(value, false)
    }
    pub(crate) fn IsRichlyEditable(&self, value: &ImeTypingSelection) -> bool {
        self.Editable(value, true)
    }
    pub(crate) fn Current(&self) -> ImeTypingSelection {
        self.dispatcher
            .FrameSelection()
            .Current()
            .map(ImeTypingSelection)
            .unwrap_or_else(EmptySelection)
    }
    pub(crate) fn EventTargetIsTextControl(&self, event: &EventRef) -> bool {
        self.Target(event).is_some_and(|id| {
            crate::core::editing::editing_owners::IsTextControl(
                &self.dispatcher.KeyboardTargets().DocumentOwner(),
                id,
            )
        })
    }
    pub(crate) fn CurrentSelectionBelongsToEventTarget(
        &self,
        event: &EventRef,
        selection: &ImeTypingSelection,
    ) -> bool {
        self.Target(event) == self.Control(selection)
    }
    pub(crate) fn EventTargetSavedSelection(&self, event: &EventRef) -> ImeTypingSelection {
        let Some(control) = self.Target(event) else {
            return EmptySelection();
        };
        let document = self.dispatcher.KeyboardTargets().DocumentOwner();
        let owner = document.borrow();
        let document = owner.GetDocument();
        let Some(saved) = self.dispatcher.EditingSelectionState().Get(document, control) else {
            return EmptySelection();
        };
        let Some(index) = document.FindNodeById(control) else {
            return EmptySelection();
        };
        let (Some(anchor), Some(focus)) = (
            document.TextControlInnerEditorPosition(index, saved.anchor),
            document.TextControlInnerEditorPosition(index, saved.focus),
        ) else {
            return EmptySelection();
        };
        ImeTypingSelection(DOMSelection {
            anchor: EditingPosition::new(anchor.node_id, anchor.offset),
            focus: EditingPosition::new(focus.node_id, focus.offset),
            affinity: EditingTextAffinity::Downstream,
        })
    }
    pub(crate) fn CreateVisibleSelection(&self, value: &ImeTypingSelection) -> ImeTypingSelection {
        self.dispatcher
            .FrameSelection()
            .CreateVisibleSelection(Some(value.0))
            .map(ImeTypingSelection)
            .unwrap_or_else(EmptySelection)
    }
    pub(crate) fn HasRootEditableElementForSelection(&self, value: &ImeTypingSelection) -> bool {
        let document = self.dispatcher.KeyboardTargets().DocumentOwner();
        let owner = document.borrow();
        value
            .0
            .anchor
            .node_id
            .and_then(|id| {
                dom_values::editable::RootEditableElement(
                    &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                    id,
                    Default::default(),
                )
            })
            .is_some()
    }
    pub(crate) fn RevealFocusedOrMainFrameSelection(&self, _: &ImeTypingSelection) {
        self.Reveal();
    }
    pub(crate) fn RevealSelectionAfterEditingOperation(&self) {
        self.Reveal();
    }
}
pub(crate) struct TextCommands<'scope> {
    error: std::cell::Cell<Option<TextInputError>>,
    dispatcher: &'scope dyn EditingEventDispatch,
    commands: PageCompositionCommands<'scope>,
}
// Editor's command classes (editor.cc:279-559): TypingCommand,
// InsertLineBreak/ParagraphSeparator and ReplaceSelectionCommand.
impl TextCommands<'_> {
    fn Fault(&self, error: TextInputError) {
        if self.error.get().is_none() {
            self.error.set(Some(error));
        }
    }
    pub(crate) fn HandleTextInputEvent(&self, text: &[u16], underlying: Option<&EventRef>) -> bool {
        use interaction_event_dispatch::core::events::text_event::TextEventInputType;
        if self.error.get().is_some() {
            return false;
        }
        self.dispatcher
            .HandleTextInputEvent(text, underlying.cloned(), TextEventInputType::Keyboard)
            .unwrap_or_else(|error| {
                self.Fault(error);
                false
            })
    }
    pub(crate) fn InsertText(
        &self,
        text: &[u16],
        selection: &ImeTypingSelection,
        select: bool,
        echo: PasswordEchoBehavior,
        composing: bool,
        input_type: InputType,
        transfer: Option<&Rc<DataTransfer>>,
    ) -> bool {
        if transfer.is_some() {
            self.Fault(TextInputError::Editor(
                "typing data transfer requires a source TypingCommand transport",
            ));
            return false;
        }
        let source = TextSelection {
            dispatcher: self.dispatcher,
        };
        if let Some(control) = source.Control(selection) {
            let dispatcher = self.dispatcher;
            let dispatch = move |target: u64, data: &[u16]| {
                dispatcher.DispatchInputEvent(
                    target,
                    Some(data),
                    if composing {
                        InputType::kInsertCompositionText
                    } else {
                        input_type
                    },
                    composing,
                    None,
                );
            };
            return self
                .commands
                .selection
                .editor
                .InsertImeText(
                    &self.commands.document,
                    control,
                    text,
                    select,
                    composing,
                    &self.commands.emit,
                    &dispatch,
                )
                .is_some();
        }
        let root = {
            let owner = self.commands.document.borrow();
            selection.0.anchor.node_id.and_then(|id| {
                dom_values::editable::RootEditableElement(
                    &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                    id,
                    Default::default(),
                )
            })
        };
        let Some(root) = root else {
            return false;
        };
        typing::InsertAtSelection(
            &self.commands,
            text,
            selection,
            root,
            select,
            if composing {
                TextCompositionType::kTextCompositionConfirm
            } else {
                TextCompositionType::kTextCompositionNone
            },
            input_type,
            echo,
        )
    }
    pub(crate) fn InsertLineBreak(&self) -> bool {
        typing::InsertNewline(&self.commands, true)
    }
    pub(crate) fn InsertParagraphSeparator(&self) -> bool {
        typing::InsertNewline(&self.commands, false)
    }
    pub(crate) fn CreateFragmentFromText(&self, text: &[u16]) -> Option<crate::core::editing::serializers::selection_markup::RetainedFragment> {
        match self.dispatcher.CreatePasteTextFragment(text) {
            Ok(fragment) => Some(fragment),
            Err(error) => {
                self.Fault(TextInputError::Editor(error));
                None
            }
        }
    }
    pub(crate) fn ReplaceSelection(
        &self,
        fragment: &crate::core::editing::serializers::selection_markup::RetainedFragment,
        options: ReplaceSelectionCommandOptions,
        _: PasswordEchoBehavior,
        input_type: InputType,
        transfer: Option<&Rc<DataTransfer>>,
    ) {
        if !fragment.IsCurrent() {
            self.Fault(TextInputError::Editor("paste fragment document changed"));
            return;
        }
        if let Err(error) = typing::ReplaceFragmentWithOptions(
            &self.commands,
            fragment.root,
            ReplaceSelectionOptions {
                prevent_nesting: options.prevent_nesting,
                sanitize_fragment: options.sanitize_fragment,
                select_replacement: options.select_replacement,
                smart_replace: options.smart_replace,
                match_style: options.match_style,
                ..Default::default()
            },
            input_type,
            transfer.cloned(),
        ) {
            self.Fault(TextInputError::Editor(error));
        }
    }
}
