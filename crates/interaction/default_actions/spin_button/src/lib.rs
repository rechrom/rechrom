//! SpinButtonElement and the owning text field's spin button defaults.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/forms/{spin_button_element,text_field_input_type}.cc.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
mod button;
mod field;
mod number;
pub use interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope;

use button::SpinButtonElement;
pub use button::SpinButtonState;
use std::{cell::RefCell, time::Duration};

/// The native event and its default-handled flag stay in the dispatcher.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpinButtonMouse {
    Down,
    Up,
    Move,
}

/// Focus is forwarded by the input view. FocusIn updates the wheel registry.
pub enum SpinButtonEvent<'a> {
    Keydown { key: &'a str, alt: bool },
    Focus,
    FocusIn,
    Wheel(i32),
    Blur,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpinButtonTimer(pub u64);

// Kept: SpinButtonElement::SpinButtonOwner (spin_button_element.h:49-63), supplied by the live text control.
pub trait ISpinButtonOwner {
    fn IsFocused(&self, node: u64) -> bool;
    fn FocusAndSelect(&self, node: u64);
    fn BeginEventQueueScope(&self) -> EventQueueScope<'_>;
    fn BeforeInputInsertText(&self, data: &str) -> bool;
    fn SetNumberValue(&self, node: u64, value: String, user_edit: bool);
    fn NotifyValueChanged(&self, node: u64);
    fn DispatchChange(&self, node: u64);
}

// Kept: SpinButtonElement's LocalFrame, LayoutBox and timer operations (spin_button_element.cc:66-257).
pub trait ISpinButtonFrame {
    // text_field_input_type.cc).
    /// Element::GetLayoutBox() of `node` over the frame's resident layout,
    /// with the box reads SpinButtonElement::
    /// CalculateUpDownStateByMouseLocation makes (spin_button_element.cc:
    /// 229-241): `gfx::ToRoundedPoint(box->AbsoluteToLocalPoint(absolute))`
    /// and `box->StitchedSize()`. None without a LayoutBox.
    fn LayoutBoxLocalPointAndStitchedSize(
        &self,
        node: u64,
        absolute: gfx::PointF,
    ) -> Option<(gfx::Point, foundation::PhysicalSize)>;
    /// LocalFrame::GetEventHandler().SetPointerCapture(
    /// PointerEventFactory::kMouseId, element) (spin_button_element.cc:
    /// 108-110).
    fn SetMousePointerCapture(&self, node: u64);
    /// LocalFrame::GetEventHandler().ReleasePointerCapture(
    /// PointerEventFactory::kMouseId, element) (spin_button_element.cc:
    /// 181-183).
    fn ReleaseMousePointerCapture(&self, node: u64);
    /// frame->GetEventHandlerRegistry().DidAddEventHandler(element,
    /// kWheelEventBlocking) when `register`, else DidRemoveEventHandler
    /// (text_field_input_type.cc:938-955).
    fn UpdateBlockingWheelEventHandler(&self, node: u64, register: bool);

    fn PostSpinTimer(&self, spin: u64, delay: Duration) -> Option<SpinButtonTimer>;
    fn CancelSpinTimer(&self, timer: SpinButtonTimer);
}

/// A synchronous borrow. The frame keeps state across turns, the Page
/// chooses the algorithm, and the control owns its value and selection.
pub struct SpinButtonInput<'a> {
    pub document: &'a RefCell<dom::DOM>,
    pub state: &'a SpinButtonState,
    pub numbers: &'a input_values::number::NumberTypeParser,
    pub owner: &'a dyn ISpinButtonOwner,
    pub frame: &'a dyn ISpinButtonFrame,
    pub use_system_repeat_timing: bool,
}

impl SpinButtonInput<'_> {
    fn Read<R>(&self, node: u64, read: impl FnOnce(&dom::Document, usize) -> R) -> Option<R> {
        let dom = self.document.borrow();
        let d = dom.GetDocument();
        Some(read(d, d.FindNodeById(node)?))
    }
    fn CanStep(&self, node: u64) -> bool {
        self.Read(node, |d, i| {
            !d.IsDisabledFormControl(i) && d.Node(i).FindAttribute("readonly").is_none()
        })
        .unwrap_or(false)
    }
}

// Kept: SpinButtonElement::DefaultEventHandler, ForwardEvent and RepeatingTimerFired (spin_button_element.cc:66-151,219-221).
pub trait ISpinButtonEngine {
    fn HandleMouse(
        &self,
        input: &SpinButtonInput<'_>,
        spin: u64,
        kind: SpinButtonMouse,
        button: i16,
        absolute: gfx::PointF,
    ) -> bool;
    fn HandleOwnerEvent(
        &self,
        input: &SpinButtonInput<'_>,
        owner: u64,
        event: SpinButtonEvent<'_>,
    ) -> bool;
    fn RepeatingTimerFired(&self, input: &SpinButtonInput<'_>, spin: u64, timer: SpinButtonTimer);
}

pub struct SpinButtonEngine;
impl ISpinButtonEngine for SpinButtonEngine {
    fn HandleMouse(
        &self,
        input: &SpinButtonInput<'_>,
        spin: u64,
        kind: SpinButtonMouse,
        button: i16,
        absolute: gfx::PointF,
    ) -> bool {
        SpinButtonElement::new(input, spin).DefaultEventHandler(kind, button, absolute)
    }
    fn HandleOwnerEvent(
        &self,
        input: &SpinButtonInput<'_>,
        owner: u64,
        event: SpinButtonEvent<'_>,
    ) -> bool {
        input.HandleOwnerEvent(owner, event)
    }
    fn RepeatingTimerFired(&self, input: &SpinButtonInput<'_>, spin: u64, timer: SpinButtonTimer) {
        SpinButtonElement::new(input, spin).RepeatingTimerFired(timer);
    }
}
