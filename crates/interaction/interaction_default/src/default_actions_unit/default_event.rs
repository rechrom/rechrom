//! The dispatched Blink Event as the default actions see it
//! (`crates/interaction/README.md`, "The compatibility Event", step 1).
//!
//! Default actions read the live translated `Event` through this view and
//! make their one write (Event::SetDefaultHandled) on it directly; no copy of
//! the event is taken or written back.

use interaction_event_dispatch::core::dom::events::event::EventRef;

/// The modifier keys of a UIEventWithKeyState (altKey, ctrlKey, metaKey,
/// shiftKey).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventModifiers {
    pub alt: bool,
    pub control: bool,
    pub meta: bool,
    pub shift: bool,
}

#[derive(Clone, Copy)]
pub struct DefaultEvent<'e> {
    event: &'e EventRef,
}

impl<'e> DefaultEvent<'e> {
    pub fn new(event: &'e EventRef) -> Self {
        Self { event }
    }

    pub fn Native(&self) -> &'e EventRef {
        self.event
    }

    pub fn TypeName(&self) -> String {
        self.event.borrow().BaseEvent().r#type().to_owned()
    }

    /// Event::type() == `name` (event_type_names).
    pub fn IsType(&self, name: &str) -> bool {
        self.event.borrow().BaseEvent().r#type() == name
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
            .and_then(|target| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target))
            .unwrap_or(0)
    }

    /// Event::RawTarget's node id (the target before retargeting).
    pub fn RawTargetNodeId(&self) -> Option<u64> {
        let target = self.event.borrow().BaseEvent().RawTarget();
        target
            .as_ref()
            .and_then(|target| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target))
    }

    /// Event::IsMouseEvent (a PointerEvent is a MouseEvent).
    pub fn IsMouseEvent(&self) -> bool {
        let owner = self.event.borrow();
        owner.AsMouseEvent().is_some() || owner.AsPointerEvent().is_some()
    }

    /// Event::IsKeyboardEvent.
    pub fn IsKeyboardEvent(&self) -> bool {
        self.event.borrow().AsKeyboardEvent().is_some()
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
                .filter_map(|target| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target))
                .collect(),
        )
    }

    /// MouseEvent::button() (a PointerEvent is a MouseEvent); None for any
    /// other event.
    pub fn Button(&self) -> Option<i16> {
        let owner = self.event.borrow();
        owner
            .AsMouseEvent()
            .map(|mouse| mouse.button())
            .or_else(|| owner.AsPointerEvent().map(|pointer| pointer.button()))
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
