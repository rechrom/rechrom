use crate::{persistent_document::DOMNodeType, DOM};
use foundation::LifecycleInvalidation;

// cpp: dom/user_interaction_state.h:13-22
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserInteractionState {
    pub focused_node_id: Option<u64>,
    pub focus_visible_node_id: Option<u64>,
    pub hovered_node_id: Option<u64>,
    pub pressed_node_id: Option<u64>,
    /// cpp: ListBoxSelectType::active_selection_end_ together with
    /// is_in_non_contiguous_selection_. This is present only while a multiple
    /// listbox is moving its active end without changing selectedness.
    pub multi_select_focused_option_id: Option<u64>,
}

impl UserInteractionState {
    fn NodeIds(self) -> [Option<u64>; 5] {
        [
            self.focused_node_id,
            self.focus_visible_node_id,
            self.hovered_node_id,
            self.pressed_node_id,
            self.multi_select_focused_option_id,
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InteractionStateMutation {
    pub state: UserInteractionState,
}

impl DOM {
    /// The Document's focused / hovered / active element transition:
    /// Document::SetFocusedElement (document.cc:5896-6157),
    /// Document::UpdateHoverActiveState -> SetHoverElement / SetActiveElement
    /// (document.cc:8957-9100), each of which reaches Element::SetFocused /
    /// SetHovered / SetActive (element.cc:9046-9101, 13146-13193).
    ///
    /// `current` is the live interaction state slot Interaction drives; it is
    /// replaced by `state` in place. Every changed user-action pseudo class
    /// (`:focus`, `:focus-visible`, `:hover`, `:active`,
    /// `:-internal-multi-select-focus`) is a style invalidation: StyleEngine
    /// consumes the new state at the next style recalc. Focus and multi-select
    /// focus changes always repaint (focus ring, caret); hover and active
    /// repaint only through Node::InvalidateIfHasEffectiveAppearance
    /// (node.cc:2605-2614), where `has_effective_appearance` answers the
    /// resident LayoutObject's `ComputedStyle::HasEffectiveAppearance` and
    /// Active excludes disabled form controls (element.cc:13146-13193). The
    /// paint invalidation is recorded on this Document (its paint style nodes
    /// and impact); only the lifecycle summary is returned.
    ///
    /// The state is not admitted when it names a missing node.
    pub fn SetUserInteractionState(
        &mut self,
        current: &mut UserInteractionState,
        state: UserInteractionState,
        has_effective_appearance: &dyn Fn(u64) -> bool,
    ) -> LifecycleInvalidation {
        let previous = *current;
        if previous == state {
            return LifecycleInvalidation::NONE;
        }
        let document = self.GetDocument();
        if state
            .NodeIds()
            .into_iter()
            .flatten()
            .any(|id| document.FindNodeById(id).is_none())
        {
            crate::error::invalid_argument("interaction state references a missing DOM node");
        }
        let pseudo_state_needs_paint = |old: Option<u64>, new: Option<u64>, active: bool| {
            old != new
                && [old, new].into_iter().flatten().any(|id| {
                    let Some(node) = document.FindNodeById(id) else {
                        return false;
                    };
                    document.Node(node).Type() == DOMNodeType::kElement
                        && !(active && document.IsDisabledFormControl(node))
                        && has_effective_appearance(id)
                })
        };
        let needs_paint = previous.focused_node_id != state.focused_node_id
            || previous.focus_visible_node_id != state.focus_visible_node_id
            || previous.multi_select_focused_option_id != state.multi_select_focused_option_id
            || pseudo_state_needs_paint(previous.hovered_node_id, state.hovered_node_id, false)
            || pseudo_state_needs_paint(previous.pressed_node_id, state.pressed_node_id, true);
        *current = state;
        // Every field of UserInteractionState selects a user-action pseudo
        // class, so any change is a selector-state change.
        let mut invalidation = LifecycleInvalidation::STYLE;
        if needs_paint {
            self.InvalidatePaint();
            self.GetDocumentMut()
                .StyleStateMut()
                .paint_style_nodes
                .extend(
                    previous
                        .NodeIds()
                        .into_iter()
                        .chain(state.NodeIds())
                        .flatten(),
                );
            // Focus/hover/active change native appearance and focus/caret
            // paint, not box geometry: the last geometry stays current.
            invalidation |= LifecycleInvalidation::PAINT;
        }
        invalidation
    }
}
