//! `InteractionEngine`: the Page-facing interaction entity.
//!
//! See `crates/interaction/README.md` ("Ownership and call graph", plan step
//! B1). The engine owns one entry per LocalFrame document, created by
//! [`InteractionEngine::Attach`], and takes every input, timer and task as
//! an [`InteractionMutation`] through [`InteractionEngine::Apply`], one turn
//! of the frame with the script runtime its [`TurnScope`] lends. Every
//! frame's outputs leave through the Page's one sink with the frame's id.

pub(crate) mod lifecycle;
pub(crate) mod clients;
pub(crate) mod document_events;
use std::cell::RefCell;

use crate::frame::Interaction;
use crate::frame_attachment::{
    AttachedFrameClients, FrameAttachment, PageOutputSink, SchedulerEventClock,
};
use crate::frame_host::{FrameClients, FrameHost};
use crate::interaction_contract::{
    InteractionDocument, InteractionOutputEmitter, InteractionResult,
};
use crate::native_interaction::InteractionError;

pub use crate::mutation::{InteractionFrameId, InteractionMutation, TurnScope};

/// Keep the EventHandler alive exactly while this document is attached.
/// FrameEventHandling holds a weak link back to the source, which itself
/// holds a frame, so scoped Interaction handles never form an Rc cycle.
struct AttachedDocument {
    host: Rc<dyn FrameHost>,
    _source: Option<components::HandlerRegistration>,
    focus_attached: bool,
    validation_attached: bool,
}

pub mod components;
#[cfg(test)]
mod gesture_tests;
#[cfg(test)]
mod frame_tests;
use components::{AttachedFrame, InteractionComponents, ValidationInput};
use std::rc::Rc;

