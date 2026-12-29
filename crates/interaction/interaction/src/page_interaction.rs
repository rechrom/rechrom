//! Retained Page facade. Convenience operations lend the existing source stage
//! owners; raw input binds the translated EventHandler for one synchronous
//! transaction, including nested listener dispatch.
use std::{cell::RefCell, ops::Deref, rc::Rc};

use crate::mutation::{InteractionBinding, InteractionMutation, TurnScope};
use crate::native_interaction::InteractionError;
use crate::frame_aligned_input_queue::{BorrowedInputPacket, OwnedInputPacket};
use crate::input_event::InputEvent;
use crate::{
    event_dispatch_unit::event::EventListenerDispatcher,
    frame as stages,
    interaction_contract::{
        InteractionDOMMutationEmitter, InteractionDocument, InteractionOutputEmitter,
        InteractionResult,
    },
};
use crate::event_handling_unit::event_handler_binding::PageEventHandlerSource;

#[derive(Clone)]
pub struct Interaction<'listener> {
    stages: stages::Interaction<'listener>,
    source: Rc<RefCell<Option<Rc<PageEventHandlerSource>>>>,
    /// The bodies of the tasks this frame posted on its FrameScheduler,
    /// under their handles (`InteractionMutation::RunTask`). Shared by every
    /// scoped view of the frame; dropped with the frame's Interaction.
    tasks: Rc<crate::frame_tasks::FrameTaskQueue>,
}

impl<'listener> Deref for Interaction<'listener> {
    type Target = stages::Interaction<'listener>;
    fn deref(&self) -> &Self::Target {
        &self.stages
    }
}

