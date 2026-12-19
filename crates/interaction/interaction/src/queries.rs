//! Page topic: the Interaction read door, `Interaction::Query()`, and the
//! values it returns. `InteractionQuery` borrows the frame's live owners
//! (FocusController, FrameSelection, the EventHandler managers, the user
//! activation states); it copies and caches nothing.

use std::rc::Rc;

use crate::frame::Interaction;
use crate::interaction_contract::InteractionDocument;

pub use crate::frame::{DOMSelectionSnapshot, TextControlSelectionSnapshot, TextInputState};
pub use crate::interaction_contract::InteractionState;
pub use interaction_input::public::common::input::pointer_id::PointerId;
pub use interaction_input::ui::events::gesture_detection::filtered_gesture_provider::TouchAction;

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

impl<'q, 'a> InteractionQuery<'q, 'a> {
    /// The Document's user interaction state (focused, hovered and active
    /// elements; Document::FocusedElement, HoverElement, ActiveElement).
    pub fn State(&self) -> InteractionState {
        self.frame.State()
    }
    /// WebFrameWidgetImpl::GetTextInputInfo for a focused text control
    /// (web_frame_widget_impl.cc): value, selection and composition in
    /// UTF-16 code units.
    pub fn TextInputState(&self, document: &InteractionDocument) -> Option<TextInputState> {
        self.frame.TextInputState(document)
    }
    /// Whether `TextInputState` would answer, without reading the value.
    pub fn HasTextInputState(&self, document: &InteractionDocument) -> bool {
        self.frame.HasTextInputState(document)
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
        self.frame.DOMSelectionSnapshot(document)
    }
    /// DomSelection::PrimaryRangeOrNull's endpoints (dom_selection.cc:
    /// 587-609): the cached Selection API range, or the visible selection.
    pub fn DOMSelectionRangeSnapshot(
        &self,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        self.frame.DOMSelectionRangeSnapshot(document)
    }
    /// DOMSelection::toString (dom_selection.cc).
    pub fn DOMSelectionText(&self) -> Vec<u16> {
        self.frame.DOMSelectionText()
    }
    /// TextControlElement::selectionStart / selectionEnd /
    /// selectionDirection (text_control_element.cc).
    pub fn TextControlSelectionSnapshot(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        self.frame.TextControlSelectionSnapshot(document, id)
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
