//! The frame's FileInputType host for drops, directory choices and the
//! FileChooser's completion (FileChooser::DidChooseFiles)
//! (HTMLInputElement::ReceiveDroppedFiles, FileInputType::
//! SetFilesAndDispatchEvents, file_input_type.cc): the input's attributes
//! and files on the frame's live Document, its input/change/cancel events
//! through the frame's dispatcher, and the embedding's directory
//! enumeration. Borrowed for the duration of one picker or drop turn.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/file_input_type.cc:436-479,480-516,527-568.
use interaction_default::IFileSelection;
use std::rc::Rc;

use crate::event_dispatch_unit::dispatcher::{ports, EventDispatcher};

pub(crate) struct FileSelection<'a, 'listener, 'frame> {
    pub(crate) dispatcher: &'a EventDispatcher<'listener, 'frame>,
    pub(crate) node: u64,
}
impl FileSelection<'_, '_, '_> {
    // A retired Document or a replaced FileInputType cannot receive a
    // chooser callback. Directory enumeration can also outlive the drop
    // target's connection, enabled state or webkitdirectory attribute.
    pub(crate) fn CanReceiveFiles(&self) -> bool {
        crate::ownership::ReadNode(&self.dispatcher.document, self.node, |d, _, i| {
            Self::IsLiveFileInput(d, i)
        })
        .unwrap_or(false)
    }

    pub(crate) fn CanReceiveDirectory(&self) -> bool {
        crate::ownership::ReadNode(&self.dispatcher.document, self.node, |d, element, i| {
            Self::IsLiveFileInput(d, i)
                && d.IsConnectedToDocument(i)
                && !d.IsDisabledFormControl(i)
                && element.FindAttribute("webkitdirectory").is_some()
        })
        .unwrap_or(false)
    }

    fn IsLiveFileInput(document: &dom::Document, index: usize) -> bool {
        document.IsActive()
            && document.InputType(index) == Some(dom::persistent_document::DOMInputType::kFile)
    }
}

impl IFileSelection for FileSelection<'_, '_, '_> {
    fn Multiple(&self) -> bool {
        crate::ownership::HasAttribute(&self.dispatcher.document, self.node, "multiple")
    }
    fn Directory(&self) -> bool {
        crate::ownership::HasAttribute(&self.dispatcher.document, self.node, "webkitdirectory")
    }
    fn CurrentFiles(&self) -> Rc<interaction_event_dispatch::core::fileapi::file_list::FileList> {
        crate::ownership::ReadNode(&self.dispatcher.document, self.node, |d, _, i| {
            d.InputFiles(i)
        })
        .flatten()
        .unwrap_or_default()
    }
    fn SetFiles(&self, files: Rc<interaction_event_dispatch::core::fileapi::file_list::FileList>) {
        (self.dispatcher.emit)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetInputFiles,
            target_node_id: self.node,
            file_list: Some(dom::dom_mutation::DOMFileListValue(files)),
            ..Default::default()
        });
    }
    // FileInputType::SetFilesAndDispatchEvents (file_input_type.cc):
    // Node::DispatchInputEvent, HTMLFormControlElement::DispatchChangeEvent
    // (scoped) and DispatchEvent(*Event::CreateBubble(kCancel)), each a
    // trusted Blink Event.
    fn DispatchInput(&self) {
        use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};
        let mut event = Event::CreateBubble("input", self.dispatcher.EventClock());
        event.SetComposed(true);
        event.SetTrusted(true);
        ports::DispatchScoped(self.dispatcher, EventRef::new(event), self.node);
    }
    fn DispatchChange(&self) {
        use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};
        let mut event = Event::CreateBubble("change", self.dispatcher.EventClock());
        event.SetTrusted(true);
        ports::DispatchScoped(self.dispatcher, EventRef::new(event), self.node);
    }
    fn DispatchCancel(&self) {
        use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};
        let mut event = Event::CreateBubble("cancel", self.dispatcher.EventClock());
        event.SetTrusted(true);
        if let Some(target) = self.dispatcher.targets.ResolveTarget(self.node) {
            ports::DispatchCanonical(self.dispatcher, EventRef::new(event), &target);
        }
    }
    fn EnumerateDroppedDirectory(
        &self,
        directory: std::sync::Arc<interaction_event_dispatch::core::fileapi::file::File>,
    ) -> Result<(), &'static str> {
        // Release the binding borrow before the host can synchronously
        // deliver a directory result or change the frame.
        let frame = self
            .dispatcher
            .units
            .event_handling
            .mouse_frame_geometry
            .borrow()
            .clone();
        if frame.is_some_and(|frame| frame.EnumerateDroppedDirectory(self.node, directory)) {
            Ok(())
        } else {
            Err("FileInputType host directory enumeration unavailable")
        }
    }
}
