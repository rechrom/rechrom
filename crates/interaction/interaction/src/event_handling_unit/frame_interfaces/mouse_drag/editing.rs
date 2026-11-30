//! DragController's remaining drop-target leaves over the frame's resident
//! hit test and file-input host (the document under the point, the file
//! input's drop state and its dropped files). The edit target, the
//! selection facts, the drop TextEvent, the drop fragment, the root
//! editable element and the drag-state update after the edit are
//! DragController's own (drag_controller.cc:175-218,577-805), over the
//! drop frame's EditingEventDispatch.
use super::*;
use interaction_default::core::page::drag_data::DragData;
use layout::editing::DOMSelection;
impl PageDragTarget<'_, '_, '_, '_> {
    pub(crate) fn HasDocumentAt(&self, event: &WebMouseEvent) -> bool {
        self.source
            .Hit(event.PositionInRootFrame())
            .and_then(|hit| hit.InnerNode().and_then(|n| n.DOMNodeId()))
            .is_some()
    }
    pub(crate) fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool) {
        let Some(id) = self.source.SourceId(target) else {
            return;
        };
        let changed = {
            let mut owner = self.source.pointer.dispatcher.document.borrow_mut();
            let d = owner.GetDocumentMut();
            d.FindNodeById(id)
                .is_some_and(|node| d.SetFileInputCanReceiveDroppedFiles(node, value))
        };
        if changed {
            self.source.pointer.frame.DragTargetStateChanged();
        }
    }
    pub(crate) fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        data: &DragData,
    ) -> Result<bool, &'static str> {
        let Some(id) = self.source.SourceId(target) else {
            return Ok(false);
        };
        interaction_default::core::html::forms::file_input_type::ReceiveDroppedFiles(
            &DropFiles {
                dispatcher: self.source.pointer.dispatcher,
                node: id,
            },
            &data.Files(),
        )
    }
}
struct DropFiles<'a, 'listener, 'frame> {
    dispatcher: &'a EventDispatcher<'listener, 'frame>,
    node: u64,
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
        super::super::ports::DispatchScoped(self.dispatcher, EventRef::new(event), self.node);
    }
    fn DispatchChange(&self) {
        use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};
        let mut event = Event::CreateBubble("change", self.dispatcher.EventClock());
        event.SetTrusted(true);
        super::super::ports::DispatchScoped(self.dispatcher, EventRef::new(event), self.node);
    }
    fn DispatchCancel(&self) {
        use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};
        let mut event = Event::CreateBubble("cancel", self.dispatcher.EventClock());
        event.SetTrusted(true);
        super::super::ports::DispatchCanonical(self.dispatcher, EventRef::new(event), self.node);
    }
    fn EnumerateDroppedDirectory(
        &self,
        directory: std::sync::Arc<interaction_event_dispatch::core::fileapi::file::File>,
    ) -> Result<(), &'static str> {
        self.dispatcher
            .units.event_handling.mouse_frame_geometry
            .borrow()
            .clone()
            .as_ref()
            .filter(|frame| frame.EnumerateDroppedDirectory(self.node, directory.clone()))
            .map(|_| ())
            .ok_or("FileInputType host directory enumeration unavailable")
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

pub(crate) fn CurrentDragCaret(
    drag: &interaction_default::core::page::drag_controller::DragController,
) -> Option<DOMSelection> {
    let caret = drag.DragCaret()?;
    if !caret.IsConnected() {
        return None;
    }
    caret.Selection()
}
