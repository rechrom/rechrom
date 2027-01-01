//! Post-layout synthetic mouse moves and the document's hover timer.
//! Both borrow their frame synchronously. Only the former dispatches input.
#![allow(non_snake_case)]

mod registry;
pub use registry::{HoverDispatch, HoverRegistration, HoverRegistry};
use interaction_hit_testing::{
    core::layout::{hit_test_request::RequestType, hit_test_result::HitTestResultRequest},
    prepared::PointerHitResult,
};
use interaction_input::{
    base::time::time::TimeTicks,
    public::common::input::{
        web_input_event::{Type, WebInputEvent},
        web_mouse_event::{MenuSourceType, WebMouseEvent},
        web_pointer_properties::{Button, PointF},
    },
};

// Kept: mouse_event_manager.cc:388-427. The live frame supplies Page and
// widget queries on demand, including the input clock at event creation.
pub trait IHoverView {
    fn HasView(&self) -> bool;
    fn HasPage(&self) -> bool;
    fn IsPageActive(&self) -> bool;
    fn IsCursorVisible(&self) -> bool;
    fn IsPointerLocked(&self) -> bool;
    fn HasDragSource(&self) -> bool;
    fn CurrentModifierState(&self) -> i32;
    fn Now(&self) -> TimeTicks;
}

pub struct HoverInput<'a> {
    pub view: &'a dyn IHoverView,
    pub position: Option<PointF>,
    pub screen_position: PointF,
    pub mouse_pressed: bool,
}

// Kept: event_handler.cc:2418-2436. Only the live LocalFrame can transform
// its viewport point, hit its LayoutView and update its Document.
pub trait IHoverTimerFrame {
    fn HitTest(&self, request: &HitTestResultRequest<'static, ()>) -> Option<PointerHitResult>;
    fn UpdateHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        target: Option<dom::Node>,
    );
}

// Kept: mouse_event_manager.cc:376-430 and event_handler.cc:2418-2436.
// The widget can replace hover independently of physical mouse delivery.
pub trait IHoverEngine: 'static {
    /// The widget installs this instance once. Return the registration for
    /// the widget to retain, or keep it in the child for earlier cancellation.
    fn RegisterHover(&mut self, events: &mut HoverRegistry) -> Option<HoverRegistration> {
        Some(events.Register())
    }

    /// Document::UserActionTargetsDetached runs during mutation. Only
    /// request a deferred update here, never hit-test or dispatch input.
    fn HoveredElementDetached(&self, cursor_visible: bool) -> bool {
        cursor_visible
    }

    fn RecomputeMouseHoverState(&self, input: &HoverInput<'_>) -> Option<WebMouseEvent>;
    fn HoverTimerFired(&self, frame: &dyn IHoverTimerFrame);
}

pub struct HoverEngine;

// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
impl IHoverEngine for HoverEngine {
    // Source: third_party/blink/renderer/core/input/mouse_event_manager.cc:376-430.
    fn RecomputeMouseHoverState(&self, input: &HoverInput<'_>) -> Option<WebMouseEvent> {
        use foundation::RuntimeEnabledFeatures;
        let position = input.position?;
        let view = input.view;
        if !view.HasView() || !view.HasPage() {
            return None;
        }
        if !RuntimeEnabledFeatures::SyntheticMouseHoverOverInactivePageEnabled()
            && !view.IsPageActive()
        {
            return None;
        }
        if !view.IsCursorVisible() || view.IsPointerLocked() {
            return None;
        }
        if RuntimeEnabledFeatures::SuppressPointerStreamAfterDragEnabled() && view.HasDragSource() {
            return None;
        }
        let mut button = Button::kNoButton;
        let mut modifiers = view.CurrentModifierState() | WebInputEvent::kRelativeMotionEvent;
        if input.mouse_pressed {
            button = Button::kLeft;
            modifiers |= WebInputEvent::kLeftButtonDown;
        }
        Some(WebMouseEvent::new(
            Type::kMouseMove,
            position,
            input.screen_position,
            button,
            0,
            modifiers,
            view.Now(),
            MenuSourceType::kNone,
            WebMouseEvent::kMousePointerId,
        ))
    }

    // Source: third_party/blink/renderer/core/input/event_handler.cc:2418-2436.
    fn HoverTimerFired(&self, frame: &dyn IHoverTimerFrame) {
        let request = HitTestResultRequest::new(RequestType::kMove as u32, None);
        if let Some(hit) = frame.HitTest(&request) {
            frame.UpdateHoverActiveState(
                request.Active(),
                !request.Move(),
                hit.InnerPossiblyPseudoElement(),
            );
        }
    }
}
