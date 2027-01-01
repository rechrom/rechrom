//! Interaction participates in the Document's dispatch and mutation lifecycle.
//! Each registered frame observes its own DOM. The Page owns the dispatcher.
use super::components::InteractionComponents;
use crate::event_dispatch_unit::dom_event::DomEventTargets;
use crate::event_handling_unit::FrameEventHandling;
use crate::frame::IFrameInteraction;
use crate::event_dispatcher::IDocumentInteraction;
use crate::focus_unit::FrameFocus;
use crate::editing_unit::frame_selection::PageFrameSelection;
use interaction_focus::core::dom::document_focus::DocumentFocus;
use interaction_editing::LocalFrameEditing;
use std::rc::Rc;

/// Input owners live only as long as their attached interaction frame.
/// Nested dispatch borrows this same registration even after detachment.
pub(crate) struct FrameInteraction {
    engines: Rc<InteractionComponents>,
    input: Rc<FrameEventHandling>,
    focus: FrameFocus,
    editing: LocalFrameEditing,
}

impl FrameInteraction {
    pub(crate) fn new(
        engines: Rc<InteractionComponents>,
        input: Rc<FrameEventHandling>,
        selections: &Rc<layout::values::SelectionState>,
    ) -> Self {
        Self {
            engines,
            input,
            focus: FrameFocus::default(),
            editing: LocalFrameEditing::new(selections.clone()),
        }
    }
}

/// A dispatch may outlive the frame's current Document. Retain exactly
/// the two owners under which this dispatcher was installed.
struct DocumentInteraction {
    focus: Option<Rc<DocumentFocus>>,
    selection: Option<Rc<PageFrameSelection>>,
}

impl IDocumentInteraction for DocumentInteraction {
    fn Focus(&self) -> Option<&Rc<DocumentFocus>> {
        self.focus.as_ref()
    }

    fn Selection(&self) -> Option<&Rc<PageFrameSelection>> {
        self.selection.as_ref()
    }
}

impl IFrameInteraction for FrameInteraction {
    fn Engines(&self) -> &InteractionComponents {
        &self.engines
    }

    fn Input(&self) -> &Rc<FrameEventHandling> {
        &self.input
    }

    fn Focus(&self) -> &FrameFocus {
        &self.focus
    }

    fn Editing(&self) -> &LocalFrameEditing {
        &self.editing
    }

    fn MatchesDispatch(&self, bound: Option<&dyn IDocumentInteraction>) -> bool {
        self.focus.MatchesDispatch(bound.and_then(|owner| owner.Focus()))
            && self.editing.MatchesSelection(bound.and_then(|owner| owner.Selection()))
    }

    fn BindDispatch(&self) -> Option<Box<dyn IDocumentInteraction>> {
        let focus = self.focus.DocumentFocus();
        let selection = self.editing.FrameSelection();
        if focus.is_none() && selection.is_none() {
            return None;
        }
        Some(Box::new(DocumentInteraction { focus, selection }))
    }

    fn TakeTimerTask(
        &self,
        handle: crate::frame_host::FrameTaskHandle,
    ) -> Option<crate::core::input::event_handler::EventHandlerTimerTask> {
        self.input.TakeTimerTask(handle)
    }

    fn DocumentObserver(
        &self,
        units: &Rc<crate::frame::FrameUnits>,
        targets: Rc<DomEventTargets>,
    ) -> Rc<dyn dom::node_removal_observer::DocumentNodeRemovalObserver> {
        Rc::new(FrameDocumentObserver { targets, units: Rc::downgrade(units) })
    }
}

/// ◇ SynchronousMutationObserver of one frame's Document
/// (core/dom/synchronous_mutation_observer.h): the Document's removal
/// notifications fan out to the frame's units in Chromium's order. The frame
/// owns the observer (`FrameEventDispatch::node_removal_observer`); the
/// observer reaches the frame's units weakly, so neither keeps the other
/// alive.
struct FrameDocumentObserver {
    targets: Rc<DomEventTargets>,
    units: std::rc::Weak<crate::frame::FrameUnits>,
}

impl FrameDocumentObserver {
    fn Observed<'a>(&'a self, document: &'a dom::Document, units: &'a crate::frame::FrameUnits)
        -> crate::engine::components::ObservedDocument<'a> {
        crate::engine::components::ObservedDocument { document, units, targets: &self.targets }
    }
}

