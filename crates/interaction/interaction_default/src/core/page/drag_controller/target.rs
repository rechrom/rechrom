//! DragController target branches, drag_controller.cc:254-875. Page supplies
//! only live DOM/FrameSelection/Editor leaves; ordering and policy stay here.
use super::super::drag_data::DragData;
use super::*;
#[derive(Clone)]
pub enum DragTargetAction {
    Enter {
        data: Arc<WebDragData>,
        source_operations: u32,
    },
    Update {
        source_operations: u32,
    },
    Leave,
    Drop {
        operation: DragOperation,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragTargetOperation {
    pub operation: DragOperation,
    pub document_is_handling_drag: bool,
}
/// Page::GetDragCaret(): the drop caret over the frame's live Document.
pub use interaction_editing::core::editing::drag_caret::DragCaret;
pub trait DragFragment: std::any::Any {
    fn AsAny(&self) -> &dyn std::any::Any;
}
pub enum DragEditTarget {
    FileInput {
        element: EventTargetRef,
        disabled: bool,
        multiple: bool,
    },
    Editable {
        element: EventTargetRef,
        caret: Rc<DragCaret>,
    },
}
pub struct DragSelectionFacts {
    pub same_document: bool,
    pub has_focus: bool,
    pub editable: bool,
    pub range: bool,
    pub word_granularity: bool,
}
pub trait DragTargetContext {
    fn HasView(&self) -> bool;
    fn HasDocumentAt(&self, event: &WebMouseEvent) -> bool;
    fn DocumentIsEditable(&self) -> bool;
    fn NotifyDropUserActivation(&self);
    fn UpdateDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool;
    fn CancelDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>);
    fn PerformDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool;
    fn EditTarget(
        &self,
        event: &WebMouseEvent,
        data: &DragData,
        did_initiate: bool,
    ) -> Result<Option<DragEditTarget>, &'static str>;
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool);
    fn SelectionFacts(&self) -> DragSelectionFacts;
    fn SmartInsertDeleteEnabled(&self) -> bool;
    fn DispatchDropTextInput(&self, caret: &DragCaret, data: &DragData) -> bool;
    fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        data: &DragData,
    ) -> Result<bool, &'static str>;
    fn CreateDropFragment(
        &self,
        data: &DragData,
        caret: &DragCaret,
        move_selection: bool,
    ) -> Result<Option<(Rc<dyn DragFragment>, bool)>, &'static str>;
    /// The drop frame's editing owners (inner_frame->GetEditor(),
    /// GetInputMethodController() and its event dispatch), which run the
    /// drop's DeleteSelectionCommand / ReplaceSelectionCommand.
    fn EditingDispatch(&self) -> &dyn EditingEventDispatch;
    /// inner_frame->Selection(): the drop frame's FrameSelection.
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection>;
    fn RootEditableElement(&self) -> Option<EventTargetRef>;
    fn UpdateDragStateAfterEdit(&self, root: Option<&EventTargetRef>);
    fn AcceptsLoadDrops(&self) -> bool;
    fn LoadDroppedURL(&self, url: &str, foreground: bool);
}
use interaction_editing::core::editing::editing_event_dispatch::EditingEventDispatch;
use interaction_editing::core::editing::ime::local_input_method_controller;
use interaction_event_dispatch::core::dom::events::event::{EventInterface, EventRef};
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::events::input_event::{
    EventIsComposing, InputEvent, InputType,
};

/// The drop frame's IME has an active EditContext, which takes the drop's
/// insertion (drag_controller.cc, both AfterDraggingWithEvents helpers).
fn HasActiveEditContext(editing: &dyn EditingEventDispatch) -> bool {
    editing
        .InputMethodState()
        .as_ref()
        .is_some_and(|state| state.GetActiveEditContext().is_some())
}

