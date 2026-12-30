use super::*;
use crate::embedder::focus::ValidationMessageSink;
use crate::embedder::popup::PointerDomError;
pub use crate::input_type::PendingFormEntryList;
use crate::mutation::ScriptInvocation;
use crate::mutation::{FrameHostBinding, PopupMenuClose, PopupTask};
use crate::output::FormSubmissionParameters;
use interaction_default::core::page::validation_message_client::ValidationMessageClient;
use interaction_event_dispatch::core::dom::events::event::{EventRef, EventTargetRef};
use std::sync::Arc;

/// One dispatch's activation state. Native pre-activation and completion
/// borrow the same instance, even if a listener dispatches another event.
pub struct NodeActionContext<'call, 'listener, 'frame> {
    turn: DispatchContext<'call, 'listener, 'frame>,
    native: std::cell::OnceCell<interaction_default::default_actions_unit::DefaultActions<'frame>>,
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
    // Only the built-in actions need the native host and its activation state.
    fn Native(&self) -> &interaction_default::default_actions_unit::DefaultActions<'frame> {
        self.native.get_or_init(|| {
            interaction_default::default_actions_unit::DefaultActions::new(self.turn.0.Context())
        })
    }
}

/// A synchronous input notification to the Document's popup and watcher
/// owners. The event and its target remain owned by the input turn.
pub enum PopupInput<'a> {
    Escape(&'a crate::events::KeyboardEventRef),
    MouseMove(&'a crate::input_events::web::WebMouseEvent),
    RecheckMenuTriangle,
    TrackAnchor(&'a crate::events::PointerEventRef, &'a EventTargetRef),
    DismissPopover(&'a crate::events::PointerEventRef, &'a EventTargetRef),
    DismissDialog(&'a crate::events::PointerEventRef, &'a EventTargetRef),
    Interest(&'a EventTargetRef, &'a str),
}

// Kept: control actions, popups and pending form submissions are installed together.
pub trait IDefaultActionEngine: 'static {
    fn HandlePopupInput(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        _input: PopupInput<'_>,
    ) -> Result<(), PointerDomError> {
        Ok(())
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
    fn BindValidation(&self, _sink: ValidationMessageSink) {}
    fn ShowValidation(
        &self,
        _document: u128,
        _anchor: u64,
        _message: &[u16],
        _sub_message: &[u16],
    ) {
    }
    fn HideValidation(&self, _document: u128, _anchor: u64) {}
    fn HideValidationImmediately(&self) {}
    fn DidUpdateLifecycle(&self, _id: InteractionFrameId) {}
    fn DidChangeFocusTo(&self, _id: InteractionFrameId, _focused: Option<u64>) {}
    fn DetachValidation(&self, _id: InteractionFrameId) {}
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
    ) -> Option<Rc<crate::embedder::forms::PageFormController>> {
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
        _ctx: &NodeActionContext<'_, '_, '_>,
        _node: &EventTargetRef,
        _event: &EventRef,
        _invocation: Option<&dyn ScriptInvocation>,
    ) {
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
    fn CloseMenu(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _select: u64,
        _close: PopupMenuClose,
    ) {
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

#[derive(Default)]
pub struct DefaultActionEngine {
    // Page::GetValidationMessageClient. The visible anchor can be in any frame.
    validation: ValidationMessageClient,
}
impl IDefaultActionEngine for DefaultActionEngine {
    fn HandlePopupInput(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        input: PopupInput<'_>,
    ) -> Result<(), PointerDomError> {
        let popup = turn.0.PopupLifecycle();
        match input {
            PopupInput::Escape(event) => popup.CloseWatcherEscapeKeyHandler(event),
            PopupInput::MouseMove(event) => {
                popup.AnchorElementInteractionTrackerOnMouseMoveEvent(event);
                Ok(())
            }
            PopupInput::RecheckMenuTriangle => popup.RecheckMenuTriangle(),
            PopupInput::TrackAnchor(event, target) => {
                popup.AnchorElementInteractionTrackerOnPointerEvent(target, event);
                Ok(())
            }
            PopupInput::DismissPopover(event, target) => {
                popup.HandlePopoverLightDismiss(event, target)
            }
            PopupInput::DismissDialog(event, target) => {
                popup.HandleDialogLightDismiss(event, target)
            }
            PopupInput::Interest(target, kind) => {
                popup.HandlePointerEventsForInterestFor(target, kind)
            }
        }
    }
    fn DidActivate(&self, turn: &DispatchContext<'_, '_, '_>, now: crate::events::TimeTicks) {
        turn.0.PopupLifecycle().RecordHadUserInteraction(true, now);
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

    fn BindValidation(&self, sink: ValidationMessageSink) {
        self.validation.SetSink(sink);
    }
    fn ShowValidation(&self, document: u128, anchor: u64, message: &[u16], sub_message: &[u16]) {
        self.validation
            .ShowValidationMessage(document, anchor, message, sub_message);
    }
    fn HideValidation(&self, document: u128, anchor: u64) {
        self.validation.HideValidationMessage(document, anchor);
    }
    fn HideValidationImmediately(&self) {
        self.validation.HideValidationMessageImmediately();
    }
    fn DidUpdateLifecycle(&self, _id: InteractionFrameId) {
        self.validation.UpdatePrePaint();
    }
    fn DidChangeFocusTo(&self, id: InteractionFrameId, focused: Option<u64>) {
        self.validation.DidChangeFocusTo(id, focused);
    }
    fn DetachValidation(&self, id: InteractionFrameId) {
        self.validation.FrameDetached(id);
    }
    fn ResetSelectTypeAheadForBlur(&self, ctx: &FocusContext<'_>, element: u64) {
        let state = &ctx.units.default_actions.default_action_state;
        state.ResetSelectTypeAheadForBlur(element);
        // HTMLSelectElement::DispatchBlurEvent → MenuListSelectType::DidBlur.
        state.HideNativeSelectPopupForBlur(ctx.document, element);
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
        frame
            .Dispatcher(document, None)
            .PopupLifecycle()
            .RecordHadUserInteraction(true, now);
    }
    fn InstallFormController(
        &self,
        frame: &Interaction<'static>,
        document: &InteractionDocument,
    ) -> Option<Rc<crate::embedder::forms::PageFormController>> {
        // The Document retains this controller across turns. Both handles
        // refer to the same live document and frame as the dispatch scope.
        Some(crate::embedder::forms::PageFormController::Install(
            document.clone(),
            frame.clone(),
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
        interaction_default::default_actions_unit::popup_lifecycle::InstallPopupLifecycleServices(
            ctx.document,
            ctx.id,
            ctx.services.host.clone(),
            ctx.services.scheduler.clone(),
        );
    }
    fn AttachControls(&self, ctx: AttachedFrame<'_>) {
        self.validation.AttachFrame(
            ctx.services.host.clone(),
            ctx.id,
            ctx.frame.FormControlState(),
        );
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
        frame
            .Dispatcher(document, None)
            .PopupLifecycle()
            .ApplyPopupMutation(mutation)
    }
    fn DrainPopups(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Result<(), PointerDomError> {
        frame
            .Dispatcher(document, None)
            .PopupLifecycle()
            .DrainPopupLifecycle()
    }
    fn PopupTask(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        task: PopupTask,
    ) -> Result<(), InteractionError> {
        frame
            .RunPopupTask(document, task)
            .map_err(|e| InteractionError::SourceInput(e.to_string()))
    }
    fn CloseWatchers(&self, frame: &Interaction<'_>, document: &InteractionDocument) {
        frame
            .SignalCloseWatchers(document)
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    fn Search(&self, frame: &Interaction<'_>, document: &InteractionDocument, target: u64) {
        use interaction_default::core::html::forms::html_input_element::HTMLInputElement;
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
        frame
            .Query()
            .FormValidation()
            .RefreshControlValidity(document)
    }
    fn RefreshSelect(&self, frame: &Interaction<'_>, document: &InteractionDocument, select: u64) {
        frame.RefreshSelectTextStyleAndContent(document, select)
    }
    fn FinishSelect(&self, frame: &Interaction<'_>, document: &InteractionDocument, select: u64) {
        frame.SelectFinishedParsingChildren(document, select)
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
    fn DirectoryFilesChosen(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        node: u64,
        files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    ) {
        frame.DirectoryFilesChosen(document, node, files)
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
        frame.FilesChosen(document, input, result, reader, connected)
    }
    fn ColorChooserReply(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: u64,
        reply: crate::embedder::color_chooser::ColorChooserReply,
    ) {
        frame.ColorChooserReply(document, input, reply)
    }
}
