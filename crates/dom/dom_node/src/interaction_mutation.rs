//! Live Document state changed by input. These operations do not mutate the
//! DOM tree or run listeners. The caller releases the DOM borrow before
//! dispatch, layout, or observer notification. See Chromium core/dom/
//! document.cc, element.cc, user_action_element_set.cc and
//! core/svg/svg_document_extensions.cc.
use crate::persistent_document::{DOMNodeType, UserActionStateUpdate};
use crate::style_state::UserActionPseudoState;
use crate::{Element, Node, DOM};

pub enum UserActionMutation<'a> {
    Keyboard {
        previous: &'a mut bool,
    },
    FileDrop {
        target: Node,
        accepts: bool,
        changed: &'a mut bool,
    },
    CapsLock {
        input: u64,
        visible: bool,
    },
    StartPan([f32; 2]),
    UpdatePan([f32; 2]),
    ClearPickerPointerDown,
    Active {
        target: Node,
        active: bool,
    },
    HoverActive {
        active: bool,
        update_chain: bool,
        target: Option<Node>,
        result: &'a mut Option<UserActionStateUpdate>,
    },
    PinMarker {
        group: u64,
        target: u64,
    },
    SelectMarker {
        group: u64,
        marker: u64,
        align: bool,
        selected: &'a mut bool,
    },
}

/// Document::SetFocusedElement and Element::SetFocused perform these
/// transitions at distinct points on either side of synchronous callbacks.
pub enum FocusMutation<'a> {
    SequentialStart(Option<u64>),
    SequentialNode(Node),
    SelectionAfterLayout(bool),
    Options(Option<std::rc::Rc<dom_values::FocusOptions>>),
    LastType(dom_values::FocusType),
    MouseFocus {
        element: Element,
        focused: bool,
    },
    Element {
        id: u64,
        focused: bool,
    },
    Within {
        id: u64,
        focused: bool,
        stop: Option<u64>,
        search_snap_containers: bool,
        candidates: &'a mut Vec<u64>,
    },
    ChangeOnBlur {
        element: Element,
        changed: &'a mut bool,
    },
    DisplayLock {
        element: Element,
        focused: bool,
    },
    Focusgroup {
        element: Element,
        focusable: bool,
    },
    InvalidateStyle(&'a [(usize, bool)]),
    SelectionRemoved,
    SelectionChanged {
        lost: &'a std::collections::HashSet<u64>,
        gained: &'a std::collections::HashSet<u64>,
    },
    InvalidatePaint,
    RemoveFirstAutofocusCandidate,
    FinalizeAutofocus,
}

impl DOM {
    fn ApplyUserAction(&mut self, mutation: UserActionMutation<'_>) {
        use UserActionMutation as M;
        let document = self.GetDocumentMut();
        match mutation {
            M::Keyboard { previous } => *previous = document.SetHadKeyboardEvent(true),
            M::FileDrop {
                target,
                accepts,
                changed,
            } => {
                *changed = target
                    .Index(document)
                    .is_some_and(|node| document.SetFileInputCanReceiveDroppedFiles(node, accepts));
            }
            M::CapsLock { input, visible } => {
                if let Some(node) = document.FindNodeById(input) {
                    document.SetInputShouldDrawCapsLockIndicator(node, visible);
                }
            }
            M::StartPan(point) => document.StartSVGPan(point),
            M::UpdatePan(point) => {
                document.UpdateSVGPan(point);
            }
            M::ClearPickerPointerDown => document.SetPopoverPickerPointerdown(None),
            M::Active { target, active } => {
                if let Some(index) = target.Index(document) {
                    if document.Node(index).Type() == DOMNodeType::kElement {
                        document.SetElementActive(index, active);
                    }
                }
            }
            M::HoverActive {
                active,
                update_chain,
                target,
                result,
            } => {
                *result = Some(document.UpdateHoverActiveState(active, update_chain, target));
            }
            M::PinMarker { group, target } => {
                document.PinScrollMarkerForTargetedScroll(group, target)
            }
            M::SelectMarker {
                group,
                marker,
                align,
                selected,
            } => {
                *selected = document.SelectActivatedScrollMarker(group, marker, align);
            }
        }
    }