// Source: drag_controller.cc DeleteSelectionAfterDraggingWithEvents:
// beforeinput (deleteByDrag) at the selection's editable target, then the
// drag's DeleteSelectionCommand unless the drop frame went away or an
// EditContext is active.
fn DeleteSelectionAfterDraggingWithEvents(
    editing: &dyn EditingEventDispatch,
    smart: bool,
) -> Result<bool, &'static str> {
    let Some(target) = local_input_method_controller::PasteEventTarget(editing, false) else {
        return Ok(true);
    };
    let allowed = editing.DispatchBeforeInputEvent(&target, InputType::kDeleteByDrag, &[], false)
        == DispatchEventResult::kNotCanceled;
    // `DispatchBeforeInputEditorCommand` may have destroyed the frame.
    if !editing.FrameSelection().IsAvailable() {
        return Ok(false);
    }
    if HasActiveEditContext(editing) {
        return Ok(true);
    }
    if allowed {
        local_input_method_controller::DeleteDraggedSelection(editing, smart)?;
    }
    Ok(true)
}

// Source: drag_controller.cc ReplaceSelectionAfterDraggingWithEvents:
// beforeinput (insertFromDrop, with the drop's DataTransfer) at the drop
// target, then ReplaceSelectionCommand (kSelectReplacement,
// kPreventNesting, smart replace, match style for plain text).
fn ReplaceSelectionAfterDraggingWithEvents(
    editing: &dyn EditingEventDispatch,
    target: &EventTargetRef,
    data: &DragData,
    fragment: &dyn DragFragment,
    smart: bool,
    plain: bool,
) -> Result<bool, &'static str> {
    let connected = editing
        .KeyboardTargets()
        .ReadNode(target, |d, index| d.IsConnectedToDocument(index))
        .unwrap_or(false);
    if !connected {
        return Ok(true);
    }
    let transfer = DataTransfer::CreateDragTarget(
        data.data.clone(),
        DataTransferAccessPolicy::Readable,
        data.source_operations,
    );
    let mut event = InputEvent::CreateBeforeInputWithDataTransfer(
        InputType::kInsertFromDrop,
        Some(transfer.clone()),
        EventIsComposing::kNotComposing,
        None,
        editing.EventClock(),
    );
    event.BaseEventMut().SetTrusted(true);
    let insert =
        editing.DispatchEvent(target, EventRef::new(event)) == DispatchEventResult::kNotCanceled;
    // `DispatchBeforeInputEditorCommand` may have destroyed the frame.
    if !editing.FrameSelection().IsAvailable() {
        return Ok(false);
    }
    if HasActiveEditContext(editing) {
        return Ok(true);
    }
    if insert {
        let fragment = fragment
            .AsAny()
            .downcast_ref::<interaction_editing::core::editing::serializers::selection_markup::RetainedFragment>()
            .ok_or("DragData fragment owner mismatch")?;
        local_input_method_controller::ApplyDragReplacement(
            editing, fragment, smart, plain, transfer,
        )?;
    }
    Ok(true)
}

struct TargetTransfer(Rc<DataTransfer>);
impl Drop for TargetTransfer {
    fn drop(&mut self) {
        self.0.SetAccessPolicyNumb();
    }
}
impl DragController {
    pub fn DragCaret(&self) -> Option<Rc<DragCaret>> {
        self.drag_caret.borrow().clone()
    }
    /// DragCaret::Clear (drag_caret.h), from DragCaret::NodeWillBeRemoved
    /// (drag_caret.cc:82-93) when the removal takes the caret's anchor.
    pub fn ClearDragCaret(&self) {
        self.drag_caret.borrow_mut().take();
    }
    /// Page::GetDragCaret().NodeWillBeRemoved(node) (document.cc:6467-6471,
    /// drag_caret.cc:76-87): the caret goes when the removed `node` of
    /// `owner`'s Document is a shadow-including inclusive ancestor of its
    /// anchor.
    pub fn DragCaretNodeWillBeRemoved(
        &self,
        owner: &interaction_editing::core::editing::editing_owners::InteractionDocument,
        document: &dom::Document,
        node: usize,
    ) {
        let removed = self
            .drag_caret
            .borrow()
            .as_ref()
            .is_some_and(|caret| caret.NodeWillBeRemoved(owner, document, node));
        if removed {
            self.ClearDragCaret();
        }
    }

