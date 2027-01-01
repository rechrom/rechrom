//! Native FrameSelection assembly for one Document. The frame retains
//! the selection and receives feedback through its weak client. The
//! back edge to the Document's focus actions also stays weak.

#![allow(non_snake_case)]

mod focus_actions;
mod geometry;

pub use pointer_selection::{
    MouseSelectionError, MouseSelectionSettings, SelectionControllerServices,
    FrameMouseSelection, IPointerSelectionEngine, MouseEventWithSelectionHit, PointerHitResult,
    PointerSelectionEngine, SelectionContextMenuEvent, SelectionControllerState, WebInputEventResult,
    CanStartSelectionForTarget, FrameFlatSelection, IPointerSelectionCommitEngine, PointerSelectionCommit,
    PointerSelectionCommitEngine, SetSelectionOptions,
    EventTargetRef, FrameSelectionPosition, IPointerSelectionRangeEngine,
    PointerSelectionExpansion, PointerSelectionExtension, PointerSelectionRangeEngine,
};
pub use selection_focus::{
    FrameSelectionValue, ISelectionFocusEngine, SelectionFocusEffects, SelectionFocusEngine,
    SelectionFocusFrame, SelectionFocusKind, SelectionFocusTarget,
};

pub use dom_selection::{
    DOMSelectionEngine, DOMSelectionQuery, DOMSelectionSnapshot, IDOMSelectionEngine,
};
pub use text_control_selection::{
    ControlSelectionSource, ITextControlSelectionEngine, TextControlSelectionContext,
    TextControlSelectionEngine, TextControlSelectionSnapshot,
};

pub use geometry::ISelectionGeometry;
pub use selection_geometry::{
    ContainsPoint, ISelectionGeometryEngine, PageFrameSelection, SelectionContainment, SelectionContainmentResult,
    CaretBoundsQuery, NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags,
    SelectionGeometryEngine, SelectionHit, SelectionPositionContext,
};
pub use selection_handles::{
    ISelectionHandleEngine, SelectionEdit, SelectionHandleEngine, SelectionHandleUpdate,
};
pub use selection_modifier::{
    ILineNavigationEngine, LineNavigationEngine, PositionWithAffinity,
    IWordNavigationEngine, WordNavigation, WordNavigationEngine,
    ISentenceNavigationEngine, SentenceNavigation, SentenceNavigationEngine,
    IEditingBoundaryQuery, ILineNavigationQuery, ISelectionMovementQuery, ISentenceNavigationQuery, ITextNavigationQuery, IWordNavigationQuery,
    ISelectionModifierEngine, SelectionModifierEngine,
    SelectionMove, SelectionMovement, SelectionModifyAlteration, SelectionModifyDirection,
    SelectionModifyVerticalDirection, TextGranularity,
};
pub use selection_mutation::{
    ISelectionMutationEngine, SelectionEndpoints, SelectionMutation, SelectionMutationEngine,
};

use interaction_editing_core::core::editing::{
    editing_owners::InteractionDocument,
    frame_selection_view::FrameSelectionView,
    local_frame_selection::{EditingMarkupHost, FrameSelectionHost},
    set_selection_options::SetSelectionBy,
};
use interaction_focus::{
    core::page::focus_navigation_owner::PageFocusNavigationActions, ISelectionFocus,
};
use interaction_hit_testing::frame::{ChromeClient, FrameScheduler};
use interaction_hit_testing::FrameHostBinding;
use layout::values::{LayoutEditingState, SelectionState};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

pub use interaction_editing_core::core::editing::local_frame_selection::ISelectionFrameClient;

pub struct SelectionBinding<'a> {
    pub traversal: Option<Rc<interaction_hit_testing::HitTestEngines>>,
    pub frame: FrameHostBinding,
    pub chrome: Rc<dyn ChromeClient>,
    pub scheduler: Rc<dyn FrameScheduler>,
    pub editing: Rc<LayoutEditingState>,
    pub markup: Rc<dyn EditingMarkupHost>,
    pub state: Rc<RefCell<dom::UserInteractionState>>,
    pub actions: &'a Rc<PageFocusNavigationActions>,
    pub client: Weak<dyn ISelectionFrameClient>,
}

pub struct SelectionEngine {
    // Frames borrow one page policy during a layout read. No engine
    // retains the frame, its layout or a pending movement.
    modifier: Rc<dyn ISelectionModifierEngine>,
    geometry: Box<dyn ISelectionGeometryEngine>,
    dom: Box<dyn IDOMSelectionEngine>,
    focus_engines: Rc<FocusEngines>,
    mutations: Box<dyn ISelectionMutationEngine>,
    pointer: Box<dyn IPointerSelectionEngine>,
    handles: Box<dyn ISelectionHandleEngine>,
}

// The Document can outlive its page. Upgrade one weak link for the whole
// restore and reveal operation, even when a callback reenters focus.
struct FocusEngines {
    controls: Box<dyn ITextControlSelectionEngine>,
    focus: Box<dyn ISelectionFocusEngine>,
}

impl Default for SelectionEngine {
    fn default() -> Self {
        Self::new(
            Box::new(SelectionModifierEngine::default()),
            Box::new(SelectionGeometryEngine),
            Box::new(DOMSelectionEngine),
            Box::new(TextControlSelectionEngine),
            Box::new(SelectionFocusEngine),
            Box::new(SelectionMutationEngine),
            Box::new(PointerSelectionEngine::default()),
            Box::new(SelectionHandleEngine),
        )
    }
}

