//! ClipboardCommands' menu/keybinding ports borrow live selection and dispatch
//! owners. Native clipboard bytes cross the host boundary only as values.
use interaction_editing_core::core::editing::commands::{
    clipboard_commands::{ClipboardHtml, PrimaryClipboardSnapshot},
    editor_command_table::EditorCommandSource as Source,
};
use interaction_editing_core::core::editing::editing_event_dispatch::EditingEventDispatch;
use interaction_editing_core::core::editing::local_frame_selection::{
    CompositionTextQuery as Q, CompositionTextResult as V,
};
use interaction_event_dispatch::core::dom::events::event::{
    EventInterface, EventRef, EventTargetRef,
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::{DataTransfer, DataTransferAccessPolicy},
    events::{
        clipboard_event::ClipboardEvent,
        input_event::{EventIsComposing, InputEvent, InputType},
    },
};
use std::rc::Rc;

/// ClipboardCommands' paste, copy and cut leaves (clipboard_commands.cc).
pub(crate) struct ClipboardCommandsOwner<'a> {
    pub(super) dispatcher: &'a dyn EditingEventDispatch,
    identity: u128,
    source: Source,
}
impl<'a> ClipboardCommandsOwner<'a> {
    pub(crate) fn New(dispatcher: &'a dyn EditingEventDispatch, source: Source) -> Self {
        Self {
            dispatcher,
            identity: dispatcher
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity(),
            source,
        }
    }
    pub(crate) fn DispatchWritableEvent(&self, kind: &str) -> Result<bool, &'static str> {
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
        let result = self.dispatcher.DispatchEvent(&target, EventRef::new(event));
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
                focused: self
                    .dispatcher
                    .KeyboardState()
                    .borrow()
                    .focused_element
                    .map(dom::Element::Id),
            }),
            Some(V::SelectionFocus(true))
        )
    }
    pub(super) fn Target(&self) -> Option<EventTargetRef> {
        self.dispatcher.FrameSelection().PrepareEditing();
        self.dispatcher
            .ClipboardEventTarget(self.source == Source::kDom || self.Focus())
    }
    fn Control(&self) -> Option<u64> {
        let document = self.dispatcher.Document().borrow();
        interaction_editing_core::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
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
                == interaction_editing_core::core::editing::text_granularity::TextGranularity::kWord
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
    pub(super) fn Transfer(
        &self,
        snapshot: &PrimaryClipboardSnapshot,
        rich: bool,
    ) -> Rc<DataTransfer> {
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
    pub(super) fn DispatchInput(
        &self,
        input_type: InputType,
        transfer: Option<Rc<DataTransfer>>,
    ) -> bool {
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
        interaction_editing_core::core::editing::editing_behavior::EditingBehaviorType,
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
    pub(crate) fn DispatchPaste(
        &self,
        snapshot: &PrimaryClipboardSnapshot,
    ) -> Result<bool, &'static str> {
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
        let result = self.dispatcher.DispatchEvent(&target, EventRef::new(event));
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
        self.dispatcher.FrameSelection().CanEditRichly()
    }
    pub(crate) fn HasActiveEditContext(&self) -> bool {
        self.ActiveEditContext()
    }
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
        let _ = frame.WriteClipboard(&PrimaryClipboardSnapshot {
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
        self.dispatcher
            .DeleteSelectionWithInputType(self.Smart(), InputType::kDeleteByCut)
    }
}
