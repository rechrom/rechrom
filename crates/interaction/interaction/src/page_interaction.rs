//! Retained Page facade. Convenience operations lend the existing source stage
//! owners; raw input binds the translated EventHandler for one synchronous
//! transaction, including nested listener dispatch.
use std::{cell::RefCell, ops::Deref, rc::Rc};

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
use crate::event_handling_unit::event_handler_binding::{PageEventHandlerEmbedding, PageEventHandlerSource};

#[derive(Clone)]
pub struct Interaction<'listener> {
    stages: stages::Interaction<'listener>,
    source: Rc<RefCell<Option<Rc<PageEventHandlerSource>>>>,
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
        selections: Rc<layout::editing::SelectionState>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self {
            stages: stages::Interaction::WithSelectionState(output, listeners, selections, clock),
            source: Default::default(),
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
        }
    }
    pub fn WithScopedListeners<'scope>(
        &self,
        listeners: EventListenerDispatcher<'scope>,
    ) -> Interaction<'scope>
    where
        'listener: 'scope,
    {
        Interaction {
            stages: self.stages.WithScopedListeners(listeners),
            source: self.source.clone(),
        }
    }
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
        }
    }
    pub fn NativeFrameSource(&self) -> Option<Rc<PageEventHandlerSource>> {
        self.source.borrow().clone()
    }
    /// The document bind of an `Interaction` that no `InteractionEngine`
    /// owns (the standalone `browser::interaction_services::PageInteraction::
    /// Install`): the same unit steps, in the same order, as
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
        let source = self.source.borrow().clone();
        if let Some(source) = source {
            let timers = source.embedding.Timers();
            use crate::event_handling_unit::event_handler_services::EventHandlerTimerKind;
            for kind in [
                EventHandlerTimerKind::Hover,
                EventHandlerTimerKind::CursorUpdate,
                EventHandlerTimerKind::ActiveInterval,
            ] {
                timers.Stop(kind);
            }
        }
    }

    pub fn TryDispatch<'frame>(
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
            let identity = source
                .embedding
                .FrameDomain()
                .FocusedLocalFrameInWidgetIdentity();
            let Some(identity) = identity else {
                return Ok(Default::default());
            };
            let focused = if Rc::ptr_eq(&identity, &source.embedding.FrameDomain().Identity()) {
                source
            } else {
                source
                    .embedding
                    .NativeFrameSource(&identity)
                    .ok_or(InteractionError::DetachedFrame)?
            };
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
        let scale = source.embedding.InputWidgetScale();
        let packet = OwnedInputPacket::FromInput(
            input,
            source.embedding.Host().InputTimestamp(input)?,
            scale,
        )?;
        self.TryDispatchPacket(input, document, fragments, packet.Borrow())
    }
    pub fn TryDispatchPacket<'frame>(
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
    pub fn RecomputeMouseHoverState<'frame>(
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
    pub fn AnimateSelectionAutoscroll(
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
    pub fn RunEventHandlerTimer(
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
    pub fn HandleTargetDrag(
        &self,
        document: &InteractionDocument,
        event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
        action: &interaction_default::core::page::drag_controller::DragTargetAction,
    ) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError>
    {
        let source = self.WidgetSource(document)?;
        let binding = self.stages.units.event_handling.pointer_binding.borrow().clone();
        if let Some(binding) = binding {
            binding
                .geometry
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
    pub fn DragSourceEndedAt(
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
    pub fn SetEventHandlerEmbedding(
        &self,
        document: &InteractionDocument,
        embedding: Rc<dyn PageEventHandlerEmbedding>,
    ) {
        self.stages
            .units
            .event_handling
            .BindTimers(embedding.Timers());
        *self.source.borrow_mut() = Some(Rc::new(PageEventHandlerSource {
            interaction: self.stages.clone(),
            document: document.clone(),
            embedding,
        }));
    }
}