    fn ApplyFocus(&mut self, mutation: FocusMutation<'_>) {
        use FocusMutation as M;
        let document = self.GetDocumentMut();
        match mutation {
            M::SequentialStart(id) => {
                let node = id.and_then(|id| document.FindNodeById(id));
                document.SetSequentialFocusNavigationStartingPoint(node);
            }
            M::SequentialNode(node) => {
                document.SetSequentialFocusNavigationStartingPoint(node.Index(document));
            }
            M::SelectionAfterLayout(pending) => {
                document.SetShouldUpdateSelectionAfterLayout(pending)
            }
            M::Options(options) => document.SetFocusOptions(options),
            M::LastType(kind) => document.SetLastFocusType(kind),
            M::MouseFocus { element, focused } => {
                if let Some(index) = element.Index(document) {
                    if document.IsElementFocused(index) != focused {
                        document.SetHadKeyboardEvent(false);
                    }
                }
            }
            M::Element { id, focused } => {
                let Some(index) = document.FindNodeById(id) else {
                    return;
                };
                if document.IsElementFocused(index) != focused {
                    document.StoreElementFocused(index, focused);
                    document.InvalidateFocusPseudo(index, UserActionPseudoState::Focus);
                    document.InvalidateFocusPseudo(index, UserActionPseudoState::FocusVisible);
                }
                if focused {
                    document.UpdateRadioLastFocusedState(index);
                }
            }
            // Element::SetHasFocusWithinUpToAncestor. Snap candidates continue
            // past the common ancestor even when its own flag did not change.
            M::Within {
                id,
                focused,
                stop,
                search_snap_containers,
                candidates,
            } => {
                let mut current = document.FindNodeById(id);
                let mut reached = false;
                while let Some(index) = current.filter(|_| search_snap_containers || !reached) {
                    let current_id = document.Node(index).Id();
                    reached |= Some(current_id) == stop;
                    if !reached && document.HasElementFocusWithin(index) != focused {
                        document.StoreElementFocusWithin(index, focused);
                        document.InvalidateFocusPseudo(index, UserActionPseudoState::FocusWithin);
                    }
                    if current_id != id && search_snap_containers {
                        candidates.push(current_id);
                    }
                    current = document.UserActionElementParent(index);
                }
            }
            M::ChangeOnBlur { element, changed } => {
                *changed = element
                    .Index(document)
                    .is_some_and(|index| document.TakeFormControlChangeSinceFirstUserEdit(index));
            }
            M::DisplayLock { element, focused } => {
                if let Some(index) = element.Index(document) {
                    document.NotifyDisplayLockFocusChanged(index, focused);
                }
            }
            M::Focusgroup { element, focusable } => {
                if let Some(index) = element.Index(document) {
                    document.UpdateFocusgroupLastFocused(index, focusable);
                }
            }
            M::SelectionRemoved => document.DisplayLockSelectionRemoved(),
            M::SelectionChanged { lost, gained } => {
                for &id in lost {
                    if let Some(index) = document.FindNodeById(id) {
                        document.NotifyDisplayLockSubtreeLostSelection(index);
                    }
                }
                for &id in gained {
                    if let Some(index) = document.FindNodeById(id) {
                        document.NotifyDisplayLockSubtreeGainedSelection(index);
                    }
                }
            }
            M::InvalidateStyle(nodes) => {
                for &(node, has_layout) in nodes {
                    document.InvalidateFocusStateStyle(node, has_layout);
                }
            }
            M::InvalidatePaint => {
                document
                    .StyleStateMut()
                    .impact
                    .Merge(crate::style_state::StyleUpdateImpact {
                        paint: true,
                        ..Default::default()
                    })
            }
            M::RemoveFirstAutofocusCandidate => document.RemoveFirstAutofocusCandidate(),
            M::FinalizeAutofocus => document.FinalizeAutofocus(),
        }
    }
}

use crate::control_mutation::{
    ControlMutation, FormStateMutation, SelectMutation, TemporalMutation,
};
use std::{cell::RefCell, rc::Rc};

/// Document-local changes that have to be visible before dispatch resumes.
/// Structural DOM mutations still go through the resource-aware tree path.
pub enum DocumentInteractionMutation<'a> {
    UserAction(UserActionMutation<'a>),
    Focus(FocusMutation<'a>),
    Control(u64, ControlMutation<'a>),
    Select(u64, SelectMutation),
    FormState(u64, FormStateMutation),
    Temporal(u64, TemporalMutation<'a>, &'a mut Option<u64>),
    Popup(crate::PopupMutation),
}

pub type DocumentInteractionSink = Rc<
    dyn for<'a> Fn(
        &'a RefCell<DOM>,
        DocumentInteractionMutation<'a>,
    ) -> Result<(), DocumentInteractionMutation<'a>>,
>;

impl DOM {
    pub fn BindInteractionOutput(&mut self, sink: DocumentInteractionSink) {
        self.interaction_sink = Some(sink);
    }

    /// Return the mutation intact if there is no host. Only the producer's
    /// own family supplies a local fallback. A general fallback here would
    /// link every control, dialog and focus handler into event-only builds.
    pub(crate) fn TryEmitInteraction<'a>(
        owner: &'a RefCell<DOM>,
        mutation: DocumentInteractionMutation<'a>,
    ) -> Result<(), DocumentInteractionMutation<'a>> {
        let sink = owner.borrow().interaction_sink.clone();
        match sink {
            Some(sink) => sink(owner, mutation),
            None => Err(mutation),
        }
    }

    pub fn ApplyInteraction(&mut self, mutation: DocumentInteractionMutation<'_>) {
        use DocumentInteractionMutation as M;
        match mutation {
            M::UserAction(action) => self.ApplyUserAction(action),
            M::Focus(focus) => self.ApplyFocus(focus),
            M::Control(node, control) => control.Apply(self, node),
            M::Select(node, select) => select.Apply(self, node),
            M::FormState(node, state) => state.Apply(self, node),
            M::Temporal(node, edit, revision) => *revision = edit.Apply(self, node),
            M::Popup(popup) => popup.Apply(self),
        }
    }
}

impl UserActionMutation<'_> {
    pub fn Emit(self, owner: &RefCell<DOM>) {
        if let Err(DocumentInteractionMutation::UserAction(local)) =
            DOM::TryEmitInteraction(owner, DocumentInteractionMutation::UserAction(self))
        {
            owner.borrow_mut().ApplyUserAction(local);
        }
    }
}

impl FocusMutation<'_> {
    pub fn Emit(self, owner: &RefCell<DOM>) {
        if let Err(DocumentInteractionMutation::Focus(local)) =
            DOM::TryEmitInteraction(owner, DocumentInteractionMutation::Focus(self))
        {
            owner.borrow_mut().ApplyFocus(local);
        }
    }
}
