//! DragController's remaining drop-target leaves over the frame's resident
//! hit test and file-input host (the edit target, file drops and the
//! selection facts). The drop TextEvent, the drop fragment, the root
//! editable element and the drag-state update after the edit are
//! DragController's own (drag_controller.cc:175-218,577-597,669-767), over
//! the drop frame's EditingEventDispatch.
use super::*;
use interaction_editing::core::editing::editing_position_context::{
    CompositionTextQuery as Q, CompositionTextResult as V, MouseSelectionGeometryQuery as MQ,
    MouseSelectionGeometryResult as MV,
};
use interaction_default::core::page::{
    drag_controller::{DragCaret, DragEditTarget, DragSelectionFacts},
    drag_data::DragData,
};
use layout::editing::DOMSelection;
impl PageDragTarget<'_, '_, '_, '_> {
    pub(crate) fn HasDocumentAt(&self, event: &WebMouseEvent) -> bool {
        self.source
            .Hit(event.PositionInRootFrame())
            .and_then(|hit| hit.InnerNode().and_then(|n| n.DOMNodeId()))
            .is_some()
    }
    pub(crate) fn EditTarget(
        &self,
        event: &WebMouseEvent,
        data: &DragData,
        did_initiate: bool,
    ) -> Result<Option<DragEditTarget>, &'static str> {
        if !data.ContainsCompatibleContent() {
            return Ok(None);
        }
        self.source
            .pointer
            .geometry
            .PrepareLifecycleExceptPaint()
            .map_err(|_| "DragController target lifecycle")?;
        let Some(hit) = self.source.Hit(event.PositionInRootFrame()) else {
            return Ok(None);
        };
        let Some(id) = hit.InnerNode().and_then(|node| node.DOMNodeId()) else {
            return Ok(None);
        };
        let file = {
            let owner = self.source.pointer.dispatcher.document.borrow();
            let d = owner.GetDocument();
            let mut node = d.FindNodeById(id);
            let mut file = None;
            while let Some(i) = node {
                if d.InputType(i) == Some(dom::persistent_document::DOMInputType::kFile) {
                    file = Some((
                        d.Node(i).Id(),
                        d.IsDisabledFormControl(i),
                        d.Node(i).FindAttribute("multiple").is_some(),
                    ));
                    break;
                }
                node = d.OwnerShadowHost(i);
            }
            file
        };
        if data.ContainsFiles() {
            if let Some((id, disabled, multiple)) = file {
                if let Some(element) = self.source.pointer.dispatcher.targets.ResolveTarget(id) {
                    return Ok(Some(DragEditTarget::FileInput {
                        element,
                        disabled,
                        multiple,
                    }));
                }
            }
        }
        let editable = {
            let owner = self.source.pointer.dispatcher.document.borrow();
            let d = owner.GetDocument();
            d.FindNodeById(id)
                .is_some_and(|node| d.IsEditableForEditing(node))
        };
        if !editable {
            return Ok(None);
        }
        if did_initiate
            && self.SelectionFacts().same_document
            && self.source.SelectionContains(event.PositionInRootFrame())
        {
            return Ok(None);
        }
        let p = event.PositionInRootFrame();
        let Some(caret) = DragCaret::ForViewportPoint(
            &self.source.pointer.dispatcher.frame_selection,
            (p.x().round() as i32, p.y().round() as i32),
        )?
        else {
            return Ok(None);
        };
        let Some(element) = self
            .source
            .pointer
            .dispatcher
            .targets
            .ResolveTarget(hit.InnerElement().and_then(|n| n.DOMNodeId()).unwrap_or(id))
        else {
            return Ok(None);
        };
        Ok(Some(DragEditTarget::Editable { element, caret }))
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
    pub(crate) fn SelectionFacts(&self) -> DragSelectionFacts {
        let p = self.source.pointer;
        let frame = &p.dispatcher.frame_selection;
        frame.PrepareEditing();
        let selection = frame.Current();
        let editable = frame.VisibleSelectionRootEditableElement().is_some();
        let has_focus = if let Some(settings) = p.geometry.InteractionTextSettings() {
            matches!(
                frame.CompositionText(Q::MouseSelectionGeometry {
                    query: MQ::SelectionFocus {
                        selection,
                        focused: p.dispatcher.units.state.borrow().focused_node_id
                    },
                    ui_locale: settings.ui_locale
                }),
                Some(V::MouseSelectionGeometry(MV::Boolean(true)))
            )
        } else {
            false
        };
        let source = self.source.DragSource();
        let same_document = source.as_ref().is_some_and(|source| {
            p.dispatcher.targets.OwnerDocumentHandle(source)
                == Some(p.dispatcher.document.borrow().GetDocument().RootHandle())
        });
        DragSelectionFacts {
            same_document,
            has_focus,
            editable,
            range: selection.is_some_and(|s| s.anchor != s.focus),
            word_granularity: frame.SelectionControllerFlags().0
                == interaction_editing::core::editing::text_granularity::TextGranularity::kWord,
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
