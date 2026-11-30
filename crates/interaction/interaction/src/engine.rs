//! `InteractionEngine`: the Page-facing interaction entity.
//!
//! See `crates/interaction/README.md` ("Ownership and call graph", plan step
//! B1). The engine owns one entry per LocalFrame document and takes every
//! input, timer and task as an [`InteractionMutation`] through
//! [`InteractionEngine::Advance`]. Listeners, the document lifecycle and every
//! output run through the one injected service, [`DispatchHost`].
//!
//! Until the C steps move each unit in, a frame entry delegates to that
//! frame's current `Interaction`; the C steps replace the delegate unit by
//! unit without changing this surface.

use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

use crate::native_interaction::InteractionError;
use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::InputEvent;
use crate::{
    frame::InteractionFragmentSource,
    interaction_contract::{InteractionDocument, InteractionResult},
    page_interaction::Interaction,
};
use interaction_default::default_actions_unit::popup_lifecycle::PopupTask;
use crate::scrolling_unit::pointer_scroll_controls::ScrollbarTimerTask;
use crate::core::input::event_handler::EventHandlerTimerTask;
use interaction_default::core::page::drag_controller::{DragTargetAction, DragTargetOperation};
use interaction_event_dispatch::core::clipboard::data_transfer::DragOperation;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

/// Identity of one LocalFrame: the Page frame tree's frame token.
pub type InteractionFrameId = u64;

/// What one `Advance` call asks the engine to do.
pub enum InteractionMutation<'m> {
    /// A host input event (WebFrameWidgetImpl::HandleInputEvent), with the
    /// coalesced/predicted packet when it came through MainThreadEventQueue.
    Input {
        input: &'m InputEvent,
        packet: Option<BorrowedInputPacket<'m>>,
    },
    /// EventHandler::RecomputeMouseHoverState after layout or scroll moved
    /// content under a stationary pointer.
    RecomputeMouseHoverState,
    /// An EventHandler timer the engine asked the host to schedule fired
    /// (hover, cursor update, active interval).
    EventHandlerTimer(&'m EventHandlerTimerTask),
    /// ScrollbarTheme autoscroll-press timer for a pressed scrollbar part.
    ScrollbarTimer(ScrollbarTimerTask),
    /// A popover / dialog task posted by HTMLElement or HTMLDialogElement.
    PopupTask(PopupTask),
    /// AutoscrollController::Animate for a selection or drag autoscroll.
    SelectionAutoscroll(TimeTicks),
    /// FileInputType::FilesChosen for a webkitdirectory enumeration.
    DirectoryFilesChosen {
        node: u64,
        files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    },
    /// DragController::DragEnteredOrUpdated / PerformDrag / DragExited for a
    /// system drag over this frame; the operation is written to `result`.
    DragTarget {
        event: &'m WebMouseEvent,
        action: &'m DragTargetAction,
        result: &'m Cell<Option<DragTargetOperation>>,
    },
    /// EventHandler::DragSourceEndedAt for a drag this frame started.
    DragSourceEnded {
        event: &'m WebMouseEvent,
        operation: DragOperation,
    },
}

/// Borrowed live owners for one `Advance` call. Never stored.
pub struct TurnScope<'t> {
    pub document: &'t InteractionDocument,
    pub fragments: Option<InteractionFragmentSource<'t>>,
}