impl<'listener> Interaction<'listener> {
    pub fn new(
        output: InteractionOutputEmitter,
        listeners: Option<EventListenerDispatcher<'listener>>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self::WithSelectionState(output, listeners, Rc::new(Default::default()), clock)
    }
    pub fn WithSelectionState(
        output: InteractionOutputEmitter,
        listeners: Option<EventListenerDispatcher<'listener>>,
        selections: Rc<layout::values::SelectionState>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self {
            stages: stages::Interaction::WithSelectionState(output, listeners, selections, clock),
            source: Default::default(),
            tasks: Default::default(),
        }
    }
    pub fn WithDOMMutationEmitter(
        output: InteractionDOMMutationEmitter,
        listeners: Option<EventListenerDispatcher<'listener>>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self {
            stages: stages::Interaction::WithDOMMutationEmitter(output, listeners, clock),
            source: Default::default(),
            tasks: Default::default(),
        }
    }
    /// This frame with an explicit listener dispatcher for one scope. Crate
    /// internal: a caller inside script lends its runtime through
    /// [`Interaction::WithScriptInvocation`] (or `TurnScope::script`), and
    /// the Window's bound `WindowEventListeners` run the listeners.
    pub(crate) fn WithScopedListeners<'scope>(
        &self,
        listeners: EventListenerDispatcher<'scope>,
    ) -> Interaction<'scope>
    where
        'listener: 'scope,
    {
        Interaction {
            stages: self.stages.WithScopedListeners(listeners),
            source: self.source.clone(),
            tasks: self.tasks.clone(),
        }
    }
    /// This frame inside the script runtime the caller lends (a WebAPI call,
    /// a microtask, a Window task): its listeners run in that runtime
    /// through the Window's `WindowEventListeners`.
    pub fn WithScriptInvocation<'scope>(
        &'scope self,
        invocation: &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    ) -> Interaction<'scope>
    where
        'listener: 'scope,
    {
        Interaction {
            stages: self.stages.WithScriptInvocation(invocation),
            source: self.source.clone(),
            tasks: self.tasks.clone(),
        }
    }
    pub fn NativeFrameSource(&self) -> Option<Rc<PageEventHandlerSource>> {
        self.source.borrow().clone()
    }
    /// HTMLFormElement submissions this frame prepared that wait for the
    /// lifecycle (`InteractionEngine::CompleteFormSubmissions`).
    pub(crate) fn HasPendingFormSubmissions(&self) -> bool {
        !self.stages.units.pending_form_submissions.borrow().is_empty()
    }
    /// The frame's posted task bodies (`InteractionMutation::RunTask`).
    pub(crate) fn Tasks(&self) -> &Rc<crate::frame_tasks::FrameTaskQueue> {
        &self.tasks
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
        let focus = &self.stages.units.focus;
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
        let focus = &self.stages.units.focus;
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
            self.tasks.Take(handle);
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
        self.stages.FrameEditing().DidBindDocument();
        self.ClearEventHandler();
        self.stages.ClearRetainedWheelTarget();
        self.stages.DidBindDocumentFocus();
        self.stages.BindDocumentDefaultActions(document);
        self.stages.BindDocumentOutput(document);
        self.stages.ObserveDocument(document);
    }

    /// ◆ EventHandlingUnit's part of a document bind: EventHandler::Clear
    /// (event_handler.cc:327-347), including its hover, cursor-update and
    /// active-interval timers (event_handler.cc:328-330).
    pub(crate) fn ClearEventHandler(&self) {
        self.stages.ClearEventHandler();
        self.stages.units.event_handling.StopTimers();
    }

    /// The input door: one outside input of this frame (see
    /// [`InteractionMutation`], each variant citing its Blink call), applied
    /// synchronously in this scope's listener turn. Outputs leave through the
    /// frame's emitter before this returns; the result is the input's
    /// dispatch result (default for a state change).
    pub fn Apply<'frame>(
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
            return scoped.Apply(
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
                .stages
                .RunScrollbarTimerTask(task)
                .map(done)
                .map_err(|error| source_error(error.to_string())),
            InteractionMutation::PopupTask(task) => self
                .stages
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
                self.stages.DirectoryFilesChosen(document, node, files);
                Ok(InteractionResult::default())
            }
            InteractionMutation::FilesChosen {
                input,
                result,
                reader,
                connected_chooser,
            } => {
                self.stages
                    .FilesChosen(document, input, result, reader.as_ref(), connected_chooser);
                Ok(InteractionResult::default())
            }
            InteractionMutation::ColorChooserReply { input, reply } => {
                self.stages.ColorChooserReply(document, input, reply);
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
                self.stages.SetPageActive(document, active);
                Ok(InteractionResult::default())
            }
            InteractionMutation::NotifyHistoryUserActivation(now) => {
                self.stages.NotifyHistoryUserActivationForFrame(document, now);
                Ok(InteractionResult::default())
            }
            InteractionMutation::ConsumeHistoryUserActivation => {
                self.stages.ConsumeHistoryUserActivation();
                Ok(InteractionResult::default())
            }
            InteractionMutation::ConsumeHistoryUserActivationForFrame => {
                self.stages.ConsumeHistoryUserActivationForFrame();
                Ok(InteractionResult::default())
            }
            InteractionMutation::CaptureMouseEventsToWidget(capture) => {
                self.stages.CaptureMouseEventsToWidget(capture);
                Ok(InteractionResult::default())
            }
            InteractionMutation::RemoveFocusedElementOfSubtree {
                node,
                among_children_only,
            } => {
                self.stages
                    .RemoveFocusedElementOfSubtree(document, node, among_children_only);
                Ok(InteractionResult::default())
            }
            InteractionMutation::FlushAutofocusCandidates => {
                self.FlushAutofocusCandidates(document);
                Ok(InteractionResult::default())
            }
            InteractionMutation::RefreshSelectTextStyleAndContent(select) => {
                self.stages.RefreshSelectTextStyleAndContent(document, select);
                Ok(InteractionResult::default())
            }
            InteractionMutation::SelectFinishedParsingChildren(select) => {
                self.stages.SelectFinishedParsingChildren(document, select);
                Ok(InteractionResult::default())
            }
            InteractionMutation::PopupMenuDidClose { select, close } => {
                self.stages.SelectPopupMenuDidClose(document, select, close);
                Ok(InteractionResult::default())
            }
            InteractionMutation::NativeScrollbarActivities(activities) => self
                .stages
                .HandleNativeScrollbarActivities(activities)
                .map(done)
                .map_err(|error| source_error(error.to_string())),
            InteractionMutation::RunTask(handle) => {
                // The task runner fired a cancellable task: run its body
                // once; a cancelled or already-run handle runs nothing
                // (post_cancellable_task.h TaskHandle).
                let Some(task) = self.tasks.Take(handle) else {
                    // A TaskRunnerTimer of the frame's EventHandler (hover,
                    // cursor update, active interval) or its
                    // LayoutShiftTracker posted the task.
                    if let Some(task) = self.stages.units.event_handling.TakeTimerTask(handle) {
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
                            .stages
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
                        .stages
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
                            let dispatcher = self.stages.Dispatcher(document, None);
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
        let stages = &self.stages;
        match binding {
            InteractionBinding::WindowPerformance(performance) => {
                stages.BindWindowPerformance(performance)
            }
            InteractionBinding::EventListenerInterest(interest) => {
                stages.SetEventListenerInterest(interest)
            }
            InteractionBinding::NativeEventListeners { interest, dispatch } => {
                stages.SetEventListenerInterest(Some(interest));
                *stages.listeners.borrow_mut() = Some(dispatch);
            }
            InteractionBinding::WindowListeners(listeners) => stages.SetWindowListeners(listeners),
            InteractionBinding::KillRing(ring) => stages.SetKillRing(ring),

            InteractionBinding::GestureSettings(settings) => stages.SetGestureSettings(settings),
            InteractionBinding::FrameHost(host) => stages.SetFrameHost(host),
            InteractionBinding::FrameClients(clients) => stages.SetFrameClients(clients),
        }
        true
    }

    pub(crate) fn TryDispatch<'frame>(
        &self,
        input: &InputEvent,
        document: &InteractionDocument,
        fragments: impl Into<stages::InteractionFragmentSource<'frame>>,
    ) -> Result<InteractionResult, InteractionError> {
        let fragments = fragments.into();
        let source = self.source.borrow().clone().ok_or_else(|| {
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
            let listeners = self.stages.listeners.borrow().clone();
            return crate::event_handling_unit::event_handler_binding::DispatchPageInput(
                focused,
                listeners,
                input,
                fragments,
                None,
                self.stages.ScriptInvocation(),
            );
        }
        if matches!(input, InputEvent::Focus(_)) {
            let listeners = self.stages.listeners.borrow().clone();
            return crate::event_handling_unit::event_handler_binding::DispatchPageInput(
                source,
                listeners,
                input,
                fragments,
                None,
                self.stages.ScriptInvocation(),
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
        fragments: impl Into<stages::InteractionFragmentSource<'frame>>,
        packet: BorrowedInputPacket<'_>,
    ) -> Result<InteractionResult, InteractionError> {
        if matches!(
            input,
            InputEvent::Focus(_) | InputEvent::Composition(_) | InputEvent::TextInput(_)
        ) {
            return self.TryDispatch(input, document, fragments);
        }
        let source = self.source.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        if !Rc::ptr_eq(document, &source.document) {
            return Err(InteractionError::DetachedFrame);
        }
        let _handling = self
            .stages
            .units.event_handling.source_input
            .pointer_frame
            .EnterHandlingInputEvent();
        let listeners = self.stages.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::DispatchPageInput(
            source,
            listeners,
            input,
            fragments.into(),
            Some(packet),
            self.stages.ScriptInvocation(),
        )
    }
    pub(crate) fn RecomputeMouseHoverState<'frame>(
        &self,
        document: &InteractionDocument,
        fragments: impl Into<stages::InteractionFragmentSource<'frame>>,
    ) -> Result<(), InteractionError> {
        let source = self.source.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        if !Rc::ptr_eq(document, &source.document) {
            return Err(InteractionError::DetachedFrame);
        }
        crate::event_handling_unit::event_handler_binding::RecomputePageMouseHoverState(
            source,
            self.stages.listeners.borrow().clone(),
            fragments.into(),
            self.stages.ScriptInvocation(),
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
            self.stages.listeners.borrow().clone(),
            self.stages.ScriptInvocation(),
            now,
        )
        .map_err(|error| error.to_string())
    }
    pub(crate) fn RunEventHandlerTimer(
        &self,
        task: &crate::core::input::event_handler::EventHandlerTimerTask,
    ) -> Result<(), InteractionError> {
        let source = self.source.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        let listeners = self.stages.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::RunPageEventHandlerTimer(source, listeners, task)
    }
    fn WidgetSource(
        &self,
        document: &InteractionDocument,
    ) -> Result<Rc<PageEventHandlerSource>, InteractionError> {
        let source = self.source.borrow().clone().ok_or_else(|| {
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
        let geometry = self.stages.units.PointerGeometry();
        if let Some(geometry) = geometry {
            geometry
                .PrepareLifecycleExceptPaint()
                .map_err(|error| InteractionError::SourceInput(format!("{error:?}")))?;
        }
        crate::event_handling_unit::event_handler_binding::RunPageDragTarget(
            source,
            self.stages.listeners.borrow().clone(),
            self.stages.ScriptInvocation(),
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
            self.stages.listeners.borrow().clone(),
            self.stages.ScriptInvocation(),
            event,
            operation,
        )
    }
}

impl Interaction<'static> {
    /// LocalFrame::DidAttachDocument's EventHandler bind
    /// (`event_handling_unit::AttachEventHandler`): the frame's EventHandler
    /// over `document` and the frame's upward doors.
    pub(crate) fn AttachEventHandler(
        &self,
        frame: crate::InteractionFrameId,
        document: &InteractionDocument,
        attachment: &crate::frame_attachment::FrameAttachment,
    ) {
        let source = crate::event_handling_unit::AttachEventHandler(
            &self.stages,
            frame,
            document,
            attachment,
        );
        *self.source.borrow_mut() = Some(source);
    }
}
