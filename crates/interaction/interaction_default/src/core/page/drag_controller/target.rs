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
    fn NotifyDropUserActivation(&self);
    fn UpdateDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool;
    fn CancelDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>);
    fn PerformDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool;
    /// LocalFrameView::UpdateAllLifecyclePhasesExceptPaint for the drop
    /// frame before the edit target's hit test.
    fn UpdateAllLifecyclePhasesExceptPaint(&self) -> Result<(), &'static str>;
    /// The drop frame's read-only hit test at a root-frame point
    /// (EventHandler::HitTestResultAtLocation): the DOM ids of the result's
    /// inner node and inner element, None when nothing was hit.
    fn HitTestInnerNodeAt(&self, point: PointF) -> Option<(u64, Option<u64>)>;
    /// FrameSelection::Contains(point) on the drop frame
    /// (drag_controller.cc:888-893, DragController::DragIsMove's
    /// IsCopyKeyDown / selection containment).
    fn SelectionContains(&self, point: PointF) -> bool;
    /// The drop frame's editing Settings (the UI locale its selection-focus
    /// query reads); None without Settings.
    fn GetTextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings>;
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool);
    fn SmartInsertDeleteEnabled(&self) -> bool;
    fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        data: &DragData,
    ) -> Result<bool, &'static str>;
    /// The drop frame's editing owners (inner_frame->GetEditor(),
    /// GetInputMethodController() and its event dispatch), which run the
    /// drop's DeleteSelectionCommand / ReplaceSelectionCommand.
    fn EditingDispatch(&self) -> &dyn EditingEventDispatch;
    /// inner_frame->Selection(): the drop frame's FrameSelection.
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection>;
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

/// IsEditable(*frame.GetDocument()) (drag_controller.cc:543), the drop
/// frame's Document.
fn DocumentIsEditable(editing: &dyn EditingEventDispatch) -> bool {
    let owner = editing.Document().borrow();
    let document = owner.GetDocument();
    document.IsEditableForEditing(document.Root())
}

// Source: drag_controller.cc:577-597 DispatchTextInputEventFor: the drop
// TextEvent (TextEvent::CreateForDrop with the drag's plain text unless the
// caret is richly editable) at the event target the drag caret names.
fn DispatchTextInputEventFor(
    editing: &dyn EditingEventDispatch,
    caret: &DragCaret,
    data: &DragData,
) -> DispatchEventResult {
    use interaction_event_dispatch::core::events::text_event::{TextEvent, TextEventInputType};
    let targets = editing.KeyboardTargets();
    let Some(target) = caret
        .EventTargetElement()
        .and_then(|id| targets.ResolveTarget(id))
    else {
        return DispatchEventResult::kNotCanceled;
    };
    let text = if caret.IsRichlyEditable() {
        Vec::new()
    } else {
        data.PlainText()
    };
    let mut event = TextEvent::new(
        Some(targets.WindowView()),
        &text,
        TextEventInputType::Drop,
        editing.EventClock(),
    );
    event.BaseEventMut().SetTrusted(true);
    editing.DispatchEvent(&target, EventRef::new(event))
}