/// The one injected service: what Blink runs synchronously outside
/// interaction in the middle of a turn. Today it enters the frame's script
/// realm so DOM listeners are in scope for the whole turn; the document
/// lifecycle and synchronous outputs join it in the C steps.
pub trait DispatchHost {
    fn RunWithListeners(
        &mut self,
        frame: &Interaction<'static>,
        turn: &mut dyn FnMut(&Interaction<'_>),
    );
}

/// A host whose frames have no script realm: listeners are the frame's own.
pub struct NoScriptDispatchHost;

impl DispatchHost for NoScriptDispatchHost {
    fn RunWithListeners(
        &mut self,
        frame: &Interaction<'static>,
        turn: &mut dyn FnMut(&Interaction<'_>),
    ) {
        turn(frame)
    }
}

#[derive(Default)]
pub struct InteractionEngine {
    frames: RefCell<Vec<(InteractionFrameId, Interaction<'static>)>>,
    output: interaction_output::OutputUnit,
    event_handling: crate::event_handling_unit::EventHandlingUnit,
    event_dispatch: crate::event_dispatch_unit::EventDispatchUnit,
    hit_testing: crate::hit_testing_unit::HitTestingUnit,
    focus: crate::focus_unit::FocusUnit,
    editing: crate::editing_unit::EditingUnit,
    scrolling: crate::scrolling_unit::ScrollingUnit,
}

impl InteractionEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// The engine of a widget's first Document: its EventHandlingUnit
    /// constructs the widget's MainThreadEventQueue over `input_clock`.
    pub fn ForWidget(
        input_clock: std::sync::Arc<dyn crate::host_event_clock::HostInputClock>,
    ) -> Self {
        Self::WithEventHandling(crate::event_handling_unit::EventHandlingUnit::new(input_clock))
    }

    /// The engine of a Document committed into the widget `previous` served:
    /// the widget's MainThreadEventQueue carries over.
    pub fn ForNextDocument(previous: &InteractionEngine) -> Self {
        Self::WithEventHandling(crate::event_handling_unit::EventHandlingUnit::ForWidgetOf(
            &previous.event_handling,
        ))
    }

    fn WithEventHandling(event_handling: crate::event_handling_unit::EventHandlingUnit) -> Self {
        Self {
            frames: Default::default(),
            output: Default::default(),
            event_handling,
            event_dispatch: Default::default(),
            hit_testing: Default::default(),
            focus: Default::default(),
            editing: Default::default(),
            scrolling: Default::default(),
        }
    }

    /// ◆ EventDispatchUnit: each frame's event dispatch owners.
    pub fn EventDispatch(&self) -> &crate::event_dispatch_unit::EventDispatchUnit {
        &self.event_dispatch
    }

    /// ◆ EventHandlingUnit: each frame's EventHandler owners.
    pub fn EventHandling(&self) -> &crate::event_handling_unit::EventHandlingUnit {
        &self.event_handling
    }

    /// ◆ ScrollingUnit: each frame's programmatic scroll animators.
    pub fn Scrolling(&self) -> &crate::scrolling_unit::ScrollingUnit {
        &self.scrolling
    }

    /// ◆ EditingUnit: each frame's FrameSelection, Editor and
    /// InputMethodController.
    pub fn Editing(&self) -> &crate::editing_unit::EditingUnit {
        &self.editing
    }

    /// ◆ FocusUnit: the Page's FocusController.
    pub fn Focus(&self) -> &crate::focus_unit::FocusUnit {
        &self.focus
    }

    /// ◆ HitTestingUnit: what is under the pointer, and the cursor it shows.
    pub fn HitTesting(&self) -> &crate::hit_testing_unit::HitTestingUnit {
        &self.hit_testing
    }

    /// ◆ OutputUnit: everything that leaves the engine.
    pub fn Output(&self) -> &interaction_output::OutputUnit {
        &self.output
    }

