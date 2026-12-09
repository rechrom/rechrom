use crate::{node_handle::Element, DOM};
use foundation::LifecycleInvalidation;

// cpp: dom/user_interaction_state.h:13-22
// Each slot names the live Element, as Blink's Document holds
// `Member<Element>` (document.h focused_element_, hover_element_,
// active_element_).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserInteractionState {
    /// Document::focused_element_.
    pub focused_element: Option<Element>,
    /// The focused element while it matches `:focus-visible`.
    pub focus_visible_element: Option<Element>,
    /// Document::hover_element_.
    pub hover_element: Option<Element>,
    /// Document::active_element_.
    pub active_element: Option<Element>,
    /// cpp: ListBoxSelectType::active_selection_end_ together with
    /// is_in_non_contiguous_selection_. This is present only while a multiple
    /// listbox is moving its active end without changing selectedness.
    pub multi_select_focused_option: Option<Element>,
}

impl UserInteractionState {
    fn Elements(self) -> [Option<Element>; 5] {
        [
            self.focused_element,
            self.focus_visible_element,
            self.hover_element,
            self.active_element,
            self.multi_select_focused_option,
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
            .Elements()
            .into_iter()
            .flatten()
            .any(|element| element.Index(document).is_none())
        {
            crate::error::invalid_argument("interaction state references a missing DOM node");
        }
        let pseudo_state_needs_paint =
            |old: Option<Element>, new: Option<Element>, active: bool| {
                old != new
                    && [old, new].into_iter().flatten().any(|element| {
                        let Some(node) = element.Index(document) else {
                            return false;
                        };
                        !(active && document.IsDisabledFormControl(node))
                            && has_effective_appearance(element.Id())
                    })
            };
        let needs_paint = previous.focused_element != state.focused_element
            || previous.focus_visible_element != state.focus_visible_element
            || previous.multi_select_focused_option != state.multi_select_focused_option
            || pseudo_state_needs_paint(previous.hover_element, state.hover_element, false)
            || pseudo_state_needs_paint(previous.active_element, state.active_element, true);
        *current = state;
        if previous.focused_element != state.focused_element {
            // HTMLAreaElement::SetFocused (html_area_element.cc) on the
            // blurred and the focused area: its image's LayoutImage repaints
            // the area focus ring (LayoutImage::AreaElementFocusChanged,
            // layout_image.cc), unless the area has no path.
            for area in [previous.focused_element, state.focused_element]
                .into_iter()
                .flatten()
            {
                let area_id = area.Id();
                if self.GetDocument().ImageMapAreaHasPotentialPath(area_id) {
                    self.GetDocumentMut()
                        .InvalidateImageMapPaintOwnerForAreaId(area_id);
                }
            }
        }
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
                        .Elements()
                        .into_iter()
                        .chain(state.Elements())
                        .flatten()
                        .map(Element::Id),
                );
            // Focus/hover/active change native appearance and focus/caret
            // paint, not box geometry: the last geometry stays current.
            invalidation |= LifecycleInvalidation::PAINT;
        }
        invalidation
    }
}