// Source: drag_controller.cc:175-218 DocumentFragmentFromDragData: the
// drag's sanitized HTML, then (richly editable) an anchor for its URL, then
// its plain text at the drag caret; the bool is whether the fragment came
// from plain text (DragSourceType::kPlainTextSource).
fn DocumentFragmentFromDragData(
    editing: &dyn EditingEventDispatch,
    data: &DragData,
    caret: &DragCaret,
    move_selection: bool,
) -> Result<Option<(Rc<dyn DragFragment>, bool)>, &'static str> {
    use interaction_editing::core::editing::editing_position_context::{
        CompositionTextQuery as Q, CompositionTextResult as V,
    };
    use interaction_editing::core::editing::serializers::{
        markup_sanitization::CreateStrictlyProcessedFragmentFromMarkupWithContext,
        selection_markup::{CreateFragmentFromText, RetainedFragment},
    };
    let frame = editing.FrameSelection();
    let rich = caret.IsRichlyEditable();
    if rich || move_selection {
        if let Some((html, base)) = data.HTML() {
            let target = editing.KeyboardTargets().DocumentOwner();
            if let Some(fragment) = CreateStrictlyProcessedFragmentFromMarkupWithContext(
                frame.MarkupSanitizationHost().as_ref(),
                &target,
                &html,
                0,
                html.len(),
                &base,
            )
            .map_err(|_| "DragData HTML sanitization")?
            {
                return Ok(Some((Rc::new(fragment), false)));
            }
        }
        if rich && data.Contains("text/uri-list") {
            if let Some(url) = data.URLs().first() {
                let title = data.URLTitle();
                let label = if title.is_empty() {
                    let plain = data.PlainText();
                    if plain.is_empty() {
                        url.encode_utf16().collect()
                    } else {
                        plain
                    }
                } else {
                    title.encode_utf16().collect()
                };
                let document = editing.Document();
                let mut owner = document.borrow_mut();
                let d = owner.GetDocumentMut();
                let identity = d.RootHandle().Identity();
                let root = d.CreateDocumentFragment();
                let anchor = d.CreateElement(
                    dom::DOMNamespace::kHTML,
                    "a".into(),
                    vec![dom::persistent_document::DOMAttribute {
                        local_name: "href".into(),
                        value: url.clone(),
                        ..Default::default()
                    }],
                );
                let text = d.CreateTextUTF16(&label);
                d.AppendChild(anchor, text);
                d.AppendChild(root, anchor);
                let fragment = RetainedFragment {
                    root: d.Node(root).Id(),
                    document: document.clone(),
                    identity,
                };
                return Ok(Some((Rc::new(fragment), false)));
            }
        }
    }
    let text = data.PlainText();
    if text.is_empty() {
        return Ok(None);
    }
    let selection = caret
        .Selection()
        .ok_or("DragCaret disconnected selection")?;
    let Some(V::FragmentFromTextContext(mut context)) =
        frame.CompositionText(Q::FragmentFromTextContext(selection))
    else {
        return Err("DragData text fragment context");
    };
    context.default_paragraph_separator = editing
        .EditingOwners()
        .ime_typing
        .editor
        .DefaultParagraphSeparator();
    let fragment = CreateFragmentFromText(
        editing.Document(),
        &editing.EditorCommandMutationEmitter(),
        &context,
        &text,
    )
    .map_err(|_| "DragData text fragment")?;
    Ok(Some((Rc::new(fragment), true)))
}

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
        let f = self.SelectionFacts(context);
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
        let mut target = self.EditTarget(context, event, data)?;
        let caret = self.drag_caret.borrow().clone();
        if let Some(caret) = &caret {
            if DispatchTextInputEventFor(context.EditingDispatch(), caret.as_ref(), data)
                != DispatchEventResult::kNotCanceled {
                return Ok(true);
            }
        }
        if caret.is_some() {
            target = self.EditTarget(context, event, data)?;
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
            DocumentFragmentFromDragData(context.EditingDispatch(), data, caret.as_ref(), move_selection)?
        else {
            return Ok(false);
        };
        // inner_frame->Selection().ComputeVisibleSelectionInDomTreeDeprecated()
        // .RootEditableElement() (drag_controller.cc:669-672).
        let root = context
            .Selection()
            .VisibleSelectionRootEditableElement()
            .and_then(|id| context.EditingDispatch().KeyboardTargets().ResolveTarget(id));
        let editing = context.EditingDispatch();
        // inner_frame->GetEditor().SetLastEditCommand(DragAndDropCommand)
        // (drag_controller.cc ConcludeEditDrag).
        local_input_method_controller::BeginDragCommandGroup(editing);
        let smart_delete = context.SmartInsertDeleteEnabled();
        let smart_insert = if move_selection {
            smart_delete && self.SelectionFacts(context).word_granularity && data.CanSmartReplace()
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
        // root_editable_element's frame's EventHandler::
        // UpdateDragStateAfterEditDragIfNeeded (drag_controller.cc:762-767,
        // event_handler.cc:2495-2502): a drag source the insertion removed
        // fires dragend at the root editable element.
        if let Some(root) = &root {
            let source = self.GetDragState().drag_src.borrow().clone();
            let editing = context.EditingDispatch();
            if source.is_some_and(|source| {
                !editing
                    .KeyboardTargets()
                    .ReadNode(&source, |d, i| d.IsConnectedToDocument(i))
                    .unwrap_or(false)
            }) {
                self.GetDragState().drag_src.replace(Some(root.clone()));
            }
        }
        Ok(true)
    }
    /// The drop frame's selection facts DragIsMove and ConcludeEditDrag
    /// read (drag_controller.cc:603-765,888-900): whether the drag source is
    /// in the drop frame's Document, FrameSelection::SelectionHasFocus,
    /// its root editable element, IsRange and the word granularity of the
    /// frame's SelectionController.
    fn SelectionFacts(&self, context: &dyn DragTargetContext) -> DragSelectionFacts {
        use interaction_editing::core::editing::editing_position_context::{
            CompositionTextQuery as Q, CompositionTextResult as V,
            MouseSelectionGeometryQuery as MQ, MouseSelectionGeometryResult as MV,
        };
        let editing = context.EditingDispatch();
        let frame = editing.FrameSelection();
        frame.PrepareEditing();
        let selection = frame.Current();
        let editable = frame.VisibleSelectionRootEditableElement().is_some();
        let has_focus = context.GetTextSettings().is_some_and(|settings| {
            matches!(
                frame.CompositionText(Q::MouseSelectionGeometry {
                    query: MQ::SelectionFocus {
                        selection,
                        focused: editing.KeyboardState().borrow().focused_element.map(dom::Element::Id),
                    },
                    ui_locale: settings.ui_locale,
                }),
                Some(V::MouseSelectionGeometry(MV::Boolean(true)))
            )
        });
        let source = self.GetDragState().drag_src.borrow().clone();
        let same_document = source.as_ref().is_some_and(|source| {
            editing.KeyboardTargets().DocumentArenaId(source)
                == Some(editing.Document().borrow().GetDocument().ArenaId())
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
    /// The drop target under the event (drag_controller.cc:603-660,
    /// 785-805: the element under the mouse, its enclosing file input
    /// through UA shadow hosts, IsEditable and the drag caret at the point),
    /// None when the drop is not an edit.
    fn EditTarget(
        &self,
        context: &dyn DragTargetContext,
        event: &WebMouseEvent,
        data: &DragData,
    ) -> Result<Option<DragEditTarget>, &'static str> {
        if !data.ContainsCompatibleContent() {
            return Ok(None);
        }
        context.UpdateAllLifecyclePhasesExceptPaint()?;
        let point = event.PositionInRootFrame();
        let Some((id, inner_element)) = context.HitTestInnerNodeAt(point) else {
            return Ok(None);
        };
        let editing = context.EditingDispatch();
        let targets = editing.KeyboardTargets();
        let file = {
            let owner = editing.Document().borrow();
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
            if let Some((file, disabled, multiple)) = file {
                if let Some(element) = targets.ResolveTarget(file) {
                    return Ok(Some(DragEditTarget::FileInput {
                        element,
                        disabled,
                        multiple,
                    }));
                }
            }
        }
        let editable = {
            let owner = editing.Document().borrow();
            let d = owner.GetDocument();
            d.FindNodeById(id)
                .is_some_and(|node| d.IsEditableForEditing(node))
        };
        if !editable {
            return Ok(None);
        }
        if self.DidInitiateDrag()
            && self.SelectionFacts(context).same_document
            && context.SelectionContains(point)
        {
            return Ok(None);
        }
        let Some(caret) = DragCaret::ForViewportPoint(
            editing.FrameSelection(),
            (point.x().round() as i32, point.y().round() as i32),
        )?
        else {
            return Ok(None);
        };
        let Some(element) = targets.ResolveTarget(inner_element.unwrap_or(id)) else {
            return Ok(None);
        };
        Ok(Some(DragEditTarget::Editable { element, caret }))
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
                    match self.EditTarget(context, event, &data)? {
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
                if !handled && context.AcceptsLoadDrops() && !DocumentIsEditable(context.EditingDispatch()) {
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
                    && !DocumentIsEditable(context.EditingDispatch())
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