    /// LocalFrame::Init / DocumentLoader::InstallNewDocument: the frame's
    /// document is ready for input.
    pub fn AttachFrame(&self, frame: InteractionFrameId, interaction: Interaction<'static>) {
        self.event_handling
            .AttachFrame(frame, interaction.FrameEventHandling());
        self.event_dispatch
            .AttachFrame(frame, interaction.FrameEventDispatch());
        self.editing.AttachFrame(frame, interaction.FrameEditing());
        interaction.SetOutput(self.output.Emitter());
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
    /// `page_event_dispatcher::FrameDocumentObserver`). `main_frame` is
    /// LocalFrame::IsMainFrame: the ScrollingUnit keys the main frame's
    /// scroll owners and committed wheel regions apart.
    ///
    /// Call it once per Document, after `AttachFrame` and before the
    /// Document's focus navigation, pointer input and EventHandler embedding
    /// bind: those bind over the dispatch state this installs.
    pub fn DidBindDocument(
        &self,
        frame: InteractionFrameId,
        main_frame: bool,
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
        self.scrolling.DidBindDocument(frame, main_frame);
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
        if let Some(delegate) = self.Frame(frame) {
            delegate.StopObservingDocument();
        }
        self.frames.borrow_mut().retain(|(id, _)| id != frame);
        self.event_handling.DetachFrame(*frame);
        self.event_dispatch.DetachFrame(*frame);
        self.editing.DetachFrame(*frame);
        self.scrolling.DetachFrame(*frame);
    }

    /// The frame's current delegate. Transitional: callers that still reach
    /// the delegate directly move to `Advance` or a unit input in the C steps.
    pub fn Frame(&self, frame: &InteractionFrameId) -> Option<Interaction<'static>> {
        self.frames
            .borrow()
            .iter()
            .find(|(id, _)| id == frame)
            .map(|(_, interaction)| interaction.clone())
    }

    pub fn Advance(
        &self,
        frame: &InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
        host: &mut dyn DispatchHost,
    ) -> Result<InteractionResult, InteractionError> {
        let delegate = self.Frame(frame).ok_or(InteractionError::DetachedFrame)?;
        let TurnScope {
            document,
            mut fragments,
        } = turn;
        let mut mutation = Some(mutation);
        let mut result = None;
        host.RunWithListeners(&delegate, &mut |engine| {
            let Some(mutation) = mutation.take() else {
                return;
            };
            result = Some(match mutation {
                InteractionMutation::Input { input, packet } => {
                    let fragments = fragments.take().ok_or_else(|| {
                        InteractionError::SourceInput("input needs the frame's fragments".into())
                    });
                    fragments.and_then(|fragments| match packet {
                        Some(packet) => engine.TryDispatchPacket(input, document, fragments, packet),
                        None => engine.TryDispatch(input, document, fragments),
                    })
                }
                InteractionMutation::RecomputeMouseHoverState => fragments
                    .take()
                    .ok_or_else(|| {
                        InteractionError::SourceInput("hover needs the frame's fragments".into())
                    })
                    .and_then(|fragments| engine.RecomputeMouseHoverState(document, fragments))
                    .map(|()| InteractionResult::default()),
                InteractionMutation::EventHandlerTimer(task) => engine
                    .RunEventHandlerTimer(task)
                    .map(|()| InteractionResult::default()),
                InteractionMutation::ScrollbarTimer(task) => engine
                    .RunScrollbarTimerTask(task)
                    .map(|()| InteractionResult::default())
                    .map_err(|error| InteractionError::SourceInput(error.to_string())),
                InteractionMutation::PopupTask(task) => engine
                    .RunPopupTask(document, task)
                    .map(|()| InteractionResult::default())
                    .map_err(|error| InteractionError::SourceInput(error.to_string())),
                InteractionMutation::SelectionAutoscroll(now) => engine
                    .AnimateSelectionAutoscroll(document, now)
                    .map(|()| InteractionResult::default())
                    .map_err(InteractionError::SourceInput),
                InteractionMutation::DirectoryFilesChosen { node, files } => {
                    engine.DirectoryFilesChosen(document, node, files);
                    Ok(InteractionResult::default())
                }
                InteractionMutation::DragTarget {
                    event,
                    action,
                    result,
                } => engine
                    .HandleTargetDrag(document, event, action)
                    .map(|operation| {
                        result.set(Some(operation));
                        InteractionResult::default()
                    }),
                InteractionMutation::DragSourceEnded { event, operation } => engine
                    .DragSourceEndedAt(document, event, operation)
                    .map(|()| InteractionResult::default()),
            });
        });
        // A host that cannot enter the frame's realm (its Window went away
        // during the turn) did not run it.
        result.unwrap_or(Err(InteractionError::DetachedFrame))
    }
}
