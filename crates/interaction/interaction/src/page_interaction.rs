//! The frame's synchronous input and service bindings. Listener scopes
//! share the same frame units, including during nested dispatch.
use crate::event_handling_unit::event_handler_binding::PageEventHandlerSource;
use crate::frame::Interaction;
use crate::frame_aligned_input_queue::{BorrowedInputPacket, ImmediateInput, OwnedInputPacket};
use crate::input_event::InputEvent;
use crate::interaction_contract::{InteractionDocument, InteractionResult};
use crate::mutation::{InteractionBinding, InteractionMutation, TurnScope};
use crate::native_interaction::InteractionError;
use std::rc::Rc;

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
        clients.scheduler.PostTask(
            frame,
            task_type,
            crate::frame_host::FrameTask::Closure(task),
            delay,
        )
    }
    /// Document::ClearFocusedElementIfNeeded (document.cc:3207-3214), which
    /// LocalFrameView::UpdateStyleAndLayout runs once all layout is finished
    /// (local_frame_view.cc:3510-3514): a focused element that stopped
    /// being focusable (display:none, visibility, inert, disabled) starts
    /// the Document's one-shot clear_focused_element_timer_ on its
    /// kInternalUserInteraction task runner, unless it is already active.
    pub(crate) fn ClearFocusedElementIfNeeded(&self) {
        let Some(focus) = self.units.Focus() else { return };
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
    pub(crate) fn ClearFocusedElementTimerFired(&self, document: &InteractionDocument) {
        let Some(focus) = self.units.Focus() else { return };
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
        if let Some(editing) = self.units.Editing() {
            editing.DidBindEditorDocument();
            editing.DidBindSelectionDocument();
        }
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
        if let Some(input) = self.units.Input() {
            input.StopTimers();
        }
    }

    /// The input door: one outside input of this frame (see
    /// [`InteractionMutation`], each variant citing its Blink call), applied
    /// synchronously in this scope's listener turn. Outputs leave through the
    /// frame's emitter before this returns; the result is the input's
    /// dispatch result (default for a state change).
    pub fn Apply(
        &self,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<InteractionResult, InteractionError> {
        // EventDispatchForbiddenScope covers FrameView reads. Enter the
        // caller's script scope once, including for tasks fired in this turn.
        crate::frame_host::AssertNoFrameViewOpen("Interaction::Apply");
        let TurnScope {
            document,
            fragments,
            script,
        } = turn;
        match script {
            Some(invocation) => self
                .WithScriptInvocation(invocation)
                .DispatchMutation(mutation, document, fragments),
            None => self.DispatchMutation(mutation, document, fragments),
        }
    }

    fn DispatchMutation(
        &self,
        mutation: InteractionMutation<'_>,
        document: &InteractionDocument,
        fragments: Option<layout::result::PaintFragmentCursor<'_>>,
    ) -> Result<InteractionResult, InteractionError> {
        let engines = &self.units;
        match mutation {
            InteractionMutation::SignalCloseWatchers => {
                if let Some(actions) = engines.DefaultActionsEngine() {
                    actions.CloseWatchers(self, document);
                }
            }
            InteractionMutation::Input { input, packet } => {
                // Host focus is a Document transaction, independent of the
                // widget's input packet, hit test and EventHandler binding.
                if let InputEvent::Focus(event) = input {
                    return Ok(engines.FocusEngine().map_or_else(
                        InteractionResult::default,
                        |focus| focus.Targeted(self, document, event),
                    ));
                }
                fragments.ok_or_else(|| {
                    InteractionError::SourceInput("input needs the frame's fragments".into())
                })?;
                return match input {
                    InputEvent::Composition(_) | InputEvent::TextInput(_) => {
                        match engines.EditingEngine() {
                            Some(editor) => editor.Input(self, document, input),
                            None => Ok(InteractionResult::default()),
                        }
                    }
                    _ => match engines.EventHandlingEngine() {
                        Some(handler) => handler.Input(self, document, input, packet),
                        None => Ok(InteractionResult::default()),
                    },
                };
            }
            InteractionMutation::RecomputeMouseHoverState => {
                let Some(handling) = engines.EventHandlingEngine() else {
                    return Ok(InteractionResult::default());
                };
                if !handling.ListensForPostLayoutHover() {
                    return Ok(InteractionResult::default());
                }
                fragments.ok_or_else(|| {
                    InteractionError::SourceInput("hover needs the frame's fragments".into())
                })?;
                handling.Hover(self, document)?;
            }
            InteractionMutation::EventHandlerTimer(task) => self.FireEventHandlerTimer(task)?,
            InteractionMutation::ScrollbarTimer(task) => self.FireScrollbarTimer(task)?,
            InteractionMutation::PopupTask(task) => {
                if let Some(actions) = engines.DefaultActionsEngine() {
                    actions.PopupTask(self, document, task)?;
                }
            }
            InteractionMutation::SelectionHandle(edit) => {
                if let Some(selection) = engines.SelectionEngine() {
                    selection.MoveHandle(self, edit);
                }
            }
            InteractionMutation::SelectionAutoscroll(now) => {
                if let Some(selection) = engines.SelectionEngine() {
                    selection.AnimateAutoscroll(self, document, now)?;
                }
            }
            InteractionMutation::DirectoryFilesChosen { node, files } => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    engine.DirectoryFilesChosen(self, document, node, files);
                }
            }
            InteractionMutation::FilesChosen {
                input,
                result,
                reader,
                connected_chooser,
            } => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    engine.FilesChosen(
                        self,
                        document,
                        input,
                        result,
                        reader.as_ref(),
                        connected_chooser,
                    );
                }
            }
            InteractionMutation::ColorChooserReply { input, reply } => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    engine.ColorChooserReply(self, document, input, reply);
                }
            }
            InteractionMutation::DragTarget {
                event,
                action,
                result,
            } => {
                if let Some(handling) = engines.EventHandlingEngine() {
                    result.set(handling.DragTarget(self, document, event, action)?);
                }
            }
            InteractionMutation::DragSourceEnded { event, operation } => {
                if let Some(handling) = engines.EventHandlingEngine() {
                    handling.DragSourceEnded(self, document, event, operation)?;
                }
            }
            InteractionMutation::SetPageActive(active) => {
                if let Some(engine) = engines.FocusEngine() {
                    engine.SetPageActive(self, document, active);
                }
            }
            InteractionMutation::NotifyHistoryUserActivation(now) => {
                self.NotifyHistoryUserActivationForFrame(document, now);
            }
            InteractionMutation::ConsumeHistoryUserActivation => {
                self.ConsumeHistoryUserActivation();
            }
            InteractionMutation::ConsumeHistoryUserActivationForFrame => {
                self.ConsumeHistoryUserActivationForFrame();
            }
            InteractionMutation::CaptureMouseEventsToWidget(capture) => {
                if let Some(handling) = engines.EventHandlingEngine() {
                    handling.CaptureMouse(self, capture);
                }
            }
            InteractionMutation::RemoveFocusedElementOfSubtree {
                node,
                among_children_only,
            } => {
                if let Some(engine) = engines.FocusEngine() {
                    engine.RemoveSubtree(self, document, node, among_children_only);
                }
            }
            InteractionMutation::FlushAutofocusCandidates => {
                if let Some(engine) = engines.FocusEngine() {
                    engine.FlushAutofocus(self, document);
                }
            }
            InteractionMutation::RefreshSelectTextStyleAndContent(select) => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    engine.RefreshSelect(self, document, select);
                }
            }
            InteractionMutation::SelectFinishedParsingChildren(select) => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    engine.FinishSelect(self, document, select);
                }
            }
            InteractionMutation::UpdateSelectPopup { previous, result } => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    result.set(engine.UpdateSelectPopup(self, document, previous));
                }
            }
            InteractionMutation::PopupMenuDidClose { select, close } => {
                if let Some(engine) = engines.DefaultActionsEngine() {
                    engine.CloseMenu(self, document, select, close);
                }
            }
            InteractionMutation::NativeScrollbarActivities(activities) => {
                if let Some(scroll) = engines.ScrollingEngine() {
                    scroll.Activities(self, activities)?;
                }
            }
            InteractionMutation::RunTask(handle) => self.RunFrameTask(document, handle)?,
        }
        Ok(InteractionResult::default())
    }

    fn FireEventHandlerTimer(
        &self,
        task: &crate::mutation::EventHandlerTimerTask,
    ) -> Result<(), InteractionError> {
        if let Some(handler) = self.units.EventHandlingEngine() {
            handler.Timer(self, task)?;
        }
        Ok(())
    }

    fn FireScrollbarTimer(
        &self,
        task: crate::mutation::ScrollbarTimerTask,
    ) -> Result<(), InteractionError> {
        if let Some(scroll) = self.units.ScrollingEngine() {
            scroll.Timer(self, task)?;
        }
        Ok(())
    }

    fn RunFrameTask(
        &self,
        document: &InteractionDocument,
        handle: crate::frame_host::FrameTaskHandle,
    ) -> Result<(), InteractionError> {
        use crate::frame_host::FrameTask;

        // Take the body before calling out. Reentry cannot run the same
        // cancellable task twice (post_cancellable_task.h TaskHandle).
        match self.units.tasks.Take(handle) {
            Some(FrameTask::EventHandlerTimer(task)) => self.FireEventHandlerTimer(&task)?,
            Some(FrameTask::ScrollbarTimer(task)) => self.FireScrollbarTimer(task)?,
            Some(FrameTask::ClearFocusedElementTimer) => {
                if let Some(focus) = self.units.FocusEngine() {
                    focus.ClearTimer(self, document);
                }
            }
            Some(FrameTask::Search { document: owner, target }) => {
                if owner.ptr_eq(&Rc::downgrade(document)) {
                    if let Some(actions) = self.units.DefaultActionsEngine() {
                        actions.Search(self, document, target);
                    }
                }
            }
            Some(FrameTask::Closure(task)) => task(),
            None => {
                // EventHandler and the document's popup and spin timers
                // retain their own bodies under the same scheduler's handles.
                let task = self
                    .units
                    .interaction
                    .as_ref()
                    .and_then(|input| input.TakeTimerTask(handle));
                if let Some(task) = task {
                    self.FireEventHandlerTimer(&task)?;
                } else if let Some(actions) = self.units.DefaultActionsEngine() {
                    actions.RunScheduledAction(self, document, handle)?;
                }
            }
        }
        Ok(())
    }

    /// The construction door: one service the Page's LocalFrame,
    /// LocalFrameView or LocalDOMWindow hands this frame when it is created
    /// (see [`InteractionBinding`]). Answers whether the binding took.
    pub fn Bind(&self, binding: InteractionBinding) -> bool {
        match binding {
            InteractionBinding::ValidationPatternEngine(patterns) => {
                self.units.default_actions.SetValidationPatternEngine(patterns)
            }
            InteractionBinding::TemporalInputLocale(locale) => {
                self.units.default_actions.SetTemporalInputLocale(locale)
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
            InteractionBinding::KillRing(ring) => {
                if let Some(editor) = self.units.EditingEngine() {
                    editor.SetKillRing(self, ring);
                }
            }

            InteractionBinding::GestureSettings(settings) => self.SetGestureSettings(settings),
            InteractionBinding::FrameHost(host) => self.SetFrameHost(host),
            InteractionBinding::FrameClients(clients) => self.SetFrameClients(clients),
        }
        true
    }

    pub(crate) fn DispatchWidgetInput(
        &self,
        engine: &interaction_event_handling::EventHandlingEngine,
        input: &InputEvent,
        document: &InteractionDocument,
        packet: Option<BorrowedInputPacket<'_>>,
    ) -> Result<InteractionResult, InteractionError> {
        let source = self.WidgetSource(document)?;
        use crate::native_interaction::WidgetEvent;
        let immediate;
        let key;
        let event = match packet {
            Some(packet) => WidgetEvent::Packet(packet),
            None => {
                let time = source.InputTimestamp(input)?;
                match ImmediateInput::new(input)? {
                    ImmediateInput::Frame(frame) => {
                        let scale = source.Domain()?.InputWidgetScale();
                        immediate = OwnedInputPacket::FromFrameInput(frame, time, scale)?;
                        WidgetEvent::Packet(immediate.Borrow())
                    }
                    ImmediateInput::Key(host) => {
                        key = engine.KeyboardInput().ConvertKey(host, time)?;
                        WidgetEvent::Key(&key)
                    }
                }
            }
        };
        let _handling = source.Input()
            .source_input.pointer_frame.EnterHandlingInputEvent();
        let listeners = self.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::DispatchPageInput(
            engine,
            source,
            listeners,
            input,
            event,
            self.ScriptInvocation(),
        )
    }
    pub(crate) fn RecomputeMouseHoverState(
        &self,
        document: &InteractionDocument,
        engine: &interaction_event_handling::EventHandlingEngine,
    ) -> Result<(), InteractionError> {
        let source = self.WidgetSource(document)?;
        crate::event_handling_unit::event_handler_binding::RecomputePageMouseHoverState(
            source,
            engine,
            self.listeners.borrow().clone(),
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
        if !self.units.Input()
            .and_then(|input| input.AutoscrollServices())
            .is_some_and(|owner| owner.NeedsAnimation()) {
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
        engine: &interaction_event_handling::EventHandlingEngine,
    ) -> Result<(), InteractionError> {
        let source = self.units.Input().and_then(|input| input.Source()).ok_or_else(|| {
            InteractionError::SourceInput("EventHandler frame embedding is not bound".into())
        })?;
        let listeners = self.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::RunPageEventHandlerTimer(
            source, listeners, task, engine,
        )
    }
    fn WidgetSource(
        &self,
        document: &InteractionDocument,
    ) -> Result<Rc<PageEventHandlerSource>, InteractionError> {
        let source = self.units.Input().and_then(|input| input.Source()).ok_or_else(|| {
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
        engine: &dyn interaction_event_handling::IDragTargetEngine,
    ) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError> {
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
            engine,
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
        engine: &dyn interaction_event_handling::IDragSourceEngine,
    ) -> Result<(), InteractionError> {
        let source = self.WidgetSource(document)?;
        crate::event_handling_unit::event_handler_binding::RunPageDragSourceEndedAt(
            source,
            self.listeners.borrow().clone(),
            self.ScriptInvocation(),
            event,
            operation,
            engine,
        )
    }
}
