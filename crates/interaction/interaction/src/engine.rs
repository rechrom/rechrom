//! `InteractionEngine`: the Page-facing interaction entity.
//!
//! See `crates/interaction/README.md` ("Ownership and call graph", plan step
//! B1). The engine owns one entry per LocalFrame document, created by
//! [`InteractionEngine::Attach`], and takes every input, timer and task as
//! an [`InteractionMutation`] through [`InteractionEngine::Apply`], one turn
//! of the frame with the script runtime its [`TurnScope`] lends. Every
//! frame's outputs leave through the Page's one sink with the frame's id.

pub(crate) mod lifecycle;
use std::cell::RefCell;

use crate::frame::Interaction;
use crate::frame_attachment::{
    AttachedFrameClients, FrameAttachment, PageOutputSink, SchedulerEventClock,
};
use crate::frame_host::{FrameClients, FrameHostBinding};
use crate::interaction_contract::{InteractionDocument, InteractionOutputEmitter, InteractionResult};
use crate::mutation::InteractionBinding;
use crate::native_interaction::InteractionError;
use interaction_hit_testing::frame::{FrameTreeChildFrames, LifecycleTarget};

pub use crate::mutation::{InteractionFrameId, InteractionMutation, TurnScope};

/// Keep the EventHandler alive exactly while this document is attached.
/// FrameEventHandling holds a weak link back to the source, which itself
/// holds a frame, so scoped Interaction handles never form an Rc cycle.
struct AttachedDocument {
    services: FrameAttachment,
    _source: std::rc::Rc<crate::event_handling_unit::event_handler_binding::PageEventHandlerSource>,
}