// Scroll and focus callbacks can detach or attach a frame reentrantly.
// Readers pin membership for a turn. Only a concurrent membership change
// needs a separate list, and the entries still share the same frame units.
pub(crate) type AttachedFrames = RefCell<Rc<Vec<(InteractionFrameId, Interaction<'static>)>>>;

/// Take an Rc before calling out. A listener can replace the receiver,
/// detach the frame or start another input turn from inside Apply.
#[derive(Default)]
struct OutputDestination(RefCell<Option<PageOutputSink>>);

impl OutputDestination {
    fn Get(&self) -> Option<PageOutputSink> {
        self.0.borrow().clone()
    }

    fn Emit(&self, mutation: crate::output::OutputMutation<'_>) {
        if let Some(sink) = self.Get() {
            sink.Apply(mutation);
        }
    }
}

pub struct InteractionEngine {
    pub(crate) components: Rc<InteractionComponents>,
    markup_host: RefCell<Option<Rc<dyn crate::embedder::editing::EditingMarkupHost>>>,
    /// The attached frames; each frame's focus owners hold it weakly to reach
    /// another frame's Document (Page::MainFrame and its FrameTree).
    frames: Rc<AttachedFrames>,
    output: interaction_output::OutputUnit,
    // Assembly precedes the widget's clock and scroll preferences. Move
    // this instance into the one queue on first use, including standalone use.
    pending_detector: std::cell::Cell<Option<Box<dyn components::IGestureDetectionEngine>>>,
    event_handling: std::cell::OnceCell<crate::event_handling_unit::EventHandlingUnit>,
    /// The Page's one InteractionOutput sink; every frame attached through
    /// [`InteractionEngine::Attach`] emits through it with its frame id.
    page_output: Rc<OutputDestination>,
    /// The upward doors each frame attached through
    /// [`InteractionEngine::Attach`] was created with.
    attachments: RefCell<Vec<(InteractionFrameId, AttachedDocument)>>,
}

impl Default for InteractionEngine {
    fn default() -> Self {
        Self::new(InteractionComponents::default())
    }
}

impl InteractionEngine {
    /// Install a single graph before any document or listener scope exists.
    pub fn new(mut components: InteractionComponents) -> Self {
        Self {
            pending_detector: std::cell::Cell::new(components.gesture_detection.take()),
            components: Rc::new(components),
            markup_host: Default::default(),
            frames: Default::default(),
            output: Default::default(),
            event_handling: Default::default(),
            page_output: Default::default(),
            attachments: Default::default(),
        }
    }

    /// Installs the Page's one output sink. Frames attached before keep
    /// emitting through it: their emitters read the sink at each output.
    pub fn SetOutput(&self, output: PageOutputSink) {
        use crate::output::OutputMutation;
        let first = self.page_output.0.borrow_mut().replace(output).is_none();
        if !first {
            return;
        }
        // Install the component adapters once. A replacement during dispatch
        // only swaps the destination, never the component registrations.
        let chrome = self.page_output.clone();
        self.output.SetChromeEffectSink(Rc::new(move |effect| {
            chrome.Emit(OutputMutation::Chrome(effect));
        }));
        let cursor = self.page_output.clone();
        self.event_handling()
            .Page()
            .hit_testing
            .SetCursorSink(Rc::new(move |value| {
                cursor.Emit(OutputMutation::Cursor(value));
            }));
        let validation = self.page_output.clone();
        self.components
            .ApplyValidation(ValidationInput::Bind(Rc::new(move |value| {
                validation.Emit(OutputMutation::Validation(value));
            })));
    }

    pub fn Output(&self) -> Option<PageOutputSink> {
        self.page_output.Get()
    }

    // A Page binds its clock before the first input. A standalone engine
    // can also own a queue, which must survive later installation in a Page.
    fn event_handling(&self) -> &crate::event_handling_unit::EventHandlingUnit {
        self.event_handling.get_or_init(|| {
            crate::event_handling_unit::EventHandlingUnit::new(
                std::sync::Arc::new(crate::input_events::HostEventClock),
                Default::default(),
                self.pending_detector.take(),
            )
        })
    }

    pub fn Query(&self) -> crate::queries::PageQuery<'_> {
        crate::queries::PageQuery(self)
    }

    pub fn Bind(&self, binding: crate::mutation::PageBinding) {
        use crate::mutation::PageBinding::*;
        match binding {
            Widget { clock, preferences } => {
                self.event_handling.get_or_init(|| {
                    crate::event_handling_unit::EventHandlingUnit::new(
                        clock, preferences, self.pending_detector.take(),
                    )
                });
            }
            MarkupHost(markup_host) => *self.markup_host.borrow_mut() = Some(markup_host),
        }
    }

    pub fn ApplyPage(&self, mutation: crate::mutation::PageInteractionMutation<'_>) {
        use crate::mutation::PageInteractionMutation::*;
        match mutation {
            DetachFocus(frame) => {
                self.DetachFocus(frame);
            }
            ShowValidationMessage { document, anchor, message, sub_message } => {
                self.components.ApplyValidation(ValidationInput::Show {
                    document, anchor, message, sub_message,
                });
            }
            HideValidationMessage { document, anchor } => {
                self.components.ApplyValidation(ValidationInput::Hide { document, anchor });
            }
            HideValidationMessageImmediately => {
                self.components.ApplyValidation(ValidationInput::HideImmediately);
            }
            NotifyHistoryUserActivation(frame, now) => {
                self.event_handling()
                    .Page()
                    .NotifyHistoryUserActivation(frame, now);
            }
            ConsumeHistoryUserActivation(frame) => {
                self.event_handling()
                    .Page()
                    .ConsumeHistoryUserActivation(frame);
            }
            StopAutoscroll => self.event_handling().Page().StopAutoscroll(),
            SetProgrammaticScrollOffset {
                frame,
                node,
                offset,
                smooth,
                source_type,
            } => {
                if let Some(scroll) = &self.components.scrolling {
                    scroll.SetProgrammaticScrollOffset(frame, node, offset, smooth, source_type);
                }
            }
            UpdateCompositorScrollAnimations => {
                if let Some(scroll) = &self.components.scrolling {
                    scroll.UpdateCompositorScrollAnimations();
                }
            }
            NotifyScrollAnimationFinished(completion) => {
                if let Some(scroll) = &self.components.scrolling {
                    scroll.NotifyScrollAnimationFinished(completion);
                }
            }
        }
    }

    /// The scheduler borrows the widget stream separately from a document
    /// turn so a dispatch can synchronously re-enter Page.
    pub fn WidgetInput(&self) -> crate::input_events::WidgetInput<'_> {
        self.event_handling().MainThreadEventQueue().WidgetInput()
    }

    pub fn UpdateCursor(
        &self,
        root: InteractionFrameId,
        force: bool,
        failures: &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> crate::event_handling_unit::CursorUpdate {
        let Some(handler) = &self.components.handling else {
            return crate::event_handling_unit::CursorUpdate::NotReady;
        };
        self.EnsureScrollOwners();
        handler.UpdateCursor(components::CursorUpdateRequest {
            controllers: self.event_handling().Page(),
            root,
            force,
            failures,
        })
    }

    /// MouseEventManager::LastKnownMousePositionInViewport of `frame`'s
    /// EventHandler (mouse_event_manager.cc:659-665), None while
    /// IsMousePositionUnknown: no mouse event reached the frame yet or the
    /// last one was a mouseleave. The embedder asks it instead of keeping
    /// its own copy of the native cursor position.
    pub fn LastKnownMousePosition(&self, frame: InteractionFrameId) -> Option<gfx::PointF> {
        let handling = self.event_handling().Page().Frame(frame)?;
        let mouse = &handling.source_input.mouse;
        (!mouse.IsMousePositionUnknown()).then(|| mouse.LastKnownMousePositionInViewport())
    }

    /// LocalFrame::Init / DocumentLoader::InstallNewDocument: the frame's
    /// document is ready for input.
    fn AttachFrame(&self, frame: InteractionFrameId, interaction: Interaction<'static>) {
        self.event_handling()
            .AttachFrame(frame, interaction.units.AttachedInput());
        interaction.SetOutput(self.output.Emitter());
        // The frame's focus owners reach the Page's other frames' Documents
        // (FocusController dispatching into another frame).
        if let Some(focus) = interaction.units.Focus() {
            focus.BindPageFrames(Rc::downgrade(&self.frames));
        }
        let mut frames = self.frames.borrow_mut();
        let frames = Rc::make_mut(&mut frames);
        frames.retain(|(id, _)| *id != frame);
        frames.push((frame, interaction));
    }

    /// ◇ SynchronousMutationObserver fan-out, DidBindDocument: the attached
    /// frame's `document` became its current Document
    /// (DocumentLoader::InstallNewDocument → LocalFrame::DidAttachDocument,
    /// local_frame.cc:1021-1030). Every unit drops what it held for the
    /// previous Document, in the source's order, and the frame's observer
    /// registers with the new Document, so its removals reach the units
    /// (`NodeWillBeRemoved` / `ElementRemoved`, see
    /// `page_event_dispatcher::FrameDocumentObserver`).
    ///
    /// Call it once per Document, after `AttachFrame` and before the
    /// Document's focus navigation, pointer input and EventHandler embedding
    /// bind: those bind over the dispatch state this installs.
    fn DidBindDocument(&self, ctx: AttachedFrame<'_>) {
        let delegate = ctx.frame;
        let document = ctx.document;
        // GetEditor().Clear() (local_frame.cc:1024) and
        // Selection().DidAttachDocument (local_frame.cc:1030), with
        // InputMethodController::DidAttachDocument: ◆ EditingUnit resets the
        // frame's Editor typing state, FrameSelection and composition.
        if let Some(editing) = &self.components.editing {
            editing.Attach(ctx);
        }
        if let Some(selection) = &self.components.selection {
            selection.Attach(ctx);
        }
        // GetEventHandler().Clear() (local_frame.cc:1029,
        // event_handler.cc:327-347): ◆ EventHandlingUnit's managers and
        // timers ...
        delegate.ClearEventHandler();
        // ... and its scroll_manager_->Clear() and
        // mouse_wheel_event_manager_->Clear() (event_handler.cc:339,342):
        // ◆ ScrollingUnit drops the wheel latch and the previous Document's
        // scroll owners.
        delegate.ClearRetainedWheelTarget();
        // ◆ FocusUnit: the previous Document's focus owner and navigation.
        delegate.DidBindDocumentFocus();
        // ◆ DefaultActionsUnit: input value sanitizing for the new Document.
        if let Some(actions) = &self.components.default_actions {
            actions.BindDocument(delegate, document);
        }
        // ◆ OutputUnit: the Document's close signal leaves as an output.
        delegate.BindDocumentOutput(document);
        // ◇ SynchronousMutationObserver::SetDocument: last, once every unit
        // describes the new Document.
        delegate.ObserveDocument(document);
    }

    // LocalFrame can detach focus before the rest of the frame. Release
    // the attachment borrow before the engine can dispatch a listener.
    fn DetachFocus(&self, frame: InteractionFrameId) {
        let Some((focus_attached, validation_attached)) = self.attachments.borrow_mut().iter_mut()
            .find(|(id, _)| *id == frame)
            .map(|(_, doc)| (
                std::mem::take(&mut doc.focus_attached),
                std::mem::take(&mut doc.validation_attached),
            ))
        else { return };
        if focus_attached {
            if let Some(focus) = &self.components.focus {
                focus.Detach(frame);
            }
        }
        // ValidationMessageClient::DocumentDetached runs at the same early
        // detach point, including in a Page without FocusController.
        if validation_attached {
            self.components.ApplyValidation(ValidationInput::Detach(frame));
        }
    }

    /// LocalFrame::Detach. ◇ SynchronousMutationObserver fan-out,
    /// WillDetachDocument: the frame's observer leaves its Document first,
    /// then every unit drops the frame.
    pub fn DetachFrame(&self, frame: &InteractionFrameId) {
        let Some(delegate) = self.Frame(frame) else { return };
        delegate.StopObservingDocument();
        // A detached frame's posted task bodies die with it.
        delegate.Tasks().Clear();
        self.DetachFocus(*frame);

        // Focus and validation callbacks can detach or replace the Document.
        // Only the attachment we started with may leave the frame tree.
        if !self.IsCurrent(*frame, &delegate) {
            return;
        }
        self.attachments.borrow_mut().retain(|(id, _)| id != frame);
        Rc::make_mut(&mut self.frames.borrow_mut()).retain(|(id, _)| id != frame);
        // Keep this Document's owners alive across callbacks and drag cleanup
        // without holding a borrow of the Page's frame list.
        if let Some(handler) = &self.components.handling {
            handler.Detach(*frame);
        }
        delegate.units.event_dispatch.Detach(*frame);
        self.components.Detach(*frame);
        self.event_handling().DetachFrame(*frame, delegate.units.AttachedInput());
        // The outgoing document owns the registry. DidBindDocument runs
        // on a fresh frame and cannot cancel the previous owner's timers.
        // Clear only after unpublishing the frame, since the client can reenter.
        if let Some(controls) = delegate.units.scrolling.Scrollbars() {
            controls.Clear();
        }
    }

    fn IsCurrent(&self, frame: InteractionFrameId, interaction: &Interaction<'_>) -> bool {
        self.frames.borrow().iter().any(|(id, live)| {
            *id == frame && Rc::ptr_eq(&live.units, &interaction.units)
        })
    }

    /// Clone before dispatch. A listener may synchronously replace the
    /// document or detach this frame.
    pub(crate) fn Frame(&self, frame: &InteractionFrameId) -> Option<Interaction<'static>> {
        self.frames
            .borrow()
            .iter()
            .find(|(id, _)| id == frame)
            .map(|(_, interaction)| interaction.clone())
    }

    /// LocalFrame::LocalFrame and LocalFrame::DidAttachDocument
    /// (local_frame.cc:1021-1030): constructs `frame`'s Interaction from its
    /// upward doors (EventHandler, FrameSelection, Editor and the rest are
    /// created with the LocalFrame), attaches it, fans `document` out to
    /// every unit and binds the frame's FrameHost and clients. The one entry
    /// for every frame, the main frame and an iframe alike. Its outputs leave
    /// through the Page's one sink ([`InteractionEngine::new`]) with `frame`.
    ///
    /// The returned Interaction is the frame's (the engine holds it too);
    /// services the older per-area traits still serve are bound on it by the
    /// embedder until they move onto the doors.
    pub fn Attach(
        &self,
        frame: InteractionFrameId,
        document: &InteractionDocument,
        events: crate::embedder::DocumentEventRegistration,
        attachment: FrameAttachment,
    ) -> Interaction<'static> {
        let sink = self.page_output.clone();
        let output: InteractionOutputEmitter = std::rc::Rc::new(move |output| {
            sink.Emit(crate::output::OutputMutation::Frame { frame, mutation: output });
        });
        let attachment = clients::RoutedClients::Bind(attachment, frame, document, &self.page_output);
        let destination = Rc::downgrade(&self.page_output);
        attachment.editing.BindOutput(Rc::new(move |output| {
            if let Some(slot) = destination.upgrade() {
                slot.Emit(crate::output::OutputMutation::Editing { frame, output });
            }
        }));
        let destination = Rc::downgrade(&self.page_output);
        document.borrow_mut().BindInteractionOutput(Rc::new(move |owner, mutation| {
            if let Some(slot) = destination.upgrade() {
                slot.Emit(crate::output::OutputMutation::Frame {
                    frame,
                    mutation: crate::output::InteractionOutput::DocumentState { owner, mutation },
                });
            }
            Ok(())
        }));
        let interaction = Interaction::from_components(
            Some(Box::new(document_events::FrameInteraction::new(
                self.components.clone(),
                Rc::new(crate::event_handling_unit::FrameEventHandling::new(
                    self.event_handling().Page().clone(),
                )),
                &attachment.editing.selections,
            ))),
            output,
            None,
            attachment.editing.selections.clone(),
            events.Bind(Rc::new(SchedulerEventClock(attachment.scheduler.clone()))),
        );
        // LocalFrame::DidAttachDocument: attach, then the Document fans out
        // to every unit before anything binds over it.
        self.AttachFrame(frame, interaction.clone());
        let markup_host = self.markup_host.borrow().clone();
        let ctx = AttachedFrame {
            markup_host: markup_host.as_ref(),
            id: frame,
            frame: &interaction,
            document,
            services: &attachment,
        };
        self.DidBindDocument(ctx);
        // The LocalFrame's identity and its tree's owner doors.
        interaction.SetFrameHost(attachment.Binding(frame));
        // The older ChromeClient / FrameScheduler the units still reach,
        // answered by the new doors; task bodies stay in the frame's queue.
        let clients = std::rc::Rc::new(AttachedFrameClients {
            chrome: attachment.chrome.clone(),
            scheduler: attachment.scheduler.clone(),
            tasks: interaction.Tasks().clone(),
        });
        interaction.SetFrameClients(FrameClients {
            chrome: clients.clone(),
            scheduler: clients,
        });
        // LocalFrame::Client(): anchors and form submission navigate through
        // the frame's LocalFrameClient.
        interaction.SetLocalFrameClient(attachment.client.clone());
        interaction.units.event_dispatch.Attach(frame, document);
        if let Some(hit) = &self.components.hit_testing {
            hit.Attach(ctx);
        }
        if let Some(input) = self
            .components
            .scrolling
            .as_ref()
            .and_then(|scroll| scroll.Attach(ctx))
        {
            interaction.units.scrolling.Attach(input);
        }
        if let Some(actions) = &self.components.default_actions {
            actions.Attach(ctx);
        }
        let source = self
            .components
            .handling
            .as_ref()
            .and_then(|handler| handler.Attach(ctx));
        if let Some(actions) = &self.components.default_actions {
            actions.AttachControls(ctx);
        }
        // Both clients may detach the Document synchronously. Publish each
        // registration before its callback and keep frame views out of it.
        let actions = self.components.default_actions.as_deref();
        let validation_attached = actions.is_some();
        let attached = AttachedDocument {
            host: attachment.host.clone(),
            _source: source,
            focus_attached: false,
            validation_attached,
        };
        {
            let mut attachments = self.attachments.borrow_mut();
            attachments.retain(|(id, _)| *id != frame);
            attachments.push((frame, attached));
        }
        if let Some(actions) = actions {
            actions.ApplyValidation(ValidationInput::Attach(ctx));
        }
        if let Some(focus) = &self.components.focus {
            // A replacement can reuse the frame id while installing new owners.
            let current = self.IsCurrent(frame, &interaction);
            let attach = current && self.attachments.borrow_mut().iter_mut()
                .find(|(id, _)| *id == frame)
                .is_some_and(|(_, doc)| {
                    if validation_attached && !doc.validation_attached {
                        return false;
                    }
                    doc.focus_attached = true;
                    true
                });
            if attach {
                focus.Attach(ctx);
            }
        }
        interaction
    }

    /// LocalFrame callbacks already in a listener turn. A removed target
    /// receives nothing. Leave pending form submissions to the outer turn,
    /// which may still be borrowing the frame's fragments.
    pub fn ApplyInTurn(
        &self,
        frame: InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<(), InteractionError> {
        if let Some(delegate) = self.Frame(&frame) {
            delegate.Apply(mutation, turn)?;
        }
        Ok(())
    }

    /// The input door of the Page's engine: one mutation of `frame` applied
    /// through the frame's `Interaction::Apply`. When the turn lends a
    /// script runtime (the caller is already inside script, or the embedder
    /// opened the frame Window's realm around the turn), the frame's
    /// listeners run in it through the Window's `WindowEventListeners`; a
    /// turn lending none reaches no author listener.
    pub fn Apply(
        &self,
        frame: InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
    ) -> Result<InteractionResult, InteractionError> {
        let delegate = self.Frame(&frame).ok_or(InteractionError::DetachedFrame)?;
        let (document, script) = (turn.document, turn.script);
        // A turn over resident fragments (input, hover) borrows the frame's
        // layout until it returns; its form submissions complete through
        // `CompleteFormSubmissions` once the embedder released that borrow.
        let lends_fragments = turn.fragments.is_some();
        let result = delegate.Apply(mutation, turn);
        if !lends_fragments {
            Self::CompleteFrameFormSubmissions(&delegate, document, script);
        }
        result
    }

    /// HTMLFormElement submissions `frame`'s last turn prepared that wait for
    /// Document::UpdateStyleAndLayout (ConstructEntryList after the
    /// lifecycle), completed in the same listener turn: the embedder calls
    /// this after an input turn, once the turn's fragment borrow is gone.
    pub fn CompleteFormSubmissions(
        &self,
        frame: InteractionFrameId,
        turn: TurnScope<'_>,
    ) -> Result<(), InteractionError> {
        let delegate = self.Frame(&frame).ok_or(InteractionError::DetachedFrame)?;
        Self::CompleteFrameFormSubmissions(&delegate, turn.document, turn.script);
        Ok(())
    }

    /// Whether `frame` holds form submissions waiting for
    /// [`InteractionEngine::CompleteFormSubmissions`].
    pub fn HasPendingFormSubmissions(&self, frame: InteractionFrameId) -> bool {
        self.Frame(&frame)
            .is_some_and(|interaction| interaction.HasPendingFormSubmissions())
    }

    fn CompleteFrameFormSubmissions(
        delegate: &Interaction<'static>,
        document: &InteractionDocument,
        script: Option<&dyn crate::mutation::ScriptInvocation>,
    ) {
        match script {
            Some(script) => delegate
                .WithScriptInvocation(script)
                .CompleteFormSubmissions(document),
            None => delegate.CompleteFormSubmissions(document),
        }
    }
    /// FrameCaret::UpdateAppearance / DragCaret and LayoutSelection::Commit's
    /// paint invalidation for `frame` (frame_caret.cc, layout_selection.cc),
    /// run once per lifecycle and per input; `restart_blink` restarts the
    /// caret blink (FrameCaret::ResetBlinking). True when the frame's editing
    /// paint changed (its paint is invalidated and a visual update was
    /// scheduled).
    pub fn UpdateAppearance(&self, frame: InteractionFrameId, restart_blink: bool) -> bool {
        self.Frame(&frame).is_some_and(|frame| {
            self.components
                .editing
                .as_ref()
                .is_some_and(|editor| editor.UpdateAppearance(&frame, restart_blink))
        })
    }

    /// The Page's per-BeginFrame animation tick of the ProgrammaticScroll-
    /// Animators and user ScrollAnimators (ProgrammaticScrollAnimator /
    /// ScrollAnimator::TickAnimation through LocalFrameView::
    /// UpdateAnimations / PageAnimator::ServiceScriptedAnimations) of every
    /// attached frame. True when an animation still runs and asks for the
    /// next frame.
    pub fn TickAnimations(
        &self,
        now: interaction_scrolling::core::frame::local_frame_scroll::TimeTicks,
    ) -> bool {
        self.components
            .scrolling
            .as_ref()
            .is_some_and(|scroll| scroll.TickAnimations(now))
    }

    /// EventHandler construction for each attached frame's current layout
    /// viewport (event_handler.cc:284): every frame whose view changed
    /// assembles its ScrollManager, user ScrollAnimators and
    /// MouseWheelEventManager, after the Page's AutoscrollController exists.
    /// The embedder calls it before an input turn borrows the frames'
    /// fragments.
    pub fn EnsureScrollOwners(&self) {
        let Some(scroll) = &self.components.scrolling else { return };
        let autoscroll = self.EnsureAutoscrollController();
        // A callback can replace or detach a document. Pin membership for
        // this pass without borrowing the live list across a callback.
        let frames = Rc::clone(&self.frames.borrow());
        for (id, frame) in frames.iter() {
            // Only search the live list if reentry changed its membership.
            if !Rc::ptr_eq(&frames, &self.frames.borrow()) && !self.IsCurrent(*id, frame) {
                continue;
            }
            scroll.EnsureFrameScroll(components::ScrollFrame {
                id: *id,
                frame,
                autoscroll: autoscroll.as_ref(),
            });
        }
    }

    /// Page::GetAutoscrollController (page.h autoscroll_controller_).
    /// Only a handler with native autoscroll binds a controller. Layout
    /// receives its destruction callback, never the widget's input managers.
    fn EnsureAutoscrollController(&self) -> Option<Rc<dyn layout::queries::LayoutAutoscrollController>> {
        let handler = self.components.handling.as_ref()?;
        let page = self.event_handling().Page();
        if page.AutoscrollServices().is_none() {
            let host = self.attachments.borrow().first()?.1.host.clone();
            handler.BindAutoscroll(components::AutoscrollBinding {
                host,
                controllers: page,
                output: &self.output,
            });
        }
        Some(page.AutoscrollServices()?.clone())
    }

    /// Page::Animate's AutoscrollController::Animate runs in the frame of
    /// the autoscrolling LayoutObject (autoscroll_controller.cc Animate):
    /// that frame, while a selection or drag autoscroll needs the
    /// animation. The embedder applies `SelectionAutoscroll(now)` to it once
    /// per BeginFrame.
    pub fn AutoscrollAnimationFrame(&self) -> Option<InteractionFrameId> {
        // The engine may reenter and change frame membership. Query it
        // before borrowing the list and validate against the live frames.
        let target = self.event_handling().Page().AutoscrollServices()?.AnimationFrame()?;
        self.frames.borrow().iter().any(|(id, _)| *id == target).then_some(target)
    }

    fn ListensForPostLayoutHover(&self) -> bool {
        self.components
            .handling
            .as_ref()
            .is_some_and(|handler| handler.ListensForPostLayoutHover())
    }

    /// MouseEventManager::HoverStateDirty of `frame` (the local root's
    /// EventHandler, mouse_event_manager.cc:437-440): a scroll that ended
    /// marked it (ScrollableArea::OnScrollFinished →
    /// EventHandler::MarkHoverStateDirty); the embedder then runs
    /// `RecomputeMouseHoverState` (LocalFrameView::RunPostLifecycleSteps →
    /// EventHandler::RecomputeMouseHoverStateIfNeeded).
    pub fn HoverStateDirty(&self, frame: InteractionFrameId) -> bool {
        if !self.ListensForPostLayoutHover() {
            return false;
        }
        self.event_handling()
            .Page()
            .Frame(frame)
            .is_some_and(|handling| handling.source_input.mouse.HoverStateDirty())
    }

    /// EventHandler::MayUpdateHoverWhenContentUnderMouseChanged of `frame`
    /// (event_handler.cc → MouseEventManager::
    /// MayUpdateHoverWhenContentUnderMouseChanged, mouse_event_manager.cc):
    /// content under a known mouse position changed (LocalFrameView::
    /// PerformPostLayoutTasks, kLayoutOrStyleChanged), so the local root's
    /// hover state is dirty for the next BeginFrame. A mouse outside the
    /// view (IsMousePositionUnknown) marks nothing. Returns whether it
    /// marked.
    pub fn MayUpdateHoverWhenContentUnderMouseChanged(&self, frame: InteractionFrameId) -> bool {
        if !self.ListensForPostLayoutHover() {
            return false;
        }
        let Some(handling) = self.event_handling().Page().Frame(frame) else {
            return false;
        };
        let mouse = &handling.source_input.mouse;
        if mouse.IsMousePositionUnknown() {
            return false;
        }
        mouse.MarkHoverStateDirty();
        true
    }

    /// Document::ClearFocusedElementIfNeeded of `frame`'s Document
    /// (document.cc:3207-3214), called at the end of LocalFrameView::
    /// UpdateStyleAndLayout once all layout is finished
    /// (local_frame_view.cc:3510-3514): a focused element that is no longer
    /// focusable starts the Document's clear-focused-element timer, whose
    /// task blurs it (`InteractionMutation::RunTask`).
    pub fn ClearFocusedElementIfNeeded(&self, frame: InteractionFrameId) {
        if let (Some(focus), Some(interaction)) = (&self.components.focus, self.Frame(&frame)) {
            focus.ClearIfNeeded(&interaction);
        }
    }

    /// MouseEventManager::IsMousePositionUnknown of `frame`
    /// (mouse_event_manager.cc:659-661): the last mouse event left the view
    /// or none arrived yet.
    pub fn IsMousePositionUnknown(&self, frame: InteractionFrameId) -> bool {
        self.event_handling()
            .Page()
            .Frame(frame)
            .map_or(true, |handling| {
                handling.source_input.mouse.IsMousePositionUnknown()
            })
    }

    /// WidgetInputHandlerManager's main-thread hit test for the compositor's
    /// scroll (ScrollManager / EventHandler::HitTestResultAtLocation, then
    /// the first wheel-scrollable area of the hit node's chain): the scroll
    /// container's compositor element under `point` in `frame`, after the
    /// local root's PrePaintClean barrier, read through one view.
    pub fn ScrollableContainerAt(
        &self,
        frame: InteractionFrameId,
        point: layout::values::Offset,
    ) -> Result<Option<foundation::CompositorElementId>, InteractionError> {
        let binding = self
            .Frame(&frame)
            .and_then(|delegate| delegate.FrameHost())
            .ok_or(InteractionError::DetachedFrame)?;
        match &self.components.hit_testing {
            Some(engine) => engine.FrameScrollContainer(&binding, point),
            None => Ok(None),
        }
    }

    /// The Page lifecycle's end for `frame` (LocalFrameView::
    /// UpdateAllLifecyclePhases's post-lifecycle steps the Page controllers
    /// run: ValidationMessageClientImpl::UpdatePrePaint's CheckAnchorStatus
    /// and LayoutOverlay). The Page's one bubble follows its anchor in
    /// whichever frame owns it.
    pub fn DidUpdateLifecycle(&self, _frame: InteractionFrameId) {
        self.components.ApplyValidation(ValidationInput::PrePaint);
    }
}

impl crate::queries::PageQuery<'_> {
    pub fn IsActive(&self) -> bool {
        self.0
            .components
            .focus
            .as_ref()
            .is_some_and(|focus| focus.IsActive())
    }

    pub fn IsFocused(&self) -> bool {
        self.0
            .components
            .focus
            .as_ref()
            .is_some_and(|focus| focus.IsFocused())
    }

    pub fn CurrentCursor(&self) -> crate::cursor::Cursor {
        self.0.event_handling().Page().hit_testing.CurrentCursor()
    }

    /// A non-owning lifetime probe for the Page teardown regression test.
    /// Only the liveness checks escape, never the controllers themselves.
    #[doc(hidden)]
    pub fn ControllerLivenessForTesting(
        &self,
        frame: InteractionFrameId,
    ) -> Option<impl Fn() -> (bool, bool) + 'static> {
        let inputs = std::rc::Rc::downgrade(self.0.event_handling().Page());
        let scroll = self
            .0
            .components
            .scrolling
            .as_ref()?
            .AnimatorLiveness(frame)?;
        Some(move || (inputs.strong_count() != 0, scroll()))
    }
}
