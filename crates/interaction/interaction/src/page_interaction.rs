//! The frame's synchronous input and service bindings. Listener scopes
//! share the same frame units, including during nested dispatch.
use std::rc::Rc;
use crate::mutation::{InteractionBinding, InteractionMutation, TurnScope};
use crate::native_interaction::InteractionError;
use crate::frame_aligned_input_queue::{BorrowedInputPacket, OwnedInputPacket};
use crate::input_event::InputEvent;
use crate::interaction_contract::{InteractionDocument, InteractionResult};
use crate::event_handling_unit::event_handler_binding::PageEventHandlerSource;
use crate::frame::{Interaction, InteractionFragmentSource};

use crate::embedder::popup::PointerDomError;
use crate::event_dispatcher::EventDispatcher;
use crate::frame::TextInputState;
use crate::input_type::{InputTypeContext, PendingFormEntryList};
use crate::interaction_contract::FormSubmissionParameters;
use interaction_event_dispatch::core::dom::events::{
    event::EventRef, event_dispatch_result::DispatchEventResult,
};
use interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries;

/// Shared Document, Window and lifecycle code reaches the installed units
/// through these entries. Keep one immutable table for all frames. The
/// frame and listener turn are borrowed at the call, never stored here.
pub(crate) struct FrameOperations {
    bind: fn(&Interaction<'_>, InteractionBinding) -> bool,
    pub(crate) apply: fn(
        &Interaction<'_>, InteractionMutation<'_>, TurnScope<'_>,
    ) -> Result<InteractionResult, InteractionError>,
    pub(crate) dispatch: fn(
        &Interaction<'_>, EventRef, u64, &InteractionDocument,
    ) -> DispatchEventResult,
    pub(crate) default_actions: for<'frame> fn(
        &EventDispatcher<'_, 'frame>,
    ) -> InputTypeContext<'frame>,
    pub(crate) apply_popup: fn(
        &Interaction<'_>, &InteractionDocument, &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, PointerDomError>,
    pub(crate) drain_popups: fn(&Interaction<'_>, &InteractionDocument) -> Result<(), PointerDomError>,
    pub(crate) complete_forms: fn(&Interaction<'_>, &InteractionDocument),
    pub(crate) finish_form: fn(
        &Interaction<'_>, &InteractionDocument, PendingFormEntryList, FormSubmissionParameters,
    ),
    pub(crate) refresh_validity: fn(
        &Interaction<'_>, &InteractionDocument,
    ) -> Result<(), crate::forms::ValidationRequired>,
    pub(crate) text_input: fn(&Interaction<'_>, &InteractionDocument) -> Option<TextInputState>,
    pub(crate) editing_positions: fn(&Interaction<'_>) -> Rc<dyn ResidentEditingPositionQueries>,
    pub(crate) update_appearance: fn(&Interaction<'_>, bool) -> bool,
}

impl FrameOperations {
    pub(crate) const FULL: Self = Self {
        bind: |frame, binding| frame.BindService(binding),
        apply: |frame, mutation, turn| frame.DispatchMutation(mutation, turn),
        dispatch: |frame, event, target, document| frame.DispatchBindingEvent(event, target, document),
        default_actions: |dispatcher| dispatcher.DefaultActionContext(),
        apply_popup: |frame, document, mutation| {
            frame.Dispatcher(document, None).PopupLifecycle().ApplyPopupMutation(mutation)
        },
        drain_popups: |frame, document| {
            frame.Dispatcher(document, None).PopupLifecycle().DrainPopupLifecycle()
        },
        complete_forms: |frame, document| frame.ResumePendingSubmissions(document),
        finish_form: |frame, document, pending, parameters| {
            frame.SubmitEntryList(document, pending, parameters)
        },
        refresh_validity: |frame, document| frame.Query().FormValidation().RefreshControlValidity(document),
        text_input: |frame, document| frame.ReadTextInputState(document),
        editing_positions: |frame| frame.units.editing.clone(),
        update_appearance: |frame, restart| frame.UpdateAppearance(restart),
    };
}

impl<'listener> Interaction<'listener> {
    /// HTMLFormElement submissions this frame prepared that wait for the
    /// lifecycle (`InteractionEngine::CompleteFormSubmissions`).
    pub(crate) fn HasPendingFormSubmissions(&self) -> bool {
        !self.units.pending_form_submissions.borrow().is_empty()
    }
    /// The frame's posted task bodies (`InteractionMutation::RunTask`).
    pub(crate) fn Tasks(&self) -> &Rc<crate::frame_tasks::FrameTaskQueue> {
        &self.units.tasks
    }
    /// PostCancellableTask(*frame_scheduler->GetTaskRunner(task_type), ...)
    /// (post_cancellable_task.h) for a task the frame's owner posts in this
    /// frame, as Frame::ScheduleFormSubmission does (frame.cc:639-668): the
    /// body waits in the frame's task queue under the handle the frame's
    /// FrameScheduler returned and runs back through
    /// `InteractionMutation::RunTask`. Fails once the frame left its Page.
    pub fn PostCancellableTask(
        &self,
        task_type: crate::frame_host::FrameTaskType,
        task: Box<dyn FnOnce()>,
        delay: std::time::Duration,
    ) -> std::io::Result<crate::frame_host::FrameTaskHandle> {
        let detached = || std::io::Error::other("frame task runner: the frame is not attached");
        let frame = self.FrameHost().ok_or_else(detached)?.frame;
        let clients = self.FrameClients().ok_or_else(detached)?;
        clients
            .scheduler
            .PostTask(frame, task_type, crate::frame_host::FrameTask::Closure(task), delay)
    }
    /// Document::ClearFocusedElementIfNeeded (document.cc:3207-3214), which
    /// LocalFrameView::UpdateStyleAndLayout runs once all layout is finished
    /// (local_frame_view.cc:3510-3514): a focused element that stopped
    /// being focusable (display:none, visibility, inert, disabled) starts
    /// the Document's one-shot clear_focused_element_timer_ on its
    /// kInternalUserInteraction task runner, unless it is already active.
    pub(crate) fn ClearFocusedElementIfNeeded(&self) {
        let focus = &self.units.focus;
        if focus.clear_focused_element_timer.get().is_some() {
            return;
        }
        let Some(document_focus) = focus.DocumentFocus() else {
            return;
        };
        if !document_focus.FocusedElementIsUnfocusableWithoutUpdate() {
            return;
        }
        let (Some(host), Some(clients)) = (self.FrameHost(), self.FrameClients()) else {
            return;
        };
        if let Ok(handle) = clients.scheduler.PostTask(
            host.frame,
            crate::frame_host::FrameTaskType::InternalUserInteraction,
            crate::frame_host::FrameTask::ClearFocusedElementTimer,
            std::time::Duration::ZERO,
        ) {
            focus.clear_focused_element_timer.set(Some(handle));
        }
    }
    /// Document::ClearFocusedElementTimerFired (document.cc:3216-3221):
    /// UpdateStyleAndLayoutTree, then focused_element_->blur() when the
    /// focused element is still not focusable (Element::blur, the same entry
    /// as script's blur(), in this task's ScriptState).
    fn ClearFocusedElementTimerFired(&self, document: &InteractionDocument) {
        let focus = &self.units.focus;
        focus.clear_focused_element_timer.set(None);
        let Some(document_focus) = focus.DocumentFocus() else {
            return;
        };
        if let Some(focused) = document_focus.UnfocusableFocusedElement() {
            self.FocusElementFromScript(document, focused, false);
        }
    }
    /// TaskHandle::Cancel of a task posted with [`Self::PostCancellableTask`].
    pub fn CancelTask(&self, handle: crate::frame_host::FrameTaskHandle) {
        let (Some(host), Some(clients)) = (self.FrameHost(), self.FrameClients()) else {
            self.units.tasks.Take(handle);
            return;
        };
        clients.scheduler.CancelTask(host.frame, handle);
    }
    /// The document bind of an `Interaction` that no `InteractionEngine`
    /// owns (the standalone `script_runner::window_interaction::
    /// WindowInteraction::Install`): the same unit steps, in the same order, as
    /// `InteractionEngine::DidBindDocument`. A Page frame never calls this;
    /// its engine fans the bind out.
    pub fn BindDocumentInputLifecycle(&self, document: &InteractionDocument) {
        self.FrameEditing().DidBindDocument();
        self.ClearEventHandler();
        self.ClearRetainedWheelTarget();
        self.DidBindDocumentFocus();
        self.BindDocumentDefaultActions(document);
        self.BindDocumentOutput(document);
        self.ObserveDocument(document);
    }

    /// ◆ EventHandlingUnit's part of a document bind: EventHandler::Clear
    /// (event_handler.cc:327-347), including its hover, cursor-update and
    /// active-interval timers (event_handler.cc:328-330).
    pub(crate) fn ClearEventHandler(&self) {
        self.ClearEventHandlerState();
        self.units.event_handling.StopTimers();
    }

    /// The input door: one outside input of this frame (see
    /// [`InteractionMutation`], each variant citing its Blink call), applied
    /// synchronously in this scope's listener turn. Outputs leave through the
    /// frame's emitter before this returns; the result is the input's
    /// dispatch result (default for a state change).
    #[inline]
    pub fn Apply(
        &self,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<InteractionResult, InteractionError> {
        (self.units.operations.apply)(self, mutation, turn)
    }

    pub(crate) fn DispatchMutation<'frame>(
        &self,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'frame>,
    ) -> Result<InteractionResult, InteractionError> {
        // Dispatch never starts inside a borrowed FrameView (Blink's
        // EventDispatchForbiddenScope around view reads).
        crate::frame_host::AssertNoFrameViewOpen("Interaction::Apply");
        let TurnScope {
            document,
            fragments,
            script,
        } = turn;
        // A turn lending a script runtime runs its listeners in it (the
        // frame's Window listeners enter each listener's own ScriptState).
        if let Some(script) = script {
            let scoped = self.WithScriptInvocation(script);
            return scoped.DispatchMutation(
                mutation,
                TurnScope {
                    document,
                    fragments,
                    script: None,
                },
            );
        }
        let done = |()| InteractionResult::default();
        let source_error = |error: String| InteractionError::SourceInput(error);
        match mutation {
            InteractionMutation::SignalCloseWatchers => {
                self.SignalCloseWatchers(document).unwrap_or_else(|error| std::panic::panic_any(error));
                Ok(InteractionResult::default())
            }
            InteractionMutation::Input { input, packet } => {
                let fragments = fragments.ok_or_else(|| {
                    InteractionError::SourceInput("input needs the frame's fragments".into())
                })?;
                match packet {
                    Some(packet) => self.TryDispatchPacket(input, document, fragments, packet),
                    None => self.TryDispatch(input, document, fragments),
                }
            }
            InteractionMutation::RecomputeMouseHoverState => {
                let fragments = fragments.ok_or_else(|| {
                    InteractionError::SourceInput("hover needs the frame's fragments".into())
                })?;
                self.RecomputeMouseHoverState(document, fragments).map(done)
            }
            InteractionMutation::EventHandlerTimer(task) => self.RunEventHandlerTimer(task).map(done),
            InteractionMutation::ScrollbarTimer(task) => self
                .RunScrollbarTimerTask(task)
                .map(done)
                .map_err(|error| source_error(error.to_string())),
            InteractionMutation::PopupTask(task) => self
                .RunPopupTask(document, task)
                .map(done)
                .map_err(|error| source_error(error.to_string())),
            InteractionMutation::SelectionHandle(edit) => {
                use crate::mutation::SelectionEdit;
                if let Some(selection) = self.FrameSelectionOwner() {
                    match edit {
                        SelectionEdit::SelectBetween { base, extent } =>
                            selection.MoveRangeSelection(base, extent),
                        SelectionEdit::MoveExtent(point) => selection.MoveRangeSelectionExtent(point),
                        SelectionEdit::MoveCaret(point) => selection.MoveCaretSelection(point),
                    }
                }
                Ok(InteractionResult::default())
            }
            InteractionMutation::SelectionAutoscroll(now) => self
                .AnimateSelectionAutoscroll(document, now)
                .map(done)
                .map_err(source_error),
            InteractionMutation::DirectoryFilesChosen { node, files } => {
                self.DirectoryFilesChosen(document, node, files);
                Ok(InteractionResult::default())
            }
            InteractionMutation::FilesChosen {
                input,
                result,
                reader,
                connected_chooser,
            } => {
                self
                    .FilesChosen(document, input, result, reader.as_ref(), connected_chooser);
                Ok(InteractionResult::default())
            }
            InteractionMutation::ColorChooserReply { input, reply } => {
                self.ColorChooserReply(document, input, reply);
                Ok(InteractionResult::default())
            }
            InteractionMutation::DragTarget {
                event,
                action,
                result,
            } => self.HandleTargetDrag(document, event, action).map(|operation| {
                result.set(Some(operation));
                InteractionResult::default()
            }),
            InteractionMutation::DragSourceEnded { event, operation } => {
                self.DragSourceEndedAt(document, event, operation).map(done)
            }
            InteractionMutation::SetPageActive(active) => {
                self.SetPageActive(document, active);
                Ok(InteractionResult::default())
            }
            InteractionMutation::NotifyHistoryUserActivation(now) => {
                self.NotifyHistoryUserActivationForFrame(document, now);
                Ok(InteractionResult::default())
            }
            InteractionMutation::ConsumeHistoryUserActivation => {
                self.ConsumeHistoryUserActivation();
                Ok(InteractionResult::default())
            }
            InteractionMutation::ConsumeHistoryUserActivationForFrame => {
                self.ConsumeHistoryUserActivationForFrame();
                Ok(InteractionResult::default())
            }
            InteractionMutation::CaptureMouseEventsToWidget(capture) => {
                self.CaptureMouseEventsToWidget(capture);
                Ok(InteractionResult::default())
            }
            InteractionMutation::RemoveFocusedElementOfSubtree {
                node,
                among_children_only,
            } => {
                self
                    .RemoveFocusedElementOfSubtree(document, node, among_children_only);
                Ok(InteractionResult::default())
            }
            InteractionMutation::FlushAutofocusCandidates => {
                self.FlushAutofocusCandidates(document);
                Ok(InteractionResult::default())
            }
            InteractionMutation::RefreshSelectTextStyleAndContent(select) => {
                self.RefreshSelectTextStyleAndContent(document, select);
                Ok(InteractionResult::default())
            }
            InteractionMutation::SelectFinishedParsingChildren(select) => {
                self.SelectFinishedParsingChildren(document, select);
                Ok(InteractionResult::default())
            }
            InteractionMutation::PopupMenuDidClose { select, close } => {
                self.SelectPopupMenuDidClose(document, select, close);
                Ok(InteractionResult::default())
            }
            InteractionMutation::NativeScrollbarActivities(activities) => self
                .HandleNativeScrollbarActivities(activities)
                .map(done)
                .map_err(|error| source_error(error.to_string())),
            InteractionMutation::RunTask(handle) => {
                // The task runner fired a cancellable task: run its body
                // once; a cancelled or already-run handle runs nothing
                // (post_cancellable_task.h TaskHandle).
                let Some(task) = self.units.tasks.Take(handle) else {
                    // A TaskRunnerTimer of the frame's EventHandler (hover,
                    // cursor update, active interval) or its
                    // LayoutShiftTracker posted the task.
                    if let Some(task) = self.units.event_handling.TakeTimerTask(handle) {
                        return self.RunEventHandlerTimer(&task).map(done);
                    }
                    // Element's popover / dialog task runner (the Document's
                    // kMiscPlatformAPI tasks, element.cc:12910-12977).
                    if let Some(task) =
                        interaction_default::default_actions_unit::popup_lifecycle::TakePopupTask(
                            document, handle,
                        )
                    {
                        return self
                            .RunPopupTask(document, task)
                            .map(done)
                            .map_err(|error| source_error(error.to_string()));
                    }
                    return Ok(InteractionResult::default());
                };
                match task {
                    crate::frame_host::FrameTask::EventHandlerTimer(task) => {
                        self.RunEventHandlerTimer(&task).map(done)
                    }
                    crate::frame_host::FrameTask::ScrollbarTimer(task) => self
                        .RunScrollbarTimerTask(task)
                        .map(done)
                        .map_err(|error| source_error(error.to_string())),
                    crate::frame_host::FrameTask::ClearFocusedElementTimer => {
                        self.ClearFocusedElementTimerFired(document);
                        Ok(InteractionResult::default())
                    }
                    crate::frame_host::FrameTask::Search { document: owner, target } => {
                        use interaction_default::core::html::forms::html_input_element::HTMLInputElement;
                        if owner.ptr_eq(&Rc::downgrade(document)) {
                            let dispatcher = self.Dispatcher(document, None);
                            HTMLInputElement::new(dispatcher.Context(), target).OnSearch();
                        }
                        Ok(InteractionResult::default())
                    }
                    crate::frame_host::FrameTask::Closure(task) => {
                        task();
                        Ok(InteractionResult::default())
                    }
                }
            }
        }
    }

    /// The construction door: one service the Page's LocalFrame,
    /// LocalFrameView or LocalDOMWindow hands this frame when it is created
    /// (see [`InteractionBinding`]). Answers whether the binding took.
    pub fn Bind(&self, binding: InteractionBinding) -> bool {
        (self.units.operations.bind)(self, binding)
    }

    fn BindService(&self, binding: InteractionBinding) -> bool {
        match binding {
            InteractionBinding::ValidationPatternEngine(patterns) => {
                self.FormControlState().SetValidationPatternEngine(patterns)
            }
            InteractionBinding::TemporalInputLocale(locale) => {
                self.FormControlState().SetTemporalInputLocale(locale)
            }
            InteractionBinding::WindowPerformance(performance) => {
                self.BindWindowPerformance(performance)
            }
            InteractionBinding::EventListenerInterest(interest) => {
                self.SetEventListenerInterest(interest)
            }
            InteractionBinding::NativeEventListeners { interest, dispatch } => {
                self.SetEventListenerInterest(Some(interest));
                *self.listeners.borrow_mut() = Some(dispatch);
            }
            InteractionBinding::WindowListeners(listeners) => self.SetWindowListeners(listeners),
            InteractionBinding::KillRing(ring) => self.SetKillRing(ring),

            InteractionBinding::GestureSettings(settings) => self.SetGestureSettings(settings),
            InteractionBinding::FrameHost(host) => self.SetFrameHost(host),
            InteractionBinding::FrameClients(clients) => self.SetFrameClients(clients),
        }
        true
    }

    pub(crate) fn TryDispatch<'frame>(
        &self,
        input: &InputEvent,
        document: &InteractionDocument,
        fragments: impl Into<InteractionFragmentSource<'frame>>,
    ) -> Result<InteractionResult, InteractionError> {
        let fragments = fragments.into();
        let source = self.units.event_handling.Source().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        if matches!(input, InputEvent::Composition(_) | InputEvent::TextInput(_)) {
            let domain = source.Domain()?;
            let Some(identity) = domain.FocusedLocalFrameInWidgetIdentity() else {
                return Ok(Default::default());
            };
            let focused = domain
                .SourceOf(&identity)
                .ok_or(InteractionError::DetachedFrame)?;
            let listeners = self.listeners.borrow().clone();
            return crate::event_handling_unit::event_handler_binding::DispatchPageInput(
                focused,
                listeners,
                input,
                fragments,
                None,
                self.ScriptInvocation(),
            );
        }
        if matches!(input, InputEvent::Focus(_)) {
            let listeners = self.listeners.borrow().clone();
            return crate::event_handling_unit::event_handler_binding::DispatchPageInput(
                source,
                listeners,
                input,
                fragments,
                None,
                self.ScriptInvocation(),
            );
        }
        // The widget's input scale: the local root's layout zoom
        // (WebFrameWidgetImpl / LocalFrameView::InputEventsScaleFactor's zoom).
        let scale = source.Domain()?.InputWidgetScale();
        let packet = OwnedInputPacket::FromInput(
            input,
            source.InputTimestamp(input)?,
            scale,
        )?;
        self.TryDispatchPacket(input, document, fragments, packet.Borrow())
    }
    pub(crate) fn TryDispatchPacket<'frame>(
        &self,
        input: &InputEvent,
        document: &InteractionDocument,
        fragments: impl Into<InteractionFragmentSource<'frame>>,
        packet: BorrowedInputPacket<'_>,
    ) -> Result<InteractionResult, InteractionError> {
        if matches!(
            input,
            InputEvent::Focus(_) | InputEvent::Composition(_) | InputEvent::TextInput(_)
        ) {
            return self.TryDispatch(input, document, fragments);
        }
        let source = self.units.event_handling.Source().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        if !Rc::ptr_eq(document, &source.document) {
            return Err(InteractionError::DetachedFrame);
        }
        let _handling = self
            .units.event_handling.source_input
            .pointer_frame
            .EnterHandlingInputEvent();
        let listeners = self.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::DispatchPageInput(
            source,
            listeners,
            input,
            fragments.into(),
            Some(packet),
            self.ScriptInvocation(),
        )
    }
    pub(crate) fn RecomputeMouseHoverState<'frame>(
        &self,
        document: &InteractionDocument,
        fragments: impl Into<InteractionFragmentSource<'frame>>,
    ) -> Result<(), InteractionError> {
        let source = self.units.event_handling.Source().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        if !Rc::ptr_eq(document, &source.document) {
            return Err(InteractionError::DetachedFrame);
        }
        crate::event_handling_unit::event_handler_binding::RecomputePageMouseHoverState(
            source,
            self.listeners.borrow().clone(),
            fragments.into(),
            self.ScriptInvocation(),
        )
    }
    /// Page::Animate's AutoscrollController::Animate for this frame's
    /// selection or drag autoscroll (autoscroll_controller.cc Animate),
    /// through one EventHandler turn over the frame.
    pub(crate) fn AnimateSelectionAutoscroll(
        &self,
        document: &InteractionDocument,
        now: interaction_input::base::time::time::TimeTicks,
    ) -> Result<(), String> {
        use interaction_default::core::page::autoscroll_controller::AutoscrollType;
        if !matches!(
            self.units.event_handling.AutoscrollController().autoscroll_type.get(),
            AutoscrollType::Selection | AutoscrollType::DragAndDrop
        ) {
            return Ok(());
        }
        let source = self
            .WidgetSource(document)
            .map_err(|error| error.to_string())?;
        crate::event_handling_unit::event_handler_binding::RunPageAutoscrollAnimation(
            source,
            self.listeners.borrow().clone(),
            self.ScriptInvocation(),
            now,
        )
        .map_err(|error| error.to_string())
    }
    pub(crate) fn RunEventHandlerTimer(
        &self,
        task: &crate::core::input::event_handler::EventHandlerTimerTask,
    ) -> Result<(), InteractionError> {
        let source = self.units.event_handling.Source().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        let listeners = self.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::RunPageEventHandlerTimer(source, listeners, task)
    }
    fn WidgetSource(
        &self,
        document: &InteractionDocument,
    ) -> Result<Rc<PageEventHandlerSource>, InteractionError> {
        let source = self.units.event_handling.Source().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        if !Rc::ptr_eq(document, &source.document) {
            return Err(InteractionError::DetachedFrame);
        }
        Ok(source)
    }
    /// WebFrameWidgetImpl's DragTargetDragEnter / DragOver / DragLeave /
    /// Drop (web_frame_widget_impl.cc:650-750): the Page's DragController
    /// over the local root, through one turn.
    pub(crate) fn HandleTargetDrag(
        &self,
        document: &InteractionDocument,
        event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
        action: &interaction_default::core::page::drag_controller::DragTargetAction,
    ) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError>
    {
        let source = self.WidgetSource(document)?;
        let geometry = self.units.PointerGeometry();
        if let Some(geometry) = geometry {
            geometry
                .PrepareLifecycleExceptPaint()
                .map_err(|error| InteractionError::SourceInput(format!("{error:?}")))?;
        }
        crate::event_handling_unit::event_handler_binding::RunPageDragTarget(
            source,
            self.listeners.borrow().clone(),
            self.ScriptInvocation(),
            event,
            action,
        )
    }
    /// WebFrameWidgetImpl::DragSourceEndedAt (web_frame_widget_impl.cc:
    /// 752-791): the local root's EventHandler routes the completion to the
    /// drag's frame, then the Page's DragController ends the drag.
    pub(crate) fn DragSourceEndedAt(
        &self,
        document: &InteractionDocument,
        event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
        operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
    ) -> Result<(), InteractionError> {
        let source = self.WidgetSource(document)?;
        crate::event_handling_unit::event_handler_binding::RunPageDragSourceEndedAt(
            source,
            self.listeners.borrow().clone(),
            self.ScriptInvocation(),
            event,
            operation,
        )
    }
}