impl dom::node_removal_observer::DocumentNodeRemovalObserver for FrameDocumentObserver {
    // Document::DidSplitTextNode / DidMergeTextNodes: SelectionEditor's
    // DidSplitTextNode / DidMergeTextNodes (selection_editor.cc).
    fn DidSplitTextNode(&self, document: &dom::Document, old: usize) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(selection) = units.SelectionEngine() {
            selection.DidSplitTextNode(&self.Observed(document, &units), old);
        }
    }
    fn DidMergeTextNodes(
        &self,
        document: &dom::Document,
        merged: usize,
        removed: usize,
        removed_index: usize,
        old_length: usize,
    ) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(selection) = units.SelectionEngine() {
            selection.DidMergeTextNodes(&self.Observed(document, &units), merged, removed, removed_index, old_length);
        }
    }
    // Document::NotifyUpdateCharacterData: SelectionEditor::
    // DidUpdateCharacterData (selection_editor.cc) keeps the frame's DOM
    // selection inside the replaced text.
    fn DidUpdateCharacterData(
        &self,
        document: &dom::Document,
        node: usize,
        offset: usize,
        old_length: usize,
        new_length: usize,
    ) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(selection) = units.SelectionEngine() {
            selection.DidUpdateCharacterData(&self.Observed(document, &units), node, offset, old_length, new_length);
        }
    }
    // Document::NodeWillBeRemoved, document.cc:6431-6478. The DOM calls this
    // after Range's fixup (document.cc:6455-6457) for the connected subtree
    // root; the frame's part runs in the source's order:
    // frame->Selection().NodeWillBeRemoved (document.cc:6461), then
    // frame->GetEventHandler().NodeWillBeRemoved (document.cc:6462-6464,
    // event_handler.h:92-95: MouseEventManager, then PointerEventManager),
    // then page->GetDragCaret().NodeWillBeRemoved (document.cc:6467-6471).
    fn NodeWillBeRemoved(&self, document: &dom::Document, node: usize) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let ctx = self.Observed(document, &units);
        if let Some(selection) = units.SelectionEngine() {
            selection.NodeWillBeRemoved(&ctx, node);
        }
        if let Some(handling) = units.EventHandlingEngine() {
            handling.NodeWillBeRemoved(&ctx, node);
        }
        if document.IsActive() {
            if let Some(editing) = units.EditingEngine() {
                editing.DragCaretNodeWillBeRemoved(&ctx, node);
            }
        }
    }

    // Document::RemoveFocusedElementOfSubtree (document.cc:5788-5822), from
    // ContainerNode::RemoveChild / RemoveChildren before WillRemoveChild,
    // with no DOM borrow held: ◆ FocusUnit clears the focus the removal
    // takes with it, dispatching blur and focusout synchronously.
    fn RemoveFocusedElementOfSubtree(&self, node_id: u64, among_children_only: bool) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(focus) = units.FocusEngine() {
            let frame = crate::frame::Interaction::ForFrameUnits(units.clone());
            focus.RemoveSubtree(&frame, &self.targets.DocumentOwner(), node_id, among_children_only);
        }
    }

    fn UserActionTargetsDetached(&self, document: &dom::Document, hovered: bool) {
        let Some(units) = self.units.upgrade() else { return };
        // Publish the surviving ancestors before any later hit test. This
        // runs inside the document mutation, with no dispatcher turn.
        {
            let mut state = units.state.borrow_mut();
            state.hover_element = document.HoverElement().and_then(|i| document.ElementHandle(i));
            state.active_element = document.ActiveElementForUserAction()
                .and_then(|i| document.ElementHandle(i));
        }
        if hovered && document.IsActive() {
            if let Some(handling) = units.EventHandlingEngine() {
                handling.HoveredElementDetached(&self.Observed(document, &units));
            }
        }
    }

    // Element::RemovedFrom → EventHandler::ElementRemoved
    // (event_handler.cc:1642-1648), for every removed element of the subtree:
    // PointerEventManager first (the DOM does not call this during a
    // state-preserving atomic move), then the ◆ ScrollingUnit's
    // MouseWheelEventManager drops a wheel latch on the element.
    fn ElementRemoved(&self, document: &dom::Document, node: usize) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let ctx = self.Observed(document, &units);
        if let Some(handling) = units.EventHandlingEngine() {
            handling.ElementRemoved(&ctx, node);
        }
        if let Some(scroll) = units.ScrollingEngine() {
            scroll.ElementRemoved(&ctx, node);
        }
    }
}