/// Entry points used by a shared Page even when it has no input queue.
/// Constructing the engine installs the unit implementations together.
/// No callback owns a Page, a Document or a frame borrow.
struct PageOperations {
    apply: fn(&InteractionEngine, crate::mutation::PageInteractionMutation<'_>),
    detach: fn(&InteractionEngine, &InteractionFrameId),
    clear_focus: fn(&InteractionEngine, InteractionFrameId),
    after_layout: fn(&InteractionEngine, InteractionFrameId),
    cursor: fn(
        &InteractionEngine, InteractionFrameId, bool,
        &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> crate::event_handling_unit::CursorUpdate,
}

impl PageOperations {
    const FULL: Self = Self {
        apply: InteractionEngine::DispatchPageMutation,
        detach: InteractionEngine::DetachFrameUnits,
        clear_focus: |engine, frame| {
            if let Some(interaction) = engine.Frame(&frame) {
                interaction.ClearFocusedElementIfNeeded();
            }
        },
        after_layout: |engine, _| engine.focus.ValidationMessageClient().UpdatePrePaint(),
        cursor: |engine, root, force, failures| {
            engine.EnsureScrollOwners();
            engine.event_handling.Page().UpdateCursor(root, force, failures)
        },
    };
}

pub struct InteractionEngine {
    operations: &'static PageOperations,
    /// The attached frames; each frame's focus owners hold it weakly to reach
    /// another frame's Document (Page::MainFrame and its FrameTree).
    frames: std::rc::Rc<RefCell<Vec<(InteractionFrameId, Interaction<'static>)>>>,
    output: interaction_output::OutputUnit,
    event_handling: crate::event_handling_unit::EventHandlingUnit,
    event_dispatch: crate::event_dispatch_unit::EventDispatchUnit,
    focus: crate::focus_unit::FocusUnit,
    editing: crate::editing_unit::EditingUnit,
    scrolling: crate::scrolling_unit::ScrollingUnit,
    /// The Page's one InteractionOutput sink; every frame attached through
    /// [`InteractionEngine::Attach`] emits through it with its frame id.
    page_output: std::rc::Rc<RefCell<Option<PageOutputSink>>>,
    /// The upward doors each frame attached through
    /// [`InteractionEngine::Attach`] was created with.
    attachments: RefCell<Vec<(InteractionFrameId, AttachedDocument)>>,
}

impl Default for InteractionEngine {
    fn default() -> Self {
        Self::WithEventHandling(Default::default())
    }
}

impl InteractionEngine {
    /// The Page's engine with its one output sink (WebViewImpl's Page owns
    /// one set of page-level controllers for every LocalFrame).
    pub fn new(output: PageOutputSink) -> Self {
        Self::default().WithOutput(output)
    }

    /// This engine with the Page's one output sink installed.
    pub fn WithOutput(self, output: PageOutputSink) -> Self {
        self.SetOutput(output);
        self
    }

    /// Installs the Page's one output sink. Frames attached before keep
    /// emitting through it: their emitters read the sink at each output.
    pub fn SetOutput(&self, output: PageOutputSink) {
        *self.page_output.borrow_mut() = Some(output);
    }

    /// The engine of a widget's first Document: its EventHandlingUnit
    /// constructs the widget's MainThreadEventQueue over `input_clock`.
    pub fn ForWidget(
        input_clock: std::sync::Arc<dyn crate::host_event_clock::HostInputClock>,
        preferences: crate::embedder::InputPreferences,
    ) -> Self {
        Self::WithEventHandling(crate::event_handling_unit::EventHandlingUnit::new(
            input_clock, preferences,
        ))
    }

    fn WithEventHandling(event_handling: crate::event_handling_unit::EventHandlingUnit) -> Self {
        Self {
            operations: &PageOperations::FULL,
            frames: Default::default(),
            output: Default::default(),
            event_handling,
            event_dispatch: Default::default(),
            focus: Default::default(),
            editing: Default::default(),
            scrolling: Default::default(),
            page_output: Default::default(),
            attachments: Default::default(),
        }
    }

    pub fn Query(&self) -> crate::queries::PageQuery<'_> {
        crate::queries::PageQuery(self)
    }

    pub fn Bind(&self, binding: crate::mutation::PageBinding) {
        use crate::mutation::PageBinding::*;
        match binding {
            Cursor(sink) => self.event_handling.Page().hit_testing.SetCursorSink(sink),
            Chrome(sink) => self.output.SetChromeEffectSink(sink),
            Validation(sink) => self.focus.ValidationMessageClient().SetSink(sink),
            MarkupSerializer(serializer) => self.editing.SetMarkupSerializer(serializer),
        }
    }

    pub fn ApplyPage(&self, mutation: crate::mutation::PageInteractionMutation<'_>) {
        (self.operations.apply)(self, mutation)
    }

    fn DispatchPageMutation(&self, mutation: crate::mutation::PageInteractionMutation<'_>) {
        use crate::mutation::PageInteractionMutation::*;
        match mutation {
            DetachFocus(frame) => self.focus.DetachFrame(frame),
            ShowValidationMessage { document, anchor, message, sub_message } => {
                self.focus.ValidationMessageClient()
                    .ShowValidationMessage(document, anchor, message, sub_message);
            }
            HideValidationMessage { document, anchor } => {
                self.focus.ValidationMessageClient().HideValidationMessage(document, anchor);
            }
            HideValidationMessageImmediately => {
                self.focus.ValidationMessageClient().HideValidationMessageImmediately();
            }
            NotifyHistoryUserActivation(frame, now) => {
                self.event_handling.Page().NotifyHistoryUserActivation(frame, now);
            }
            ConsumeHistoryUserActivation(frame) => {
                self.event_handling.Page().ConsumeHistoryUserActivation(frame);
            }
            StopAutoscroll => self.event_handling.Page().StopAutoscroll(),
            SetProgrammaticScrollOffset { frame, node, offset, smooth, source_type } => {
                self.scrolling.SetProgrammaticScrollOffset(frame, node, offset, smooth, source_type);
            }
            UpdateCompositorScrollAnimations => self.scrolling.UpdateCompositorScrollAnimations(),
            NotifyScrollAnimationFinished(completion) => {
                self.scrolling.NotifyScrollAnimationFinished(completion);
            }
        }
    }

    /// The scheduler borrows the widget stream separately from a document
    /// turn so a dispatch can synchronously re-enter Page.
    pub fn WidgetInput(&self) -> crate::input_events::WidgetInput<'_> {
        self.event_handling.MainThreadEventQueue().WidgetInput()
    }

    pub fn UpdateCursor(
        &self,
        root: InteractionFrameId,
        force: bool,
        failures: &mut Vec<crate::hit_testing_unit::cursor::ResidentCursorImageFailure>,
    ) -> crate::event_handling_unit::CursorUpdate {
        (self.operations.cursor)(self, root, force, failures)
    }

    /// MouseEventManager::LastKnownMousePositionInViewport of `frame`'s
    /// EventHandler (mouse_event_manager.cc:659-665), None while
    /// IsMousePositionUnknown: no mouse event reached the frame yet or the
    /// last one was a mouseleave. The embedder asks it instead of keeping
    /// its own copy of the native cursor position.
    pub fn LastKnownMousePosition(&self, frame: InteractionFrameId) -> Option<gfx::PointF> {
        let handling = self.event_handling.Page().Frame(frame)?;
        let mouse = &handling.source_input.mouse;
        (!mouse.IsMousePositionUnknown()).then(|| mouse.LastKnownMousePositionInViewport())
    }

    /// LocalFrame::Init / DocumentLoader::InstallNewDocument: the frame's
    /// document is ready for input.
    fn AttachFrame(&self, frame: InteractionFrameId, interaction: Interaction<'static>) {
        // LocalFrame::DidAttachDocument. A replacement Document inherits
        // the owning widget's settings, including in child frames.
        let preferences = self.event_handling.Page().preferences;
        let editing = interaction.FrameEditing();
        editing.editor.keyboard_preferences.set(preferences.keyboard);
        editing.editor.page_overlap_limit.set(preferences.scroll.page_overlap_limit);
        interaction.FormControlState().input_preferences.set(preferences);
        self.event_handling
            .AttachFrame(frame, interaction.FrameEventHandling());
        self.event_dispatch
            .AttachFrame(frame, interaction.FrameEventDispatch());
        self.editing.AttachFrame(frame, editing);
        interaction.SetOutput(self.output.Emitter());
        // The frame's focus owners reach the Page's other frames' Documents
        // (FocusController dispatching into another frame).
        interaction
            .units
            .focus
            .BindPageFrames(std::rc::Rc::downgrade(&self.frames));
        let mut frames = self.frames.borrow_mut();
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
    fn DidBindDocument(
        &self,
        frame: InteractionFrameId,
        document: &InteractionDocument,
    ) {
        let Some(delegate) = self.Frame(&frame) else {
            return;
        };
        // GetEditor().Clear() (local_frame.cc:1024) and
        // Selection().DidAttachDocument (local_frame.cc:1030), with
        // InputMethodController::DidAttachDocument: ◆ EditingUnit resets the
        // frame's Editor typing state, FrameSelection and composition.
        self.editing.DidBindDocument(frame);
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
        delegate.BindDocumentDefaultActions(document);
        // ◆ OutputUnit: the Document's close signal leaves as an output.
        delegate.BindDocumentOutput(document);
        // ◇ SynchronousMutationObserver::SetDocument: last, once every unit
        // describes the new Document.
        delegate.ObserveDocument(document);
    }

    /// LocalFrame::Detach. ◇ SynchronousMutationObserver fan-out,
    /// WillDetachDocument: the frame's observer leaves its Document first,
    /// then every unit drops the frame.
    pub fn DetachFrame(&self, frame: &InteractionFrameId) {
        (self.operations.detach)(self, frame)
    }

    fn DetachFrameUnits(&self, frame: &InteractionFrameId) {
        if let Some(delegate) = self.Frame(frame) {
            delegate.StopObservingDocument();
            // A detached frame's posted task bodies die with it; their
            // handles run nothing afterwards.
            delegate.Tasks().Clear();
        }
        self.attachments.borrow_mut().retain(|(id, _)| id != frame);
        self.frames.borrow_mut().retain(|(id, _)| id != frame);
        self.focus.DetachFrame(*frame);
        self.event_handling.DetachFrame(*frame);
        self.event_dispatch.DetachFrame(*frame);
        self.editing.DetachFrame(*frame);
        self.scrolling.DetachFrame(*frame);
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
        attachment: FrameAttachment,
    ) -> Interaction<'static> {
        let sink = self.page_output.clone();
        let output: InteractionOutputEmitter = std::rc::Rc::new(move |output| {
            let sink = sink.borrow().clone();
            if let Some(sink) = sink {
                sink(frame, output);
            }
        });
        let interaction = Interaction::WithSelectionState(
            output,
            None,
            attachment.editing.selections.clone(),
            std::rc::Rc::new(SchedulerEventClock(attachment.scheduler.clone())),
        );
        // LocalFrame::DidAttachDocument: attach, then the Document fans out
        // to every unit before anything binds over it.
        self.AttachFrame(frame, interaction.clone());
        self.DidBindDocument(frame, document);
        // The LocalFrame's identity and its tree's owner doors.
        interaction.Bind(InteractionBinding::FrameHost(FrameHostBinding {
            frame,
            host: attachment.host.clone(),
        }));
        // The older ChromeClient / FrameScheduler the units still reach,
        // answered by the new doors; task bodies stay in the frame's queue.
        let clients = std::rc::Rc::new(AttachedFrameClients {
            chrome: attachment.chrome.clone(),
            scheduler: attachment.scheduler.clone(),
            tasks: interaction.Tasks().clone(),
        });
        interaction.Bind(InteractionBinding::FrameClients(FrameClients {
            chrome: clients.clone(),
            scheduler: clients,
        }));
        // LocalFrame::Client(): anchors and form submission navigate through
        // the frame's LocalFrameClient.
        interaction.SetLocalFrameClient(attachment.client.clone());
        // The frame view's ProgrammaticScrollAnimators over the frame's doors
        // (its ScrollManager assembles with its first layout viewport,
        // `EnsureScrollOwners`), and the ScrollableArea scrollbar controls
        // the pointer managers drive.
        self.scrolling.InstallFrame(
            interaction_scrolling::core::frame::local_frame_scroll::FrameScrollDoors {
                frame,
                host: attachment.host.clone(),
                scheduler: attachment.scheduler.clone(),
            },
            document.borrow().GetDocument().RootHandle(),
        );
        interaction.BindPointerInput();
        // Element's popover / dialog task runner (kMiscPlatformAPI) is the
        // frame's FrameScheduler.
        interaction_default::default_actions_unit::popup_lifecycle::InstallPopupLifecycleServices(
            document,
            frame,
            attachment.host.clone(),
            attachment.scheduler.clone(),
        );
        // The frame's EventHandler (its timers on the FrameScheduler, the
        // managers' LocalFrameView) over the new Document.
        let source = crate::event_handling_unit::AttachEventHandler(&interaction, frame, document, &attachment);
        // SelectType's frame services (LocalFrame / LocalFrameView of the
        // Document).
        interaction.BindSelectControls(
            document,
            FrameHostBinding {
                frame,
                host: attachment.host.clone(),
            },
        );
        // FocusController::FrameAttached, the frame's FrameSelection /
        // FrameCaret and the Page's ValidationMessageClient.
        let serializer = self
            .editing
            .MarkupSerializer()
            .expect("InstallMarkupSerializer runs before the first frame attaches");
        self.focus
            .AttachFrame(frame, &interaction, document, &attachment, serializer);
        let mut attachments = self.attachments.borrow_mut();
        attachments.retain(|(id, _)| *id != frame);
        attachments.push((frame, AttachedDocument { services: attachment, _source: source }));
        drop(attachments);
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
        self.Frame(&frame)
            .is_some_and(|frame| (frame.units.operations.update_appearance)(&frame, restart_blink))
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
        self.scrolling.TickAnimations(now)
    }

    /// EventHandler construction for each attached frame's current layout
    /// viewport (event_handler.cc:284): every frame whose view changed
    /// assembles its ScrollManager, user ScrollAnimators and
    /// MouseWheelEventManager, after the Page's AutoscrollController exists.
    /// The embedder calls it before an input turn borrows the frames'
    /// fragments.
    pub fn EnsureScrollOwners(&self) {
        let Some(autoscroll) = self.EnsureAutoscrollController() else {
            return;
        };
        let frames: Vec<(InteractionFrameId, Interaction<'static>)> =
            self.frames.borrow().iter().cloned().collect();
        for (frame, interaction) in frames {
            self.scrolling
                .EnsureFrameScroll(frame, &interaction, &autoscroll);
        }
    }

    /// Page::GetAutoscrollController (page.h autoscroll_controller_): the
    /// Page's one AutoscrollController with its host (the local root's
    /// WebFrameWidget and the Page's ChromeClient), created once the local
    /// root is attached.
    fn EnsureAutoscrollController(
        &self,
    ) -> Option<std::rc::Rc<crate::event_handling_unit::mouse_autoscroll::PageMouseAutoscroll>> {
        let page = self.event_handling.Page().clone();
        if let Some(existing) = page.autoscroll_services.borrow().clone() {
            return Some(existing);
        }
        let host = self
            .attachments
            .borrow()
            .first()
            .map(|(_, attached)| attached.services.host.clone())?;
        let root = FrameHostBinding {
            frame: host.Root(),
            host,
        };
        let stop = crate::event_handling_unit::event_handler_frame::PageAutoscrollHost(
            root,
            &page,
            Some(self.output.Emitter()),
        );
        let autoscroll = crate::event_handling_unit::mouse_autoscroll::PageMouseAutoscroll::new(
            page.autoscroll_controller.clone(),
            stop,
        );
        *page.autoscroll_services.borrow_mut() = Some(autoscroll.clone());
        Some(autoscroll)
    }

    /// Page::Animate's AutoscrollController::Animate runs in the frame of
    /// the autoscrolling LayoutObject (autoscroll_controller.cc Animate):
    /// that frame, while a selection or drag autoscroll needs the
    /// animation. The embedder applies `SelectionAutoscroll(now)` to it once
    /// per BeginFrame.
    pub fn AutoscrollAnimationFrame(&self) -> Option<InteractionFrameId> {
        let owner = self
            .event_handling
            .Page()
            .autoscroll_services
            .borrow()
            .clone()?;
        self.frames
            .borrow()
            .iter()
            .map(|(id, _)| *id)
            .find(|id| owner.NeedsAnimationInFrame(*id as usize))
    }

    /// MouseEventManager::HoverStateDirty of `frame` (the local root's
    /// EventHandler, mouse_event_manager.cc:437-440): a scroll that ended
    /// marked it (ScrollableArea::OnScrollFinished →
    /// EventHandler::MarkHoverStateDirty); the embedder then runs
    /// `RecomputeMouseHoverState` (LocalFrameView::RunPostLifecycleSteps →
    /// EventHandler::RecomputeMouseHoverStateIfNeeded).
    pub fn HoverStateDirty(&self, frame: InteractionFrameId) -> bool {
        self.event_handling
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
        let Some(handling) = self.event_handling.Page().Frame(frame) else {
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
        (self.operations.clear_focus)(self, frame)
    }

    /// MouseEventManager::IsMousePositionUnknown of `frame`
    /// (mouse_event_manager.cc:659-661): the last mouse event left the view
    /// or none arrived yet.
    pub fn IsMousePositionUnknown(&self, frame: InteractionFrameId) -> bool {
        self.event_handling
            .Page()
            .Frame(frame)
            .map_or(true, |handling| handling.source_input.mouse.IsMousePositionUnknown())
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
        use crate::hit_testing_unit::cursor::{
            PreparedResidentCursorQuery, QueryPreparedResidentScrollContainer,
        };
        let binding = self
            .Frame(&frame)
            .and_then(|delegate| delegate.FrameHost())
            .ok_or(InteractionError::DetachedFrame)?;
        binding
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(|_| InteractionError::LifecycleNotReady)?;
        let result = binding
            .ReadView(|view| {
                let output = view.LayoutOutput()?;
                let retained = view.LayoutResult()?;
                let fragments =
                    layout::result::PaintFragmentCursor::TryFromHandle(retained.Handle())?;
                let child_frames = FrameTreeChildFrames { tree: view.tree };
                let query = PreparedResidentCursorQuery {
                    frame_size: view.view.physical_size,
                    layout: output,
                    fragments,
                    paint: view.paint,
                    paths: view.paths,
                    lifecycle_clean: view.IsPrePaintClean(),
                    child_frames: &child_frames,
                    native_paths: view.native_paths.clone(),
                    editing_positions: view.editing_positions.clone(),
                };
                Some(QueryPreparedResidentScrollContainer(view.document, point, query))
            })
            .map_err(|_| InteractionError::DetachedFrame)?;
        match result {
            Some(Ok(container)) => Ok(container),
            Some(Err(error)) => Err(InteractionError::SourceInput(format!(
                "scroll container hit test: {error:?}"
            ))),
            None => Err(InteractionError::LifecycleNotReady),
        }
    }

    /// The Page lifecycle's end for `frame` (LocalFrameView::
    /// UpdateAllLifecyclePhases's post-lifecycle steps the Page controllers
    /// run: ValidationMessageClientImpl::UpdatePrePaint's CheckAnchorStatus
    /// and LayoutOverlay). The Page's one bubble follows its anchor in
    /// whichever frame owns it.
    pub fn DidUpdateLifecycle(&self, frame: InteractionFrameId) {
        (self.operations.after_layout)(self, frame)
    }
}

impl crate::queries::PageQuery<'_> {
    pub fn IsActive(&self) -> bool {
        self.0.focus.Controller().is_some_and(|controller| controller.IsActive())
    }

    pub fn IsFocused(&self) -> bool {
        self.0.focus.Controller().is_some_and(|controller| controller.IsFocused())
    }

    pub fn CurrentCursor(&self) -> crate::cursor::Cursor {
        self.0.event_handling.Page().hit_testing.CurrentCursor()
    }

    /// A non-owning lifetime probe for the Page teardown regression test.
    /// Only the liveness checks escape, never the controllers themselves.
    #[doc(hidden)]
    pub fn ControllerLivenessForTesting(
        &self,
        frame: InteractionFrameId,
    ) -> Option<impl Fn() -> (bool, bool) + 'static> {
        let inputs = std::rc::Rc::downgrade(self.0.event_handling.Page());
        let scroll = std::rc::Rc::downgrade(&self.0.scrolling.UserScrollAnimators(frame)?);
        Some(move || (inputs.strong_count() != 0, scroll.strong_count() != 0))
    }
}
