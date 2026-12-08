//! `InteractionEngine`: the Page-facing interaction entity.
//!
//! See `crates/interaction/README.md` ("Ownership and call graph", plan step
//! B1). The engine owns one entry per LocalFrame document and takes every
//! input, timer and task as an [`InteractionMutation`] through
//! [`InteractionEngine::Advance`], which runs the frame's
//! `Interaction::Apply` door inside the one injected service,
//! [`DispatchHost`].

use std::cell::RefCell;

use crate::interaction_contract::{InteractionDocument, InteractionResult};
use crate::native_interaction::InteractionError;
use crate::page_interaction::Interaction;

pub use crate::mutation::{
    DispatchHost, InteractionFrameId, InteractionMutation, NoScriptDispatchHost, TurnScope,
};

#[derive(Default)]
pub struct InteractionEngine {
    /// The attached frames; each frame's focus owners hold it weakly to reach
    /// another frame's Document (Page::MainFrame and its FrameTree).
    frames: std::rc::Rc<RefCell<Vec<(InteractionFrameId, Interaction<'static>)>>>,
    output: interaction_output::OutputUnit,
    event_handling: crate::event_handling_unit::EventHandlingUnit,
    event_dispatch: crate::event_dispatch_unit::EventDispatchUnit,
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
        // The Page's widget cursor lives with its input controllers, where
        // every frame's EventHandler reaches it.
        &self.event_handling.Page().hit_testing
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


    /// One mutation of `frame`, applied through the frame's
    /// `Interaction::Apply` door inside `host`'s script realm.
    pub fn Advance(
        &self,
        frame: &InteractionFrameId,
        mutation: InteractionMutation<'_>,
        turn: TurnScope<'_>,
        host: &mut dyn DispatchHost,
    ) -> Result<InteractionResult, InteractionError> {
        let delegate = self.Frame(frame).ok_or(InteractionError::DetachedFrame)?;
        let mut mutation = Some((mutation, turn));
        let mut result = None;
        host.RunWithListeners(&delegate, &mut |engine| {
            let Some((mutation, turn)) = mutation.take() else {
                return;
            };
            result = Some(engine.Apply(mutation, turn));
        });
        // A host that cannot enter the frame's realm (its Window went away
        // during the turn) did not run it.
        result.unwrap_or(Err(InteractionError::DetachedFrame))
    }
}
