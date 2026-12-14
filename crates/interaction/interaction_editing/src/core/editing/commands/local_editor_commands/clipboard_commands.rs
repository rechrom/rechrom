//! ClipboardCommands' menu/keybinding ports borrow live selection and dispatch
//! owners. Native clipboard bytes cross the host boundary only as values.
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use interaction_event_dispatch::core::dom::events::event::{EventInterface, EventRef, EventTargetRef};
use std::{cell::RefCell, rc::Rc};
use crate::core::editing::local_frame_selection::{CompositionTextQuery as Q, CompositionTextResult as V};
use crate::core::editing::commands::{
    clipboard_commands::{
        self as commands, ClipboardHtml, PrimaryClipboardSnapshot,
    },
    editor_command_table::{EditorCommandSource as Source, EnabledFunction, ExecuteFunction as F},
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::{DataTransfer, DataTransferAccessPolicy},
    events::{
        clipboard_event::ClipboardEvent,
        input_event::{EventIsComposing, InputEvent, InputType},
    },
};

pub fn Execute(
    dispatcher: &dyn EditingEventDispatch,
    command: F,
) -> Option<Result<bool, &'static str>> {
    ExecuteFromSource(dispatcher, command, Source::kMenuOrKeyBinding)
}
pub fn CanReadClipboard(dispatcher: &dyn EditingEventDispatch, source: Source) -> bool {
    commands::CanReadClipboard(dispatcher.FrameSelection().ClipboardAccessPolicy(), source)
}
pub fn CanWriteClipboard(dispatcher: &dyn EditingEventDispatch, source: Source) -> bool {
    let policy = dispatcher.FrameSelection().ClipboardAccessPolicy();
    if commands::CanWriteClipboard(policy, source, false) {
        return true;
    }
    // Source clipboard_commands.cc:135-148. KeyboardEventManager activates the
    // frame before dispatch; listeners can also consume that activation. Read
    // its live state here rather than retaining a pre-dispatch permission bit.
    let active = dispatcher.HasTransientUserActivation();
    commands::CanWriteClipboard(policy, source, active)
}
pub fn IsEnabled(
    dispatcher: &dyn EditingEventDispatch,
    function: EnabledFunction,
    source: Source,
) -> Result<bool, &'static str> {
    let owner = ClipboardCommandsOwner::New(dispatcher, source);
    use EnabledFunction::*;
    match function {
        ClipboardCommands_EnabledCopy | ClipboardCommands_EnabledCut => {
            if !CanWriteClipboard(dispatcher, source) {
                return Ok(false);
            }
            let cut = function == ClipboardCommands_EnabledCut;
            if cut && source == Source::kMenuOrKeyBinding && !owner.Focus() {
                return Ok(false);
            }
            Ok(
                !owner.DispatchWritableEvent(if cut { "beforecut" } else { "beforecopy" })?
                    || if cut {
                        owner.CanCut()
                    } else {
                        owner.CanCopy()
                    },
            )
        }
        ClipboardCommands_EnabledPaste => Ok(CanReadClipboard(dispatcher, source)
            && (source == Source::kDom || owner.Focus())
            && owner.CanPaste()),
        _ => Ok(false),
    }
}
pub fn ExecuteFromSource(
    dispatcher: &dyn EditingEventDispatch,
    command: F,
    source: Source,
) -> Option<Result<bool, &'static str>> {
    if !matches!(
        command,
        F::ClipboardCommands_ExecuteCopy
            | F::ClipboardCommands_ExecuteCut
            | F::ClipboardCommands_ExecutePaste
            | F::ClipboardCommands_ExecutePasteAndMatchStyle
            | F::ClipboardCommands_ExecutePasteGlobalSelection
    ) {
        return None;
    }
    let owner = ClipboardCommandsOwner::New(dispatcher, source);
    Some(match command {
        F::ClipboardCommands_ExecuteCopy => commands::ExecuteCopy(&owner),
        F::ClipboardCommands_ExecuteCut => commands::ExecuteCut(&owner),
        F::ClipboardCommands_ExecutePaste => commands::ExecutePaste(&owner),
        F::ClipboardCommands_ExecutePasteAndMatchStyle => {
            commands::ExecutePasteAndMatchStyle(&owner)
        }
        F::ClipboardCommands_ExecutePasteGlobalSelection => {
            commands::ExecutePasteGlobalSelection(&owner)
        }
        _ => unreachable!(),
    })
}
/// ClipboardCommands' paste, copy and cut leaves (clipboard_commands.cc).
pub(crate) struct ClipboardCommandsOwner<'a> {
    dispatcher: &'a dyn EditingEventDispatch,
    identity: u128,
    transfer: RefCell<Option<Rc<DataTransfer>>>,
    source: Source,
}
impl<'a> ClipboardCommandsOwner<'a> {
    fn New(dispatcher: &'a dyn EditingEventDispatch, source: Source) -> Self {
        Self {
            dispatcher,
            identity: dispatcher
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity(),
            transfer: RefCell::new(None),
            source,
        }
    }
    fn DispatchWritableEvent(&self, kind: &str) -> Result<bool, &'static str> {
        if self.Password() {
            return Ok(true);
        }
        let Some(target) = self.Target() else {
            return Ok(true);
        };
        let transfer = DataTransfer::Create();
        let mut event =
            ClipboardEvent::new(kind, Some(transfer.clone()), self.dispatcher.EventClock());
        event.BaseEventMut().SetTrusted(true);
        let result = self
            .dispatcher
            .DispatchEvent(&target, EventRef::new(event))
            ;
        let cancelled = result != interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult::kNotCanceled;
        // Read the writable object before invalidating listener access, including
        // an intentionally empty object when the listener cancelled the event.
        let snapshot = if cancelled {
            let object = transfer.GetDataObject();
            let markup = object.GetData("text/html").Utf8();
            let mut snapshot = PrimaryClipboardSnapshot {
                plain_text: object.GetData("text/plain").Utf8(),
                html: if markup.is_empty() {
                    None
                } else {
                    Some(ClipboardHtml {
                        fragment_start: 0,
                        fragment_end: markup.encode_utf16().count() as u32,
                        markup,
                        source_url: String::new(),
                    })
                },
                smart_replace: false,
                ..Default::default()
            };
            for index in 0..object.length() {
                let Some(item) = object.Item(index) else {
                    continue;
                };
                if item.Kind() != interaction_event_dispatch::core::clipboard::data_object_item::ItemKind::kStringKind { continue; }
                let value = item.GetAsString();
                match item.GetType() {
                    "text/plain" | "text/html" | "downloadurl" => {}
                    kind => snapshot
                        .custom_data
                        .push((kind.to_owned(), value.Span16().unwrap_or_default().to_vec())),
                }
            }
            Some(snapshot)
        } else {
            None
        };
        transfer.SetAccessPolicyNumb();
        if let Some(snapshot) = snapshot {
            // clipboard_commands.cc:257-260 WriteDataObject + CommitWrite: a
            // one-way ClipboardHost message (system_clipboard.cc CommitWrite
            // returns early when the host is unbound). A host failure never
            // reaches the event or the command.
            let _ = self.dispatcher.FrameSelection().WriteClipboard(&snapshot);
        }
        Ok(!cancelled)
    }
    fn Current(&self) -> bool {
        self.dispatcher.FrameSelection().IsAvailable()
            && self
                .dispatcher
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity()
                == self.identity
    }
    fn Focus(&self) -> bool {
        let frame = self.dispatcher.FrameSelection();
        matches!(
            frame.CompositionText(Q::SelectionFocus {
                selection: frame.Current(),
                focused: self.dispatcher.KeyboardState().borrow().focused_element.map(dom::Element::Id),
            }),
            Some(V::SelectionFocus(true))
        )
    }
    fn Target(&self) -> Option<EventTargetRef> {
        self.dispatcher.FrameSelection().PrepareEditing();
        crate::core::editing::ime::local_input_method_controller::PasteEventTarget(
            self.dispatcher,
            self.source == Source::kDom || self.Focus(),
        )
    }
    fn Control(&self) -> Option<u64> {
        let document = self.dispatcher.Document().borrow();
        crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
            document.GetDocument(),
            self.dispatcher.FrameSelection().Current(),
        )
    }
    fn Password(&self) -> bool {
        let document = self.dispatcher.Document().borrow();
        let d = document.GetDocument();
        self.Control()
            .and_then(|id| d.FindNodeById(id))
            .is_some_and(|i| {
                let n = d.Node(i);
                n.IsHTMLElement("input")
                    && n.FindAttribute("type")
                        .is_some_and(|a| a.value.eq_ignore_ascii_case("password"))
            })
    }
    fn Range(&self) -> bool {
        let frame = self.dispatcher.FrameSelection();
        frame
            .CreateVisibleSelection(frame.Current())
            .is_some_and(|s| s.anchor != s.focus)
    }
    fn Smart(&self) -> bool {
        let frame = self.dispatcher.FrameSelection();
        frame
            .InteractionTextSettings()
            .is_some_and(|s| s.smart_insert_delete_enabled)
            && frame.SelectionControllerFlags().0
                == crate::core::editing::text_granularity::TextGranularity::kWord
    }
    fn ClipboardSnapshot(
        &self,
        mut snapshot: PrimaryClipboardSnapshot,
    ) -> PrimaryClipboardSnapshot {
        // clipboard_commands.cc:171-175: the clipboard flavor alone must not
        // enable smart insertion when this frame's editor setting disables it.
        snapshot.smart_replace &= self
            .dispatcher
            .FrameSelection()
            .InteractionTextSettings()
            .is_some_and(|settings| settings.smart_insert_delete_enabled);
        snapshot
    }
    fn Transfer(&self, snapshot: &PrimaryClipboardSnapshot, rich: bool) -> Rc<DataTransfer> {
        let transfer = DataTransfer::Create();
        transfer.setData("text/plain", &snapshot.plain_text);
        if let Some(html) = snapshot.html.as_ref().filter(|_| rich) {
            transfer
                .GetDataObject()
                .SetHTMLAndBaseURL(&html.markup, &html.source_url);
        }
        if rich {
            let object = transfer.GetDataObject();
            for (kind, value) in [
                ("text/rtf", &snapshot.rtf),
                ("image/svg+xml", &snapshot.svg),
            ] {
                if let Some(value) = value {
                    object.SetData(kind, value);
                }
            }
            // DataObject::CreateFromClipboard substitutes admitted filenames
            // for text/uri-list; an ordinary URL list remains a string item.
            if snapshot.files.is_empty() {
                if let Some(value) = &snapshot.uri_list {
                    object.SetData("text/uri-list", value);
                }
            }
            for file in snapshot.png.iter().chain(&snapshot.files) {
                object.AddFile(file.clone());
            }
            for (kind, value) in &snapshot.custom_data {
                object.SetDataUTF16(kind, value);
            }
        }
        transfer.SetAccessPolicy(DataTransferAccessPolicy::Readable);
        transfer
    }
    fn DispatchInput(&self, input_type: InputType, transfer: Option<Rc<DataTransfer>>) -> bool {
        let Some(target) = self.Target() else {
            return true;
        };
        let mut event = InputEvent::CreateBeforeInputWithDataTransfer(
            input_type,
            transfer,
            EventIsComposing::kNotComposing,
            None,
            self.dispatcher.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        self.dispatcher.DispatchEvent(&target, EventRef::new(event)) == interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult::kNotCanceled
    }
    fn ActiveEditContext(&self) -> bool {
        self.dispatcher
            .InputMethodState()
            .as_ref()
            .is_some_and(|s| s.GetActiveEditContext().is_some())
    }
}
impl ClipboardCommandsOwner<'_> {
    pub(crate) fn Source(&self) -> Source {
        self.source
    }
    pub(crate) fn Behavior(
        &self,
    ) -> Result<
        crate::core::editing::editing_behavior::EditingBehaviorType,
        &'static str,
    > {
        self.dispatcher
            .FrameSelection()
            .InteractionTextSettings()
            .map(|s| s.editing_behavior)
            .ok_or("ClipboardCommands EditingBehavior Settings")
    }
    pub(crate) fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, &'static str> {
        self.dispatcher
            .FrameSelection()
            .ReadPrimarySelection()
            .map(|snapshot| self.ClipboardSnapshot(snapshot))
            .map_err(|_| "ClipboardHost primary selection read")
    }
    pub(crate) fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, &'static str> {
        self.dispatcher
            .FrameSelection()
            .ReadClipboard()
            .map(|snapshot| self.ClipboardSnapshot(snapshot))
            .map_err(|_| "ClipboardHost standard read")
    }
    pub(crate) fn DispatchPaste(&self, snapshot: &PrimaryClipboardSnapshot) -> Result<bool, &'static str> {
        let Some(target) = self.Target() else {
            return Ok(true);
        };
        let transfer = self.Transfer(snapshot, true);
        let mut event = ClipboardEvent::new(
            "paste",
            Some(transfer.clone()),
            self.dispatcher.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        let result = self
            .dispatcher
            .DispatchEvent(&target, EventRef::new(event))
            ;
        transfer.SetAccessPolicyNumb();
        Ok(result == interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult::kNotCanceled)
    }
    pub(crate) fn FrameIsCurrent(&self) -> bool {
        self.Current()
    }
    pub(crate) fn CanPaste(&self) -> bool {
        self.dispatcher.FrameSelection().PrepareEditing();
        self.dispatcher
            .FrameSelection()
            .VisibleSelectionRootEditableElement()
            .is_some()
    }
    pub(crate) fn UpdateStyleAndLayoutForEditing(&self) -> Result<(), &'static str> {
        self.dispatcher.FrameSelection().PrepareEditing();
        Ok(())
    }
    pub(crate) fn SelectionHasFocus(&self) -> bool {
        self.Focus()
    }
    pub(crate) fn CanEditRichly(&self) -> bool {
        crate::core::editing::ime::local_input_method_controller::PasteCanEditRichly(self.dispatcher)
    }
    pub(crate) fn DispatchBeforeInput(
        &self,
        snapshot: &PrimaryClipboardSnapshot,
        rich: bool,
    ) -> Result<bool, &'static str> {
        let transfer = self.Transfer(snapshot, rich);
        *self.transfer.borrow_mut() = Some(transfer.clone());
        Ok(self.DispatchInput(InputType::kInsertFromPaste, Some(transfer)))
    }
    pub(crate) fn HasActiveEditContext(&self) -> bool {
        self.ActiveEditContext()
    }
    pub(crate) fn PasteFromClipboard(&self, snapshot: &PrimaryClipboardSnapshot) -> Result<(), &'static str> {
        crate::core::editing::ime::local_input_method_controller::PasteFromClipboard(
            self.dispatcher,
            snapshot,
            self.transfer.borrow_mut().take(),
        )
    }
    pub(crate) fn PasteAsPlainText(&self, snapshot: &PrimaryClipboardSnapshot) -> Result<(), &'static str> {
        crate::core::editing::ime::local_input_method_controller::PastePlainText(self.dispatcher, snapshot)
    }
}
impl ClipboardCommandsOwner<'_> {
    pub(crate) fn DispatchCopyOrCut(&self, cut: bool) -> Result<bool, &'static str> {
        self.DispatchWritableEvent(if cut { "cut" } else { "copy" })
    }
    pub(crate) fn CanCopy(&self) -> bool {
        self.dispatcher.FrameSelection().PrepareEditing();
        self.Range() && !self.Password()
    }
    pub(crate) fn CanCut(&self) -> bool {
        if !self.CanCopy() {
            return false;
        }
        let Some(selection) = self.dispatcher.FrameSelection().Current() else {
            return false;
        };
        let owner = self.dispatcher.Document().borrow();
        let facts = dom::persistent_document::DOMEditableFacts(owner.GetDocument());
        [selection.anchor.node_id, selection.focus.node_id]
            .into_iter()
            .all(|node| {
                node.is_some_and(|node| {
                    dom_values::editable::IsEditable(&facts, node, Default::default())
                })
            })
    }
    pub(crate) fn SelectionIsHidden(&self) -> bool {
        !self.Focus() && (!self.Range() || self.Control().is_some())
    }
    pub(crate) fn WriteSelectionToClipboard(&self) -> Result<(), &'static str> {
        let frame = self.dispatcher.FrameSelection();
        let Some(selection) = frame.Current() else {
            return Ok(());
        };
        let Some(V::Text(text)) = frame.CompositionText(Q::SelectedTextForClipboard {
            selection,
            include_image_alt_text: false,
        }) else {
            return Err("FrameSelection selected clipboard text");
        };
        let in_control = self.Control().is_some();
        let html = if in_control {
            None
        } else {
            let markup = String::from_utf16_lossy(
                &frame
                    .SelectedHtmlForClipboard()
                    .map_err(|_| "FrameSelection selected clipboard html")?,
            );
            Some(ClipboardHtml {
                fragment_start: 0,
                fragment_end: markup.encode_utf16().count() as u32,
                markup,
                source_url: self
                    .dispatcher
                    .Document()
                    .borrow()
                    .GetDocument()
                    .DocumentURL()
                    .to_owned(),
            })
        };
        let text = String::from_utf16_lossy(&text);
        // clipboard_commands.cc:338-348 WriteSelectionToClipboard returns void:
        // SystemClipboard::WriteHTML / WritePlainText / CommitWrite are one-way
        // ClipboardHost messages, so execCommand('copy') never fails on the
        // host's result.
        let _ = frame
            .WriteClipboard(&PrimaryClipboardSnapshot {
                plain_text: if in_control {
                    text
                } else {
                    text.replace('\u{a0}', " ")
                },
                html,
                smart_replace: self.Smart(),
                ..Default::default()
            });
        Ok(())
    }
    pub(crate) fn DispatchBeforeCut(&self) -> Result<bool, &'static str> {
        Ok(self.DispatchInput(InputType::kDeleteByCut, None))
    }
    pub(crate) fn DeleteSelection(&self) -> Result<(), &'static str> {
        crate::core::editing::ime::local_input_method_controller::DeleteCutSelection(
            self.dispatcher,
            self.Smart(),
        )
    }
}
