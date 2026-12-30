//! Page topic: the Interaction read door, `Interaction::Query()`, and the
//! values it returns. `InteractionQuery` borrows the frame's live owners
//! (FocusController, FrameSelection, the EventHandler managers, the user
//! activation states); it copies and caches nothing.

use std::rc::Rc;

use crate::frame::Interaction;
use crate::interaction_contract::InteractionDocument;

pub use crate::frame::{
    DOMSelectionSnapshot, TextControlSelectionSnapshot, TextInputAction, TextInputMode,
    TextInputState, TextInputTraits, TextInputType,
};
pub use crate::interaction_contract::InteractionState;
pub use interaction_input::public::common::input::pointer_id::PointerId;
pub use interaction_input::ui::events::gesture_detection::filtered_gesture_provider::TouchAction;

/// An editable hit in the current document. Only the focused widget can
/// supply text or selection through TextInputState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextInputTarget {
    pub document_token: [u64; 2],
    pub node_id: u64,
    pub traits: TextInputTraits,
}

/// Read-only queries over one frame's interaction owners, returned by
/// `Interaction::Query`. Each read names the Blink accessor it stands for.
#[derive(Clone, Copy)]
pub struct InteractionQuery<'q, 'a> {
    frame: &'q Interaction<'a>,
}

impl<'a> Interaction<'a> {
    /// The read door.
    pub fn Query(&self) -> InteractionQuery<'_, 'a> {
        InteractionQuery { frame: self }
    }
}

/// LocalFrameView::GetLayoutShiftTracker()'s input facts, read by the
/// tracker's geometry half and the paint timing detector in the Page.
#[derive(Clone, Copy)]
pub struct LayoutShiftInputState {
    /// LayoutShiftTracker::HasRecentInput (layout_shift_tracker.cc:772-788):
    /// an excluding input happened within the last 500 ms.
    pub has_recent_input: bool,
    /// LayoutShiftTracker's most recent input timestamp (`None` before any
    /// input, LastInputTimestamp's 0, layout_shift_tracker.cc:827-838).
    pub most_recent_input_timestamp: Option<interaction_input::base::time::time::TimeTicks>,
    /// `observed_input_or_scroll_`: an excluding input was observed.
    pub observed_input_or_scroll: bool,
    /// `pointerdown_pending_data_`'s pointer and mouse button counts: a
    /// non-hovering pointer or a mouse button is down, so PrePaint's score
    /// deltas are buffered (layout_shift_tracker.cc:572-578).
    pub is_buffering_pointerdown: bool,
}