impl SelectionEngine {
    pub fn new(
        modifier: Box<dyn ISelectionModifierEngine>,
        geometry: Box<dyn ISelectionGeometryEngine>,
        dom: Box<dyn IDOMSelectionEngine>,
        controls: Box<dyn ITextControlSelectionEngine>,
        focus: Box<dyn ISelectionFocusEngine>,
        mutations: Box<dyn ISelectionMutationEngine>,
        pointer: Box<dyn IPointerSelectionEngine>,
        handles: Box<dyn ISelectionHandleEngine>,
    ) -> Self {
        Self {
            modifier: Rc::from(modifier),
            geometry,
            dom,
            focus_engines: Rc::new(FocusEngines { controls, focus }),
            mutations,
            pointer,
            handles,
        }
    }

    pub fn DOM(&self) -> &dyn IDOMSelectionEngine {
        self.dom.as_ref()
    }

    pub fn Controls(&self) -> &dyn ITextControlSelectionEngine {
        self.focus_engines.controls.as_ref()
    }

    /// DomSelection::PrimaryRangeOrNull (dom_selection.cc:587-609).
    /// Reject a foreign Document before the child can resolve or cache a range.
    pub fn ReadDOMSelection(
        &self,
        frame: &PageFrameSelection,
        document: &InteractionDocument,
        query: DOMSelectionQuery,
    ) -> Option<DOMSelectionSnapshot> {
        if !Rc::ptr_eq(document, frame.DocumentOwner()) {
            return None;
        }
        self.dom.Snapshot(frame, query)
    }

    /// Mouse focus and label activation (mouse_event_manager.cc:541-639,
    /// html_label_element.cc:222-240). A control can own the only range.
    pub fn HasRange(&self, document: &InteractionDocument, selections: &SelectionState) -> bool {
        selections
            .DOMSelection()
            .is_some_and(|s| s.anchor != s.focus)
            || selections
                .ActiveControl()
                .and_then(|id| self.Controls().Snapshot(document, id))
                .is_some_and(|s| s.start != s.end)
    }

    /// SelectionEditor (selection_editor.cc:226-247,360-524). Read only the
    /// observer's Document during a DOM write. Preserve direction and affinity
    /// and let the frame commit to its existing Range and control caches.
    pub fn ApplyMutation(
        &self,
        frame: &PageFrameSelection,
        document: &dom::Document,
        mutation: SelectionMutation,
    ) {
        let Some(old) = frame.Host().Selections().DOMSelection() else {
            return;
        };
        let mut endpoints = SelectionEndpoints {
            anchor: old.anchor,
            focus: old.focus,
        };
        self.mutations
            .AdjustEndpoints(document, &mutation, &mut endpoints);
        let SelectionEndpoints { anchor, focus } = endpoints;
        match mutation {
            SelectionMutation::RemoveNode { .. } => {
                frame.AdjustForNodeRemoval(document, old, anchor, focus);
            }
            SelectionMutation::CharacterData { .. }
            | SelectionMutation::SplitText { .. }
            | SelectionMutation::MergeText { .. } => {
                frame.DidFinishTextChange(document, old, anchor, focus);
            }
        }
    }

    // frame_selection.cc:231-251,1572-1625. Only a caret gesture may
    // bring up hidden handles. All three edits share one user commit.
    pub fn ApplyHandleEdit(&self, frame: &PageFrameSelection, edit: SelectionEdit) {
        let caret = matches!(edit, SelectionEdit::MoveCaret(_));
        if !caret && !frame.GestureSelectionFlags().0 {
            return;
        }
        let selection = match self.handles.Resolve(frame, edit) {
            SelectionHandleUpdate::Unchanged => return,
            SelectionHandleUpdate::Clear => None,
            SelectionHandleUpdate::Select(value) => Some(value),
        };
        // Updating layout for a hit can detach the original document.
        if !frame.IsAvailable() {
            return;
        }
        frame.SetSelection(
            selection,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                should_show_handle: true,
                set_selection_by: SetSelectionBy::kUser,
                is_directional: caret && frame.GestureSelectionFlags().1,
                ..Default::default()
            },
        );
    }

    pub fn Pointer(&self) -> &dyn IPointerSelectionEngine {
        self.pointer.as_ref()
    }

    pub fn Geometry(&self) -> &dyn ISelectionGeometryEngine {
        self.geometry.as_ref()
    }

    /// LocalFrame::Selection and FrameSelection::NotifyEventHandlerForSelectionChange
    /// (frame_selection.cc:1180-1182). Complete both directions of focus
    /// dispatch before publishing either owner.
    pub fn BindDocument(
        &self,
        binding: SelectionBinding<'_>,
    ) -> (Rc<PageFrameSelection>, Rc<dyn ISelectionFocus>) {
        let view = FrameSelectionView {
            document_root: binding.actions.DOMOwner().borrow().GetDocument().RootHandle(),
            modifier: self.modifier.clone(),
            traversal: binding.traversal,
            host: binding.frame,
        };
        let host = FrameSelectionHost::new(
            binding.actions.DOMOwner().clone(),
            view,
            binding.chrome,
            binding.scheduler,
            binding.editing,
            binding.markup,
            binding.client,
        );
        let focus_effects = self.focus_engines.focus.BindFrame(SelectionFocusFrame {
            state: binding.state,
            host: host.clone(),
            local_frame: binding.actions.Layout().clone(),
        });
        let selection = PageFrameSelection::new(host, focus_effects);
        let focus = focus_actions::SelectionFocusActions::new(
            binding.actions.clone(),
            selection.clone(),
            Rc::downgrade(&self.focus_engines),
        );
        (selection, focus)
    }
}
