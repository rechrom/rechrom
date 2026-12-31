//! DragController target branches, drag_controller.cc:254-875. Page supplies
//! only live DOM/FrameSelection/Editor leaves; ordering and policy stay here.
use super::super::drag_data::DragData;
use super::*;
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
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
/// The fragment a drop inserts: the retained DocumentFragment the drag data
/// produced (DragController::DocumentFragmentFromDragData).
pub type DragFragment = interaction_editing::core::editing::serializers::selection_markup::RetainedFragment;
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
// Kept: DragController sends DOM drag events through the local root's
// EventHandler (drag_controller.cc:254-307,836-875).
pub trait DragTargetRoot {
    fn HasView(&self) -> bool;
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool);
    fn AcceptsLoadDrops(&self) -> bool;
    fn LoadDroppedURL(&self, url: &str, foreground: bool);
    fn UpdateDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool;
    fn CancelDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>);
    fn PerformDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool;
}

// Kept: DocumentAtPoint may select a different LocalFrame for activation,
// files, caret geometry and editing (drag_controller.cc:274-281,599-643).
pub trait DragTargetContext {
    fn NotifyDropUserActivation(&self);
    fn ConvertFromRootFrame(&self, point: PointF) -> PointF;
    /// LocalFrameView::UpdateAllLifecyclePhasesExceptPaint for the drop
    /// frame before the edit target's hit test.
    fn UpdateAllLifecyclePhasesExceptPaint(&self) -> Result<(), &'static str>;
    /// Keep document identity across hit testing and author callbacks.
    fn HitTestInnerNodeAt(&self, point: PointF) -> Option<(dom::Node, Option<dom::Node>)>;
    /// FrameSelection::Contains(point) on the drop frame
    /// (drag_controller.cc:888-893, DragController::DragIsMove's
    /// IsCopyKeyDown / selection containment).
    fn SelectionContains(&self, point: PointF) -> bool;
    /// The drop frame's editing Settings (the UI locale its selection-focus
    /// query reads); None without Settings.
    fn GetTextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings>;
    fn SmartInsertDeleteEnabled(&self) -> bool;
    fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        data: &DragData,
    ) -> Result<bool, &'static str>;
    /// The drop frame's editing owners (inner_frame->GetEditor(),
    /// GetInputMethodController() and its event dispatch), which run the
    /// drop's DeleteSelectionCommand / ReplaceSelectionCommand.
    fn EditingDispatch(&self) -> Option<&dyn EditingEventDispatch>;
    fn DocumentTargets(&self) -> Rc<DomEventTargets>;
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
fn DocumentIsEditable(context: &dyn DragTargetContext) -> bool {
    let document = context.DocumentTargets().DocumentOwner();
    let owner = document.borrow();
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
) -> Result<Option<(Rc<DragFragment>, bool)>, &'static str> {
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
    let Some(target) = editing.ClipboardEventTarget(false) else {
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
        editing.DeleteSelectionWithInputType(smart, InputType::kDeleteByDrag)?;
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
    fragment: &DragFragment,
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
        if !self.DidInitiateDrag() {
            return false;
        }
        let Some(editing) = context.EditingDispatch() else {
            return false;
        };
        let f = self.SelectionFacts(context, editing);
        use interaction_input::public::common::input::web_input_event::WebInputEvent;
        let copy = if self.preferences.copy_with_alt {
            WebInputEvent::kAltKey
        } else {
            WebInputEvent::kControlKey
        };
        f.same_document
            && f.has_focus
            && f.editable
            && f.range
            && event.GetModifiers() & copy == 0
    }
    fn ClearDropTarget(&self, root: &dyn DragTargetRoot) {
        let previous = self.file_input_under_mouse.borrow_mut().take();
        if let Some(previous) = previous {
            root.SetCanReceiveDroppedFiles(&previous, false);
        }
        self.drag_caret.borrow_mut().take();
    }
    fn ConcludeEditDrag(
        &self,
        root: &dyn DragTargetRoot,
        context: &dyn DragTargetContext,
        event: &WebMouseEvent,
        data: &DragData,
    ) -> Result<bool, &'static str> {
        let file = self.file_input_under_mouse.borrow_mut().take();
        if let Some(file) = &file {
            root.SetCanReceiveDroppedFiles(file, false);
        }
        let mut target = self.EditTarget(context, event, data)?;
        let caret = self.drag_caret.borrow().clone();
        if let Some(caret) = &caret {
            if let Some(editing) = context.EditingDispatch() {
                if DispatchTextInputEventFor(editing, caret.as_ref(), data)
                    != DispatchEventResult::kNotCanceled {
                    return Ok(true);
                }
                target = self.EditTarget(context, event, data)?;
            }
        }
        if data.ContainsFiles() {
            if let Some(file) = file {
                return match target {
                    Some(DragEditTarget::FileInput {
                        element, disabled: false, ..
                    }) if Rc::ptr_eq(&element, &file) => context.ReceiveDroppedFiles(&file, data),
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
        let Some(editing) = context.EditingDispatch() else {
            return Ok(false);
        };
        let move_selection = self.DragIsMove(context, event);
        let Some((fragment, plain)) =
            DocumentFragmentFromDragData(editing, data, caret.as_ref(), move_selection)?
        else {
            return Ok(false);
        };
        // inner_frame->Selection().ComputeVisibleSelectionInDomTreeDeprecated()
        // .RootEditableElement() (drag_controller.cc:669-672).
        let root = editing
            .FrameSelection()
            .VisibleSelectionRootEditableElement()
            .and_then(|id| editing.KeyboardTargets().ResolveTarget(id));
        // inner_frame->GetEditor().SetLastEditCommand(DragAndDropCommand)
        // (drag_controller.cc ConcludeEditDrag).
        local_input_method_controller::BeginDragCommandGroup(editing);
        let smart_delete = context.SmartInsertDeleteEnabled();
        let smart_insert = if move_selection {
            smart_delete && self.SelectionFacts(context, editing).word_granularity && data.CanSmartReplace()
        } else {
            !plain && data.CanSmartReplace()
        };
        if move_selection && !DeleteSelectionAfterDraggingWithEvents(editing, smart_delete)? {
            return Ok(false);
        }
        if caret.SetFrameSelection(editing.FrameSelection()) {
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
    fn SelectionFacts(
        &self, context: &dyn DragTargetContext, editing: &dyn EditingEventDispatch,
    ) -> DragSelectionFacts {
        use interaction_editing::core::editing::editing_position_context::{
            CompositionTextQuery as Q, CompositionTextResult as V,
            MouseSelectionGeometryQuery as MQ, MouseSelectionGeometryResult as MV,
        };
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
        let point = context.ConvertFromRootFrame(event.PositionInRootFrame());
        let Some((hit, inner_element)) = context.HitTestInnerNodeAt(point) else {
            return Ok(None);
        };
        // A file input (including its UA shadow children) is a DOM target
        // even on a frame with no native text selection or editor.
        if data.ContainsFiles() {
            let targets = context.DocumentTargets();
            let file = {
                let document = targets.DocumentOwner();
                let owner = document.borrow();
                let d = owner.GetDocument();
                let mut node = hit.Index(d);
                let mut file = None;
                while let Some(i) = node {
                    if d.InputType(i) == Some(dom::persistent_document::DOMInputType::kFile) {
                        file = Some((
                            d.NodeHandle(i),
                            d.IsDisabledFormControl(i),
                            d.Node(i).FindAttribute("multiple").is_some(),
                        ));
                        break;
                    }
                    node = d.OwnerShadowHost(i);
                }
                file
            };
            if let Some((file, disabled, multiple)) = file {
                if let Some(element) = targets.LiveTarget(file) {
                    return Ok(Some(DragEditTarget::FileInput {
                        element,
                        disabled,
                        multiple,
                    }));
                }
            }
        }
        let Some(editing) = context.EditingDispatch() else {
            return Ok(None);
        };
        let editable = {
            let owner = editing.Document().borrow();
            let d = owner.GetDocument();
            hit.Index(d)
                .is_some_and(|node| d.IsEditableForEditing(node))
        };
        if !editable {
            return Ok(None);
        }
        if self.DidInitiateDrag()
            && self.SelectionFacts(context, editing).same_document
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
        let Some(element) = editing.KeyboardTargets().LiveTarget(inner_element.unwrap_or(hit)) else {
            return Ok(None);
        };
        Ok(Some(DragEditTarget::Editable { element, caret }))
    }
    // DragController::TryDocumentDrag (drag_controller.cc:438-466).
    // External drags have no local initiator. Internal drags retain their
    // initiating origin even if a drag handler removes the source node.
    fn DocumentUnderMouse(&self, context: &dyn DragTargetContext) -> Option<dom::Node> {
        context.DocumentTargets().ReadDocument(|document| {
            if let Some(origin) = self.drag_initiator.borrow().as_ref() {
                if !document.SecurityContext().Origin().CanAccess(origin.as_ref()) {
                    return None;
                }
            }
            Some(document.RootHandle())
        })
    }

    fn DragExited(&self, root: &dyn DragTargetRoot, event: &WebMouseEvent, transfer: &Rc<DataTransfer>) {
        self.document_under_mouse.set(None);
        if root.HasView() {
            root.CancelDragAndDrop(event, transfer);
        }
        self.ClearDropTarget(root);
        self.target_data.borrow_mut().take();
        self.document_is_handling_drag.set(false);
    }

    pub fn HandleTargetDrag(
        &self,
        root: &dyn DragTargetRoot,
        destination: Option<&dyn DragTargetContext>,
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
        let document = destination.and_then(|frame| self.DocumentUnderMouse(frame));
        let same_document = document.is_some() && self.document_under_mouse.get() == document;
        let policy = if same_document && matches!(action, DragTargetAction::Drop { .. }) {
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
                if self.document_under_mouse.replace(document) != document {
                    self.ClearDropTarget(root);
                }
                let Some(context) = destination.filter(|_| document.is_some()) else {
                    self.document_is_handling_drag.set(false);
                    return Ok(DragTargetOperation::default());
                };
                let mut handled = root.UpdateDragAndDrop(event, &transfer.0);
                // A dragenter handler can spin a nested event loop and deliver
                // DragExited. Do not revive that document on the outer return.
                if self.document_under_mouse.get() != document {
                    return Ok(DragTargetOperation::default());
                }
                let mut operation = DragOperation::None;
                if handled {
                    self.ClearDropTarget(root);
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
                            self.ClearDropTarget(root);
                            let allowed = !disabled
                                && if multiple {
                                    data.NumberOfFiles() > 0
                                } else {
                                    data.NumberOfFiles() == 1
                                };
                            root.SetCanReceiveDroppedFiles(&element, allowed);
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
                            self.ClearDropTarget(root);
                            self.drag_caret.replace(Some(caret));
                            handled = true;
                            operation = if self.DragIsMove(context, event) {
                                DragOperation::Move
                            } else {
                                DragOperation::Copy
                            };
                        }
                        None => self.ClearDropTarget(root),
                    }
                }
                self.document_is_handling_drag.set(handled);
                if !handled && root.AcceptsLoadDrops() && !DocumentIsEditable(context) {
                    operation = data.OperationForLoad(self.DidInitiateDrag());
                }
                Ok(DragTargetOperation {
                    operation,
                    document_is_handling_drag: handled,
                })
            }
            DragTargetAction::Leave => {
                self.DragExited(root, event, &transfer.0);
                Ok(DragTargetOperation::default())
            }
            DragTargetAction::Drop { operation } => {
                let Some(context) = destination.filter(|_| same_document) else {
                    // Never deliver a readable transfer to a stale target
                    // after its frame navigated or disappeared.
                    self.DragExited(root, event, &transfer.0);
                    return Ok(DragTargetOperation::default());
                };
                context.NotifyDropUserActivation();
                let handled = if root.HasView() && self.document_is_handling_drag.get() {
                    transfer.0.SetDestinationOperation(*operation);
                    root.PerformDragAndDrop(event, &transfer.0)
                } else {
                    false
                };
                let result = if handled {
                    Ok(true)
                } else {
                    self.ConcludeEditDrag(root, context, event, &data)
                };
                if matches!(result, Ok(false))
                    && root.AcceptsLoadDrops()
                    && !DocumentIsEditable(context)
                    && data.OperationForLoad(self.DidInitiateDrag()) != DragOperation::None
                {
                    for (index, url) in data.URLs().iter().enumerate() {
                        root.LoadDroppedURL(url, index == 0);
                    }
                }
                self.ClearDropTarget(root);
                self.target_data.borrow_mut().take();
                self.document_is_handling_drag.set(false);
                self.document_under_mouse.set(None);
                result.map(|_| DragTargetOperation::default())
            }
        }
    }
}