    fn DragIsMove(&self, context: &dyn DragTargetContext, event: &WebMouseEvent) -> bool {
        let f = context.SelectionFacts();
        #[cfg(target_os = "macos")]
        let copy =
            interaction_input::public::common::input::web_input_event::WebInputEvent::kAltKey;
        #[cfg(not(target_os = "macos"))]
        let copy =
            interaction_input::public::common::input::web_input_event::WebInputEvent::kControlKey;
        self.DidInitiateDrag()
            && f.same_document
            && f.has_focus
            && f.editable
            && f.range
            && event.GetModifiers() & copy == 0
    }
    fn ClearDropTarget(&self, context: &dyn DragTargetContext) {
        let previous = self.file_input_under_mouse.borrow_mut().take();
        if let Some(previous) = previous {
            context.SetCanReceiveDroppedFiles(&previous, false);
        }
        self.drag_caret.borrow_mut().take();
    }
    fn ConcludeEditDrag(
        &self,
        context: &dyn DragTargetContext,
        event: &WebMouseEvent,
        data: &DragData,
    ) -> Result<bool, &'static str> {
        let file = self.file_input_under_mouse.borrow_mut().take();
        if let Some(file) = &file {
            context.SetCanReceiveDroppedFiles(file, false);
        }
        if !context.HasDocumentAt(event) {
            return Ok(false);
        }
        let mut target = context.EditTarget(event, data, self.DidInitiateDrag())?;
        let caret = self.drag_caret.borrow().clone();
        if let Some(caret) = &caret {
            if context.DispatchDropTextInput(caret.as_ref(), data) {
                return Ok(true);
            }
        }
        if caret.is_some() {
            target = context.EditTarget(event, data, self.DidInitiateDrag())?;
        }
        if data.ContainsFiles() {
            if let Some(file) = file {
                return match target {
                    Some(DragEditTarget::FileInput {
                        disabled: false, ..
                    }) => context.ReceiveDroppedFiles(&file, data),
                    _ => Ok(false),
                };
            }
        }
        let Some(DragEditTarget::Editable { element, .. }) = target else {
            self.drag_caret.borrow_mut().take();
            return Ok(false);
        };
        let Some(caret) = caret.filter(|caret| caret.IsConnected()) else {
            self.drag_caret.borrow_mut().take();
            return Ok(false);
        };
        self.drag_caret.borrow_mut().take();
        let move_selection = self.DragIsMove(context, event);
        let Some((fragment, plain)) =
            context.CreateDropFragment(data, caret.as_ref(), move_selection)?
        else {
            return Ok(false);
        };
        let root = context.RootEditableElement();
        let editing = context.EditingDispatch();
        // inner_frame->GetEditor().SetLastEditCommand(DragAndDropCommand)
        // (drag_controller.cc ConcludeEditDrag).
        local_input_method_controller::BeginDragCommandGroup(editing);
        let smart_delete = context.SmartInsertDeleteEnabled();
        let smart_insert = if move_selection {
            smart_delete && context.SelectionFacts().word_granularity && data.CanSmartReplace()
        } else {
            !plain && data.CanSmartReplace()
        };
        if move_selection && !DeleteSelectionAfterDraggingWithEvents(editing, smart_delete)? {
            return Ok(false);
        }
        if caret.SetFrameSelection(&context.Selection()) {
            if !ReplaceSelectionAfterDraggingWithEvents(
                editing,
                &element,
                data,
                fragment.as_ref(),
                smart_insert,
                plain,
            )? {
                return Ok(false);
            }
        }
        context.UpdateDragStateAfterEdit(root.as_ref());
        Ok(true)
    }
    pub fn HandleTargetDrag(
        &self,
        context: &dyn DragTargetContext,
        action: &DragTargetAction,
        event: &WebMouseEvent,
    ) -> Result<DragTargetOperation, &'static str> {
        match action {
            DragTargetAction::Enter {
                data,
                source_operations,
            } => {
                self.target_data
                    .replace(Some(DragDataObject::FromWebDragData(data)?));
                self.target_operations.set(*source_operations);
            }
            DragTargetAction::Update { source_operations } => {
                self.target_operations.set(*source_operations)
            }
            _ => {}
        }
        let Some(data) = self.target_data.borrow().clone() else {
            return Ok(DragTargetOperation::default());
        };
        let data = DragData {
            data,
            source_operations: self.target_operations.get(),
        };
        let policy = if matches!(action, DragTargetAction::Drop { .. }) {
            DataTransferAccessPolicy::Readable
        } else {
            DataTransferAccessPolicy::TypesReadable
        };
        let transfer = TargetTransfer(DataTransfer::CreateDragTarget(
            data.data.clone(),
            policy,
            data.source_operations,
        ));
        match action {
            DragTargetAction::Enter { .. } | DragTargetAction::Update { .. } => {
                if !context.HasView() || !context.HasDocumentAt(event) {
                    self.ClearDropTarget(context);
                    return Ok(DragTargetOperation::default());
                }
                self.document_under_mouse.set(true);
                let mut handled = context.UpdateDragAndDrop(event, &transfer.0);
                // A dragenter handler can spin a nested event loop and deliver
                // DragExited. Do not revive that document on the outer return.
                if !self.document_under_mouse.get() {
                    return Ok(DragTargetOperation::default());
                }
                let mut operation = DragOperation::None;
                if handled {
                    self.ClearDropTarget(context);
                    if !transfer.0.DropEffectIsInitialized() {
                        transfer.0.SetDestinationOperationFromEffectAllowed();
                    }
                    operation = transfer.0.DestinationOperation();
                    if data.source_operations & u32::from(operation as u8) == 0 {
                        operation = DragOperation::None;
                    }
                } else {
                    match context.EditTarget(event, &data, self.DidInitiateDrag())? {
                        Some(DragEditTarget::FileInput {
                            element,
                            disabled,
                            multiple,
                        }) => {
                            self.ClearDropTarget(context);
                            let allowed = !disabled
                                && if multiple {
                                    data.NumberOfFiles() > 0
                                } else {
                                    data.NumberOfFiles() == 1
                                };
                            context.SetCanReceiveDroppedFiles(&element, allowed);
                            self.file_input_under_mouse.replace(Some(element));
                            handled = true;
                            if allowed {
                                operation = if self.DragIsMove(context, event) {
                                    DragOperation::Move
                                } else {
                                    DragOperation::Copy
                                };
                            }
                        }
                        Some(DragEditTarget::Editable { caret, .. }) => {
                            self.ClearDropTarget(context);
                            self.drag_caret.replace(Some(caret));
                            handled = true;
                            operation = if self.DragIsMove(context, event) {
                                DragOperation::Move
                            } else {
                                DragOperation::Copy
                            };
                        }
                        None => self.ClearDropTarget(context),
                    }
                }
                self.document_is_handling_drag.set(handled);
                if !handled && context.AcceptsLoadDrops() && !context.DocumentIsEditable() {
                    operation = data.OperationForLoad(self.DidInitiateDrag());
                }
                Ok(DragTargetOperation {
                    operation,
                    document_is_handling_drag: handled,
                })
            }
            DragTargetAction::Leave => {
                self.document_under_mouse.set(false);
                if context.HasView() {
                    context.CancelDragAndDrop(event, &transfer.0);
                }
                self.ClearDropTarget(context);
                self.target_data.borrow_mut().take();
                self.document_is_handling_drag.set(false);
                Ok(DragTargetOperation::default())
            }
            DragTargetAction::Drop { operation } => {
                if context.HasDocumentAt(event) {
                    context.NotifyDropUserActivation();
                }
                let handled = if context.HasView() && self.document_is_handling_drag.get() {
                    transfer.0.SetDestinationOperation(*operation);
                    context.PerformDragAndDrop(event, &transfer.0)
                } else {
                    false
                };
                let result = if handled {
                    self.ClearDropTarget(context);
                    Ok(true)
                } else {
                    self.ConcludeEditDrag(context, event, &data)
                };
                if matches!(result, Ok(false))
                    && context.AcceptsLoadDrops()
                    && !context.DocumentIsEditable()
                    && data.OperationForLoad(self.DidInitiateDrag()) != DragOperation::None
                {
                    for (index, url) in data.URLs().iter().enumerate() {
                        context.LoadDroppedURL(url, index == 0);
                    }
                }
                self.ClearDropTarget(context);
                self.target_data.borrow_mut().take();
                self.document_is_handling_drag.set(false);
                self.document_under_mouse.set(false);
                result.map(|_| DragTargetOperation::default())
            }
        }
    }
}

// The retained selection fragment a drag source carries (DragController
// keeps the DocumentFragment it serialized for the drag).
impl DragFragment for interaction_editing::core::editing::serializers::selection_markup::RetainedFragment {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
}
