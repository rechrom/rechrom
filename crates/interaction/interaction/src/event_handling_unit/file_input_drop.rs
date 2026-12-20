//! The frame's FileInputType host for drops, directory choices and the
//! FileChooser's completion (FileChooser::DidChooseFiles)
//! (HTMLInputElement::ReceiveDroppedFiles, FileInputType::
//! SetFilesAndDispatchEvents, file_input_type.cc): the input's attributes
//! and files on the frame's live Document, its input/change/cancel events
//! through the frame's dispatcher, and the embedding's directory
//! enumeration. Lent to core through `LocalFrameEventDispatch::FileInput`.
use std::rc::Rc;

use crate::event_dispatch_unit::dispatcher::{ports, EventDispatcher};

pub(crate) struct DropFiles<'a, 'listener, 'frame> {
    pub(crate) dispatcher: &'a EventDispatcher<'listener, 'frame>,
    pub(crate) node: u64,
}
impl interaction_default::core::html::forms::file_input_type::FileInputDropOperations
    for DropFiles<'_, '_, '_>
{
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
        self.dispatcher
            .units
            .event_handling
            .mouse_frame_geometry
            .borrow()
            .clone()
            .as_ref()
            .filter(|frame| frame.EnumerateDroppedDirectory(self.node, directory.clone()))
            .map(|_| ())
            .ok_or("FileInputType host directory enumeration unavailable")
    }
}

/// FileChooser::DidChooseFiles (file_chooser.cc:113-124) for the file input
/// `node`: FileInputType::FilesChosen with a result, FileChooserCanceled
/// without one (file_input_type.cc:480-516). A Document that is no longer
/// active, or a node that is gone or no longer a file input (its
/// FileInputType is `will_be_destroyed_`), receives nothing.
pub(crate) fn FilesChosen(
    dispatcher: &EventDispatcher<'_, '_>,
    node: u64,
    result: Option<interaction_hit_testing::frame::FileChooserResult>,
    reader: Option<&std::sync::Arc<dyn fileapi::NativeFileReader>>,
    connected_chooser: bool,
) {
    use interaction_default::core::html::forms::file_input_type::{
        FileChooserCanceled, FilesChosen as FileInputFilesChosen,
    };
    let valid = crate::ownership::ReadNode(&dispatcher.document, node, |d, _, index| {
        d.IsActive() && d.InputType(index) == Some(dom::persistent_document::DOMInputType::kFile)
    })
    .unwrap_or(false);
    if !valid {
        return;
    }
    let input = DropFiles { dispatcher, node };
    match (result, reader) {
        (Some(result), Some(reader)) => {
            FileInputFilesChosen(&input, result, reader, connected_chooser)
        }
        _ => FileChooserCanceled(&input),
    }
}

/// FileChooser completion enters through the current dispatcher. A disconnected,
/// disabled or repurposed control cannot receive an obsolete chooser result.
pub(crate) fn DirectoryFilesChosen(
    dispatcher: &EventDispatcher<'_, '_>,
    node: u64,
    result: Result<Vec<std::sync::Arc<fileapi::File>>, fileapi::NativeFileError>,
) {
    use interaction_default::core::html::forms::file_input_type::{
        FileInputDropOperations, SetFilesAndDispatchEvents,
    };
    let input = DropFiles { dispatcher, node };
    let valid = crate::ownership::ReadNode(&dispatcher.document, node, |d, _, index| {
        d.IsActive()
            && d.IsConnectedToDocument(index)
            && d.InputType(index) == Some(dom::persistent_document::DOMInputType::kFile)
            && !d.IsDisabledFormControl(index)
    })
    .unwrap_or(false)
        && input.Directory();
    if !valid {
        return;
    }
    match result {
        Ok(files) => {
            let selected = Rc::new(fileapi::FileList::default());
            for file in files {
                selected.Append(file);
            }
            SetFilesAndDispatchEvents(&input, selected);
        }
        Err(_) => input.DispatchCancel(),
    }
}
