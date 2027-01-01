use super::*;
use crate::default_actions_unit::file_selection::FileSelection;
use interaction_default::core::html::forms::html_input_element::HTMLInputElement;
use crate::embedder::popup::{PointerDomError, PopupMenuRequest};
use interaction_default::popup::NativeCloseWatcher;
use crate::embedder::validation::{ValidationMessageFrame, ValidationMessageSink, ValidationMessageSource};
use interaction_event_dispatch::core::dom::events::event_target::EventTarget;
pub use crate::input_type::PendingFormEntryList;
use crate::mutation::ScriptInvocation;
use crate::mutation::{FrameHostBinding, PopupMenuClose, PopupTask};
use crate::output::FormSubmissionParameters;
use interaction_event_dispatch::core::dom::events::event::{EventRef, EventTargetRef};
use std::sync::Arc;

/// One dispatch's borrowed frame context. EventDispatcher carries the
/// activation result across listeners, including nested dispatches.
pub struct NodeActionContext<'call, 'listener, 'frame> {
    turn: DispatchContext<'call, 'listener, 'frame>,
    native: std::cell::OnceCell<interaction_default::default_actions_unit::DefaultActions<'call>>,
}

impl<'call, 'listener, 'frame> NodeActionContext<'call, 'listener, 'frame> {
    pub(crate) fn new(
        dispatcher: &'call crate::event_dispatcher::EventDispatcher<'listener, 'frame>,
    ) -> Self {
        Self {
            turn: DispatchContext(dispatcher),
            native: Default::default(),
        }
    }
    pub fn Document(&self) -> &InteractionDocument {
        self.turn.Document()
    }
    /// An element-specific override can explicitly delegate to Node.
    pub fn DocumentDefaultEventHandler(&self, node: &EventTargetRef, event: &EventRef) {
        if let Some(id) = crate::event_dispatch_unit::dom_event::HostTargetId(node) {
            self.turn.0.RunDocumentDefault(id, event);
        }
    }
    // Only the built-in actions need the native host and its activation state.
    fn Native(&self) -> &interaction_default::default_actions_unit::DefaultActions<'call> {
        self.native.get_or_init(|| {
            interaction_default::default_actions_unit::DefaultActions::new(self.turn.0.Context())
        })
    }
}

/// The default action owner binds the validation client to the current
/// document. The caller schedules focus and pre-paint notifications.
pub enum ValidationInput<'a> {
    Bind(ValidationMessageSink),
    Attach(AttachedFrame<'a>),
    Detach(InteractionFrameId),
    Show { document: u128, anchor: u64, message: &'a [u16], sub_message: &'a [u16] },
    Hide { document: u128, anchor: u64 },
    HideImmediately,
    Focus(InteractionFrameId, Option<u64>),
    PrePaint,
}