impl<'q, 'a> InteractionQuery<'q, 'a> {
    /// The frame's LayoutShiftTracker input state, once the frame is
    /// attached.
    pub fn LayoutShiftInput(&self) -> Option<LayoutShiftInputState> {
        let tracker = self.frame.units.event_handling.LayoutShiftTracker()?;
        // The tracker is not timestamp-based (its 500 ms timer answers
        // HasRecentInput), so the current task start is not read.
        let has_recent_input =
            tracker.HasRecentInput(interaction_input::base::time::time::TimeTicks::new());
        Some(LayoutShiftInputState {
            has_recent_input,
            most_recent_input_timestamp: tracker
                .InputTimestampInitialized()
                .then(|| tracker.MostRecentInputTimestamp()),
            observed_input_or_scroll: tracker.ObservedInputOrScroll(),
            is_buffering_pointerdown: tracker.IsBufferingPointerdown(),
        })
    }
    /// The Document's user interaction state (focused, hovered and active
    /// elements; Document::FocusedElement, HoverElement, ActiveElement).
    pub fn State(&self) -> InteractionState {
        self.frame.State()
    }
    /// EnclosingTextControl (text_control_element.cc) and the automatic
    /// keyboard policy of that control. A hit alone never changes focus.
    pub fn TextInputTarget(
        &self,
        document: &InteractionDocument,
        hit: u64,
    ) -> Option<TextInputTarget> {
        self.frame.units.components.editing.as_ref()?;
        crate::ownership::ReadNode(document, hit, |document, _, mut index| {
            // A text node, placeholder or UA inner editor belongs to its
            // TextControlElement. A disabled/read-only control ends the query.
            loop {
                let node = document.Node(index);
                if node.IsHTMLElement("input") || node.IsHTMLElement("textarea") {
                    let traits = TextInputTraits::ForControl(document, index)?;
                    if traits.virtual_keyboard_manual || traits.mode == TextInputMode::None {
                        return None;
                    }
                    return Some(TextInputTarget {
                        document_token: document.Token(),
                        node_id: node.Id(),
                        traits,
                    });
                }
                index = document.ParentOrShadowHostElement(index)?;
            }
        })?
    }
    /// WebFrameWidgetImpl::GetTextInputInfo for a focused text control
    /// (web_frame_widget_impl.cc): value, selection and composition in
    /// UTF-16 code units.
    pub fn TextInputState(&self, document: &InteractionDocument) -> Option<TextInputState> {
        self.frame.TextInputState(document)
    }
    /// Whether `TextInputState` would answer, without reading the value.
    pub fn HasTextInputState(&self, document: &InteractionDocument) -> bool {
        self.frame.units.components.editing.as_ref().is_some_and(|e| e.HasTextInputState(self.frame,document))
    }
    /// TreeScope::AdjustedFocusedElement / Document::activeElement
    /// (tree_scope.cc, document.cc) as a node id.
    pub fn DocumentActiveElementNode(&self) -> Option<u64> {
        self.frame.DocumentActiveElementNode()
    }
    /// Document::hasFocus (document.cc), for the Page's activity and focus.
    pub fn DocumentHasFocus(&self, page_active: bool, page_focused: bool) -> bool {
        self.frame.DocumentHasFocus(page_active, page_focused)
    }
    /// Frame::HasTransientUserActivation (frame.cc).
    pub fn HasTransientUserActivation(&self) -> bool {
        self.frame.HasTransientUserActivation()
    }
    /// Frame::HasStickyUserActivation (frame.cc).
    pub fn HasStickyUserActivation(&self) -> bool {
        self.frame.HasStickyUserActivation()
    }
    /// LocalFrame::IsHistoryUserActivationActive (local_frame.h).
    pub fn IsHistoryUserActivationActive(&self) -> bool {
        self.frame.IsHistoryUserActivationActive()
    }
    /// MouseWheelEventManager's latched wheel target
    /// (mouse_wheel_event_manager.cc wheel_target_).
    pub fn HasRetainedWheelTarget(&self) -> bool {
        self.frame.HasRetainedWheelTarget()
    }
    /// TouchActionUtil / EventHandler's effective touch action for the
    /// current gesture sequence (touch_action_util.cc).
    pub fn CurrentTouchActionForGesture(&self) -> TouchAction {
        self.frame.CurrentTouchActionForGesture()
    }
    /// DragController's DragCaret selection while connected (drag_caret.cc).
    pub fn DragCaretSelection(&self) -> Option<layout::values::DOMSelection> {
        self.frame.DragCaretSelection()
    }
    /// Element::hasPointerCapture → EventHandler::HasPointerCapture
    /// (element.cc:10128-10131; event_handler.cc:1632-1639).
    pub fn HasPointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: PointerId,
        target: u64,
    ) -> bool {
        self.frame.HasPointerCapture(document, pointer_id, target)
    }
    /// DOMSelection's anchor and focus (dom_selection.cc) projected from
    /// FrameSelection.
    pub fn DOMSelectionSnapshot(
        &self,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        self.frame.units.components.selection.as_ref()?.Snapshot(self.frame,document)
    }
    /// DomSelection::PrimaryRangeOrNull's endpoints (dom_selection.cc:
    /// 587-609): the cached Selection API range, or the visible selection.
    pub fn DOMSelectionRangeSnapshot(
        &self,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        self.frame.units.components.selection.as_ref()?.RangeSnapshot(self.frame,document)
    }
    /// DOMSelection::toString (dom_selection.cc).
    pub fn DOMSelectionText(&self) -> Vec<u16> {
        self.frame.units.components.selection.as_ref().map_or_else(Vec::new, |s|s.Text(self.frame))
    }
    /// TextControlElement::selectionStart / selectionEnd /
    /// selectionDirection (text_control_element.cc).
    pub fn TextControlSelectionSnapshot(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        self.frame.units.components.selection.as_ref()?.ControlSnapshot(self.frame,document,id)
    }
    /// The frame's EventDispatchUnit clock (Event::timeStamp's base).
    pub fn EventClock(
        &self,
    ) -> Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock> {
        self.frame.EventClock()
    }
    /// The Document's EventTarget registry, for an embedder that resolves a
    /// node's EventTarget (EventTarget identity for a DOM node).
    pub fn DOMEventTargets(
        &self,
        document: &InteractionDocument,
    ) -> Rc<crate::event_dispatch_unit::dom_event::DomEventTargets> {
        self.frame.DOMEventTargets(document)
    }
    /// The EventTarget of a node in `document` (Node as EventTarget).
    pub fn ResolveDOMEventTarget(
        &self,
        document: &InteractionDocument,
        target: u64,
    ) -> Option<interaction_event_dispatch::core::dom::events::event::EventTargetRef> {
        self.frame.ResolveDOMEventTarget(document, target)
    }
}

/// Borrowed Page queries. Frame-specific hit tests use the caller's
/// FrameHostBinding or FrameView and return values, never unit owners.
pub struct PageQuery<'a>(pub(crate) &'a crate::InteractionEngine);

impl InteractionQuery<'_, '_> {
    /// The Window and style lifecycle consult the same validation state.
    pub fn FormValidation(&self) -> crate::forms::FormValidation {
        crate::forms::FormValidation::ForFrame(self.frame.FormControlState())
    }

    /// Refresh the same live control validity used by the Window before
    /// matching validity pseudo-classes during style recalc.
    pub fn RefreshControlValidity(&self, document: &InteractionDocument) -> Result<(), crate::forms::ValidationRequired> {
        self.frame.units.components.default_actions.as_ref().map_or(Ok(()), |actions|actions.RefreshValidity(self.frame,document))
    }

    /// Native drag completion can arrive without one or both coordinates.
    pub fn LastKnownMousePositionInViewport(&self) -> gfx::PointF {
        self.frame.units.event_handling.source_input.mouse.LastKnownMousePositionInViewport()
    }

    pub fn LastKnownMouseScreenPosition(&self) -> gfx::PointF {
        self.frame.units.event_handling.source_input.mouse.LastKnownMouseScreenPosition()
    }

    pub fn CurrentSelection(&self, document: &dom::Document) -> Option<layout::values::DOMSelection> {
        self.frame.units.components.selection.as_ref()?.CurrentSelection(self.frame, document)
    }

    pub fn WithLayoutSelection(
        &self,
        document: &dom::Document,
        read: &mut crate::engine::components::LayoutSelectionVisitor<'_>,
    ) {
        match &self.frame.units.components.selection {
            Some(selection) => selection.WithLayoutSelection(self.frame, document, read),
            None => read(None),
        }
    }

    pub fn AbsoluteSelectionBounds(&self) -> Option<gfx::Rect> {
        self.frame.units.components.selection.as_ref()?.AbsoluteSelectionBounds(self.frame)
    }
}
