//! The dispatched Blink Event as the default actions see it
//! (`crates/interaction/README.md`, "The compatibility Event", step 1).
//!
//! Default actions read the live translated `Event` through this view and
//! make their one write (Event::SetDefaultHandled) on it directly; no copy of
//! the event is taken or written back.

use interaction_event_dispatch::core::dom::events::{
    event::EventRef, node_event_targets::DomEventTargets,
};

use super::event::{EventType, EventTypeName};
use super::input_event::{EventModifiers, MouseButton};

const NAMED_TYPES: &[EventType] = &[
    EventType::kMouseMove,
    EventType::kMouseDown,
    EventType::kMouseUp,
    EventType::kClick,
    EventType::kDoubleClick,
    EventType::kContextMenu,
    EventType::kMouseEnter,
    EventType::kMouseLeave,
    EventType::kMouseOver,
    EventType::kMouseOut,
    EventType::kPointerMove,
    EventType::kPointerRawUpdate,
    EventType::kPointerDown,
    EventType::kPointerUp,
    EventType::kPointerCancel,
    EventType::kPointerEnter,
    EventType::kPointerLeave,
    EventType::kWheel,
    EventType::kKeyDown,
    EventType::kKeyPress,
    EventType::kKeyUp,
    EventType::kCompositionStart,
    EventType::kCompositionUpdate,
    EventType::kCompositionEnd,
    EventType::kTextInput,
    EventType::kBeforeInput,
    EventType::kInput,
    EventType::kChange,
    EventType::kFocus,
    EventType::kFocusIn,
    EventType::kBlur,
    EventType::kFocusOut,
    EventType::kSubmit,
    EventType::kReset,
    EventType::kDOMContentLoaded,
    EventType::kReadyStateChange,
    EventType::kLoad,
];

#[derive(Clone, Copy)]
pub struct DefaultEvent<'e> {
    event: &'e EventRef,
    targets: &'e DomEventTargets,
}

impl<'e> DefaultEvent<'e> {
    pub fn new(event: &'e EventRef, targets: &'e DomEventTargets) -> Self {
        Self { event, targets }
    }

    pub fn Native(&self) -> &'e EventRef {
        self.event
    }

    pub fn TypeName(&self) -> String {
        self.event.borrow().BaseEvent().r#type().to_owned()
    }

    /// The event's type; a name outside the named set is `kCustom`.
    pub fn Type(&self) -> EventType {
        let name = self.TypeName();
        NAMED_TYPES
            .iter()
            .copied()
            .find(|&kind| EventTypeName(kind) == name)
            .unwrap_or(EventType::kCustom)
    }

    /// The type name of a `kCustom` event (empty for a named type).
    pub fn CustomType(&self) -> String {
        if self.Type() == EventType::kCustom {
            self.TypeName()
        } else {
            String::new()
        }
    }

    pub fn Trusted(&self) -> bool {
        self.event.borrow().BaseEvent().isTrusted()
    }

    pub fn DefaultPrevented(&self) -> bool {
        self.event.borrow().BaseEvent().defaultPrevented()
    }

    pub fn DefaultHandled(&self) -> bool {
        self.event.borrow().BaseEvent().DefaultHandled()
    }

    /// Event::SetDefaultHandled.
    pub fn SetDefaultHandled(&self) {
        self.event.borrow_mut().BaseEventMut().SetDefaultHandled();
    }

    pub fn TargetNodeId(&self) -> u64 {
        let target = self.event.borrow().BaseEvent().target();
        target
            .as_ref()
            .and_then(|target| self.targets.TargetNodeId(target))
            .unwrap_or(0)
    }

    /// The node ids of the event's dispatch path (its node event contexts),
    /// or None before the path is built.
    pub fn PathNodeIds(&self) -> Option<Vec<u64>> {
        let owner = self.event.borrow();
        let base = owner.BaseEvent();
        if !base.HasEventPath() {
            return None;
        }
        let path = base.GetEventPath();
        let targets = path.borrow().NodeTargets();
        Some(
            targets
                .iter()
                .filter_map(|target| self.targets.TargetNodeId(target))
                .collect(),
        )
    }

    pub fn Button(&self) -> MouseButton {
        let owner = self.event.borrow();
        let button = owner
            .AsMouseEvent()
            .map(|mouse| mouse.button())
            .or_else(|| owner.AsPointerEvent().map(|pointer| pointer.button()));
        match button {
            Some(0) => MouseButton::kPrimary,
            Some(1) => MouseButton::kMiddle,
            Some(2) => MouseButton::kSecondary,
            _ => MouseButton::kNone,
        }
    }

    pub fn Modifiers(&self) -> EventModifiers {
        self.event
            .borrow()
            .AsUIEventWithKeyState()
            .map(|keys| EventModifiers {
                alt: keys.altKey(),
                control: keys.ctrlKey(),
                meta: keys.metaKey(),
                shift: keys.shiftKey(),
            })
            .unwrap_or_default()
    }

    pub fn Key(&self) -> String {
        self.event
            .borrow()
            .AsKeyboardEvent()
            .map(|key| key.key().to_owned())
            .unwrap_or_default()
    }

    pub fn Code(&self) -> String {
        self.event
            .borrow()
            .AsKeyboardEvent()
            .map(|key| key.code().to_owned())
            .unwrap_or_default()
    }

    pub fn KeyCode(&self) -> u32 {
        self.event
            .borrow()
            .AsKeyboardEvent()
            .map_or(0, |key| key.keyCode() as u32)
    }

    pub fn CharCode(&self) -> u32 {
        self.event
            .borrow()
            .AsKeyboardEvent()
            .map_or(0, |key| key.charCode() as u32)
    }

    pub fn KeyLocation(&self) -> u32 {
        self.event
            .borrow()
            .AsKeyboardEvent()
            .map_or(0, |key| key.location())
    }

    pub fn Repeat(&self) -> bool {
        self.event
            .borrow()
            .AsKeyboardEvent()
            .is_some_and(|key| key.repeat())
    }

    pub fn IsComposing(&self) -> bool {
        let owner = self.event.borrow();
        owner
            .AsKeyboardEvent()
            .map(|key| key.isComposing())
            .or_else(|| owner.AsInputEvent().map(|input| input.isComposing()))
            .unwrap_or(false)
    }

    /// The text a keyboard, text or input event carries.
    pub fn Text(&self) -> String {
        let owner = self.event.borrow();
        if let Some(text) = owner.AsTextEvent() {
            return String::from_utf16_lossy(text.data());
        }
        if let Some(input) = owner.AsInputEvent() {
            return input.data().map(String::from_utf16_lossy).unwrap_or_default();
        }
        // WebKeyboardEvent::text is NUL-terminated UTF-16.
        owner
            .AsKeyboardEvent()
            .and_then(|key| key.KeyEvent())
            .map(|key| {
                let end = key.text.iter().position(|&unit| unit == 0).unwrap_or(key.text.len());
                String::from_utf16_lossy(&key.text[..end])
            })
            .unwrap_or_default()
    }
}