// Kept: control actions, popups and pending form submissions are installed together.
pub trait IDefaultActionEngine: 'static {
    fn HandlePopupInput(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        input: PopupInput<'_>,
    ) -> Result<(), PointerDomError> {
        match input {
            PopupInput::InvokeScriptCloseWatcher { .. } => Err(PointerDomError::MissingLifecycleService),
            _ => Ok(()),
        }
    }
    fn DidActivate(&self, _turn: &DispatchContext<'_, '_, '_>, _now: crate::events::TimeTicks) {}
    fn SelectAllSelectControl(&self, _turn: &DispatchContext<'_, '_, '_>, _node: u64) -> bool {
        false
    }
    fn ControlToolTip(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _id: u64,
    ) -> Option<String> {
        None
    }
    fn CreateScriptCloseWatcher(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        _host_id: u64,
        _target: Rc<EventTarget>,
        _aborted: bool,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
        Err(PointerDomError::MissingLifecycleService)
    }
    fn CreateFrame(&self) -> FrameDefaultActions {
        FrameDefaultActions::default()
    }
    /// Called only for an installed validation client. The client retains
    /// the live control source for the lifetime of this document binding.
    fn ValidationSource(&self, frame: &Interaction<'_>) -> Rc<dyn ValidationMessageSource> {
        frame.FormControlState()
    }
    fn ApplyValidation(&self, _input: ValidationInput<'_>) {}
    fn ResetSelectTypeAheadForBlur(&self, _ctx: &FocusContext<'_>, _element: u64) {}
    fn StopSelectAutoscroll(&self, _turn: &DispatchContext<'_, '_, '_>, _node: u64) {}
    fn ControlChange(&self, _turn: &DispatchContext<'_, '_, '_>, _target: u64) {}
    fn RecordUserInteraction(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _now: crate::events::TimeTicks,
    ) {
    }
    fn InstallFormController(
        &self,
        _frame: &Interaction<'static>,
        _document: &InteractionDocument,
    ) -> Option<Rc<dyn IFormHistoryController>> {
        None
    }
    fn IsHTMLSelectElement(
        &self,
        _ctx: &NodeActionContext<'_, '_, '_>,
        _node: &EventTargetRef,
    ) -> bool {
        false
    }
    fn HasActivationBehavior(
        &self,
        _ctx: &NodeActionContext<'_, '_, '_>,
        _node: &EventTargetRef,
    ) -> bool {
        false
    }
    fn LegacyPreActivationBehavior(
        &self,
        _ctx: &NodeActionContext<'_, '_, '_>,
        _node: &EventTargetRef,
        _event: &EventRef,
    ) -> Option<EventDispatchHandlingStateRef> {
        None
    }
    fn RunActivationBehavior(
        &self,
        _ctx: &NodeActionContext<'_, '_, '_>,
        _node: &EventTargetRef,
        _event: &EventRef,
        _state: Option<&EventDispatchHandlingStateRef>,
    ) {
    }
    fn DefaultEventHandler(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        node: &EventTargetRef,
        event: &EventRef,
        _invocation: Option<&dyn ScriptInvocation>,
    ) {
        ctx.DocumentDefaultEventHandler(node, event);
    }
    fn DispatchInputFocusIn(
        &self,
        _ctx: &NodeActionContext<'_, '_, '_>,
        _target: u64,
        _related_target: Option<u64>,
        _focus_type: FocusType,
    ) {
    }

    fn BindDocument(&self, _frame: &Interaction<'_>, _document: &InteractionDocument) {}
    fn Attach(&self, _ctx: AttachedFrame<'_>) {}
    fn AttachControls(&self, _ctx: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn ApplyPopup(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, PointerDomError> {
        Ok(false)
    }
    fn DrainPopups(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
    ) -> Result<(), PointerDomError> {
        Ok(())
    }
    fn RunScheduledAction(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _handle: crate::mutation::FrameTaskHandle,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn PopupTask(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _task: PopupTask,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn CloseWatchers(&self, _frame: &Interaction<'_>, _document: &InteractionDocument) {}
    fn Search(&self, _frame: &Interaction<'_>, _document: &InteractionDocument, _target: u64) {}
    fn CompleteForms(&self, _frame: &Interaction<'_>, _document: &InteractionDocument) {}
    fn FinishForm(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _pending: PendingFormEntryList,
        _parameters: FormSubmissionParameters,
    ) {
    }
    fn RefreshValidity(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
    ) -> Result<(), crate::forms::ValidationRequired> {
        Ok(())
    }
    fn RefreshSelect(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _select: u64,
    ) {
    }
    fn FinishSelect(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _select: u64,
    ) {
    }
    fn UpdateSelectPopup(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _previous: &PopupMenuRequest,
    ) -> Option<PopupMenuRequest> {
        None
    }
    fn CloseMenu(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _select: u64,
        _close: PopupMenuClose,
    ) {
    }
    fn ShowPicker(&self, _turn: &DispatchContext<'_, '_, '_>, _input: u64) {}
    fn ReceiveDroppedFiles(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        _node: u64,
        _files: &[Arc<fileapi::File>],
    ) -> Result<bool, &'static str> {
        Ok(false)
    }
    fn DirectoryFilesChosen(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _node: u64,
        _files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    ) {
    }
    fn FilesChosen(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _input: u64,
        _result: Option<crate::embedder::file_chooser::FileChooserResult>,
        _reader: Option<&Arc<dyn fileapi::NativeFileReader>>,
        _connected: bool,
    ) {
    }
    fn ColorChooserReply(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _input: u64,
        _reply: crate::embedder::color_chooser::ColorChooserReply,
    ) {
    }
}

impl IDefaultActionEngine for DefaultActionEngine {
    fn HandlePopupInput(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        input: PopupInput<'_>,
    ) -> Result<(), PointerDomError> {
        self.Popup().HandleInput(&turn.0.PopupContext(), input)
    }
    fn DidActivate(&self, turn: &DispatchContext<'_, '_, '_>, now: crate::events::TimeTicks) {
        self.Popup().RecordUserInteraction(&turn.0.PopupContext(), now);
    }
    fn SelectAllSelectControl(&self, turn: &DispatchContext<'_, '_, '_>, node: u64) -> bool {
        crate::default_actions_unit::input_type::SelectAllSelectControl(&turn.0.Context(), node)
    }
    fn ControlToolTip(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<String> {
        let control = {
            let owner = document.borrow();
            let tree = owner.GetDocument();
            let mut index = tree.FindNodeById(id)?;
            if tree.Node(index).IsHTMLElement("option")
                || tree.Node(index).IsHTMLElement("optgroup")
            {
                loop {
                    index = tree.Node(index).Parent()?;
                    if tree.Node(index).IsHTMLElement("select") {
                        break;
                    }
                }
            }
            let node = tree.Node(index);
            if !(node.IsHTMLElement("input")
                || node.IsHTMLElement("textarea")
                || node.IsHTMLElement("select"))
            {
                return None;
            }
            if tree.InputType(index) == Some(dom::DOMInputType::kFile) {
                let files = tree
                    .InputFiles(index)
                    .expect("file input retains canonical FileList");
                return Some(if files.IsEmpty() {
                    tree.InputFileNoFileLabel(index)
                        .unwrap_or_else(|| tree.FileInputStatusText(index))
                        .to_owned()
                } else {
                    (0..files.length())
                        .map(|index| files.item(index).expect("admitted file").name().to_owned())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
            }
            if (node.IsHTMLElement("textarea") && node.FindAttribute("novalidate").is_some())
                || tree
                    .FormOwner(index)
                    .is_some_and(|form| tree.Node(form).FindAttribute("novalidate").is_some())
            {
                return None;
            }
            tree.Node(index).Id()
        };
        let validation =
            interaction_default::default_actions_unit::form_validation::ControlValidity(
                document,
                &frame.FormControlState(),
                control,
            )
            .unwrap_or_else(|error| {
                std::panic::panic_any(InteractionError::SourceInput(format!(
                    "default tooltip: {error:?}"
                )))
            });
        Some(String::from_utf16_lossy(&validation.message))
    }

    fn CreateScriptCloseWatcher(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        host_id: u64,
        target: Rc<EventTarget>,
        aborted: bool,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
        self.Popup().CreateScriptCloseWatcher(&turn.0.PopupContext(), host_id, target, aborted)
    }
    fn CreateFrame(&self) -> FrameDefaultActions {
        FrameDefaultActions::new(Some(self))
    }
    fn ApplyValidation(&self, input: ValidationInput<'_>) {
        let client = self.Validation();
        match input {
            ValidationInput::Bind(sink) => client.SetSink(sink),
            ValidationInput::Attach(ctx) => {
                // Release the document borrow before any reentrant callback.
                let document = ctx.document.borrow().GetDocument().RootHandle();
                client.AttachFrame(ValidationMessageFrame {
                    binding: ctx.services.Binding(ctx.id),
                    document,
                    controls: self.ValidationSource(ctx.frame),
                });
            }
            ValidationInput::Detach(frame) => client.FrameDetached(frame),
            ValidationInput::Show { document, anchor, message, sub_message } => {
                client.ShowValidationMessage(document, anchor, message, sub_message)
            }
            ValidationInput::Hide { document, anchor } => client.HideValidationMessage(document, anchor),
            ValidationInput::HideImmediately => client.HideValidationMessageImmediately(),
            ValidationInput::Focus(frame, node) => client.DidChangeFocusTo(frame, node),
            ValidationInput::PrePaint => client.UpdatePrePaint(),
        }
    }
    fn ResetSelectTypeAheadForBlur(&self, ctx: &FocusContext<'_>, element: u64) {
        let state = ctx.units.FormControls();
        self.SelectControl().DidBlur(&state.select_controls, ctx.document, element);
    }
    fn StopSelectAutoscroll(&self, turn: &DispatchContext<'_, '_, '_>, node: u64) {
        crate::default_actions_unit::input_type::StopSelectControlAutoscroll(
            &turn.0.Context(),
            node,
        );
    }
    fn ControlChange(&self, turn: &DispatchContext<'_, '_, '_>, target: u64) {
        turn.0.Context().DispatchChangeEvent(target);
    }
    fn RecordUserInteraction(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        now: crate::events::TimeTicks,
    ) {
        self.Popup().RecordUserInteraction(&frame.Dispatcher(document, None).PopupContext(), now);
    }
    fn InstallFormController(
        &self,
        frame: &Interaction<'static>,
        document: &InteractionDocument,
    ) -> Option<Rc<dyn IFormHistoryController>> {
        // The Document retains this controller across turns. Both handles
        // refer to the same live document and frame as the dispatch scope.
        Some(crate::default_actions_unit::form_controller::Install(
            self.FormHistory(), document, frame,
        ))
    }
    fn IsHTMLSelectElement(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        node: &EventTargetRef,
    ) -> bool {
        ctx.Native().IsHTMLSelectElement(node)
    }
    fn HasActivationBehavior(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        node: &EventTargetRef,
    ) -> bool {
        ctx.Native().HasActivationBehavior(node)
    }
    fn LegacyPreActivationBehavior(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        node: &EventTargetRef,
        event: &EventRef,
    ) -> Option<EventDispatchHandlingStateRef> {
        ctx.Native().LegacyPreActivationBehavior(node, event)
    }
    fn RunActivationBehavior(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        node: &EventTargetRef,
        event: &EventRef,
        state: Option<&EventDispatchHandlingStateRef>,
    ) {
        ctx.Native().RunActivationBehavior(node, event, state)
    }
    fn DefaultEventHandler(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        node: &EventTargetRef,
        event: &EventRef,
        invocation: Option<&dyn ScriptInvocation>,
    ) {
        ctx.Native().DefaultEventHandler(node, event, invocation)
    }
    fn DispatchInputFocusIn(
        &self,
        ctx: &NodeActionContext<'_, '_, '_>,
        target: u64,
        related_target: Option<u64>,
        focus_type: FocusType,
    ) {
        ctx.Native()
            .DispatchInputFocusIn(target, related_target, focus_type)
    }

    fn BindDocument(&self, frame: &Interaction<'_>, document: &InteractionDocument) {
        frame.BindDocumentDefaultActions(document);
    }
    fn Attach(&self, ctx: AttachedFrame<'_>) {
        interaction_default::action_tasks::DocumentTasks::Install(
            ctx.document,
            FrameHostBinding { frame: ctx.id, host: ctx.services.host.clone() },
            ctx.services.scheduler.clone(),
        );
    }
    fn AttachControls(&self, ctx: AttachedFrame<'_>) {
        ctx.frame.BindSelectControls(
            ctx.document,
            FrameHostBinding {
                frame: ctx.id,
                host: ctx.services.host.clone(),
            },
        );
    }
    fn ApplyPopup(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, PointerDomError> {
        self.Popup().ApplyMutation(&frame.Dispatcher(document, None).PopupContext(), mutation)
    }
    fn DrainPopups(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Result<(), PointerDomError> {
        self.Popup().Drain(&frame.Dispatcher(document, None).PopupContext())
    }
    fn RunScheduledAction(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        handle: crate::mutation::FrameTaskHandle,
    ) -> Result<(), InteractionError> {
        use interaction_default::action_tasks::{DefaultActionTask, DocumentTasks};
        // Take before invoking script. A cancelled or reentered handle is empty.
        match DocumentTasks::Get(document).and_then(|tasks| tasks.Take(handle)) {
            Some(DefaultActionTask::Popup(task)) => self.PopupTask(frame, document, task),
            Some(DefaultActionTask::SpinButtonRepeatingTimer { spin }) => {
                let dispatcher = frame.Dispatcher(document, None);
                let context = dispatcher.Context();
                self.SpinButton().RepeatingTimerFired(
                    &context.SpinInput(), spin, SpinButtonTimer(handle.0),
                );
                Ok(())
            }
            None => Ok(()),
        }
    }
    fn PopupTask(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        task: PopupTask,
    ) -> Result<(), InteractionError> {
        self.Popup().RunTask(&frame.Dispatcher(document, None).PopupContext(), task)
            .map_err(|e| InteractionError::SourceInput(e.to_string()))
    }
    fn CloseWatchers(&self, frame: &Interaction<'_>, document: &InteractionDocument) {
        self.Popup().SignalCloseWatchers(&frame.Dispatcher(document, None).PopupContext())
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    fn Search(&self, frame: &Interaction<'_>, document: &InteractionDocument, target: u64) {
        let dispatcher = frame.Dispatcher(document, None);
        HTMLInputElement::new(dispatcher.Context(), target).OnSearch();
    }
    fn CompleteForms(&self, frame: &Interaction<'_>, document: &InteractionDocument) {
        frame.ResumePendingSubmissions(document)
    }
    fn FinishForm(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        pending: PendingFormEntryList,
        parameters: FormSubmissionParameters,
    ) {
        frame.SubmitEntryList(document, pending, parameters)
    }
    fn RefreshValidity(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Result<(), crate::forms::ValidationRequired> {
        interaction_default::default_actions_unit::form_validation::RefreshControlValidity(
            document, &frame.FormControlState(),
        )
    }
    fn RefreshSelect(&self, frame: &Interaction<'_>, document: &InteractionDocument, select: u64) {
        frame.RefreshSelectTextStyleAndContent(document, select)
    }
    fn FinishSelect(&self, frame: &Interaction<'_>, document: &InteractionDocument, select: u64) {
        frame.SelectFinishedParsingChildren(document, select)
    }
    fn UpdateSelectPopup(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        previous: &PopupMenuRequest,
    ) -> Option<PopupMenuRequest> {
        let dispatcher = frame.Dispatcher(document, None);
        let context = dispatcher.Context();
        self.SelectControl().UpdatePopup(&context.SelectInput(previous.select), previous)
    }
    fn CloseMenu(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        select: u64,
        close: PopupMenuClose,
    ) {
        frame.SelectPopupMenuDidClose(document, select, close)
    }
    fn ShowPicker(&self, turn: &DispatchContext<'_, '_, '_>, input: u64) {
        let element = HTMLInputElement::new(turn.0.Context(), input);
        element.CreateInputTypeView().OpenPopupView();
    }
    fn ReceiveDroppedFiles(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        node: u64,
        files: &[Arc<fileapi::File>],
    ) -> Result<bool, &'static str> {
        let input = FileSelection { dispatcher: turn.0, node };
        self.Picker().ReceiveDroppedFiles(&input, files)
    }
    fn DirectoryFilesChosen(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        node: u64,
        files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    ) {
        let _emit_state = frame.ExitGuard();
        let input = FileSelection {
            dispatcher: &frame.Dispatcher(document, None),
            node,
        };
        if input.CanReceiveDirectory() {
            self.Picker().Complete(PickerReply::Directory { input: &input, files });
        }
    }
    fn FilesChosen(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: u64,
        result: Option<crate::embedder::file_chooser::FileChooserResult>,
        reader: Option<&Arc<dyn fileapi::NativeFileReader>>,
        connected: bool,
    ) {
        let _emit_state = frame.ExitGuard();
        let input = FileSelection {
            dispatcher: &frame.Dispatcher(document, None),
            node: input,
        };
        if input.CanReceiveFiles() {
            self.Picker().Complete(PickerReply::Files {
                input: &input,
                result,
                reader,
                connected,
            });
        }
    }
    fn ColorChooserReply(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: u64,
        reply: crate::embedder::color_chooser::ColorChooserReply,
    ) {
        let _emit_state = frame.ExitGuard();
        let dispatcher = frame.Dispatcher(document, None);
        let element = HTMLInputElement::new(dispatcher.Context(), input);
        self.Picker().Complete(PickerReply::Color { input: &element, reply });
    }
}
