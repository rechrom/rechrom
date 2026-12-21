// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license.
// Source: third_party/blink/renderer/core/events/touch_event.{h,cc}
// Source: third_party/blink/renderer/core/input/touch_event_manager.cc
// Immutable list owners replace GC TouchList; all targets retain DOM identity.
use super::{
    ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
    ui_event_with_key_state::UIEventWithKeyState,
};
use crate::core::dom::events::event::{Bubbles, Cancelable, Event, EventInterface, EventTargetRef};
use crate::core::dom::events::event_modifier_init::EventModifierInit;
use interaction_input::base::time::time::TimeTicks;
use crate::core::dom::events::{
    event_dispatch_result::DispatchEventResult,
    event_dispatcher::{EventDispatchHook, EventDispatcher},
    event_path as path,
};
use interaction_input::public::common::input::{
    web_coalesced_input_event::WebCoalescedInputEvent,
    web_input_event::{DispatchType, WebInputEvent},
    web_pointer_properties::PointF,
    web_touch_event::WebTouchEvent,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
pub struct Touch {
    pub identifier: i32,
    pub target: EventTargetRef,
    pub screen_position: PointF,
    pub document_position: PointF,
    pub client_position: PointF,
    pub absolute_location: PointF,
    pub radius_x: f32,
    pub radius_y: f32,
    pub rotation_angle: f32,
    pub force: f32,
}
pub type TouchList = Rc<Vec<Rc<Touch>>>;

/// The same canonical input payload produced by TouchEventManager. Its
/// ui::LatencyInfo is empty in that source constructor and is not read here.
pub type NativeTouchInputEvent = WebCoalescedInputEvent<()>;
pub struct TouchEvent {
    key_state: UIEventWithKeyState,
    touches: path::TouchListRef,
    target_touches: path::TouchListRef,
    changed_touches: path::TouchListRef,
    /// None for a script-constructed TouchEvent (touch_event.cc:92-98:
    /// native_event_ stays null).
    pub native_event: Option<NativeTouchInputEvent>,
    pub current_touch_action: u32,
}
impl TouchEvent {
    pub fn new(
        native_event: NativeTouchInputEvent,
        touches: TouchList,
        target_touches: TouchList,
        changed_touches: TouchList,
        name: &str,
        view: Option<AbstractViewRef>,
        source_capabilities: Option<InputDeviceCapabilitiesRef>,
        current_touch_action: u32,
    ) -> Self {
        let attributes = native_event
            .Event()
            .AsAny()
            .downcast_ref::<WebTouchEvent>()
            .expect("TouchEvent owns canonical WebTouchEvent");
        debug_assert!(WebInputEvent::IsTouchEventType(attributes.GetType()));
        let mut event = Self {
            key_state: UIEventWithKeyState::new(
                name,
                Bubbles::kYes,
                if attributes.dispatch_type == DispatchType::kBlocking {
                    Cancelable::kYes
                } else {
                    Cancelable::kNo
                },
                view,
                0,
                attributes.GetModifiers(),
                attributes.TimeStamp(),
                source_capabilities,
            ),
            touches: list(touches),
            target_touches: list(target_touches),
            changed_touches: list(changed_touches),
            native_event: Some(native_event),
            current_touch_action,
        };
        event
            .BaseEventMut()
            .SetEventPathClass(crate::core::dom::events::event::EventPathClass::Touch);
        event
    }
    pub fn touches(&self) -> &path::TouchListRef {
        &self.touches
    }
    pub fn targetTouches(&self) -> &path::TouchListRef {
        &self.target_touches
    }
    pub fn changedTouches(&self) -> &path::TouchListRef {
        &self.changed_touches
    }
    // Source: touch_event.cc:179-183: false without a native event.
    pub fn IsTouchStartOrFirstTouchMove(&self) -> bool {
        self.native_event.as_ref().is_some_and(|native_event| {
            native_event
                .Event()
                .AsAny()
                .downcast_ref::<WebTouchEvent>()
                .expect("canonical WebTouchEvent")
                .touch_start_or_first_touch_move
        })
    }

    // Source: touch_event.h Create(); touch_event.cc:61: an uninitialized
    // TouchEvent (Document::createEvent).
    pub fn Uninitialized(platform_time_stamp: TimeTicks) -> Self {
        let mut event = Self {
            key_state: UIEventWithKeyState::Uninitialized(platform_time_stamp),
            touches: empty_list(),
            target_touches: empty_list(),
            changed_touches: empty_list(),
            native_event: None,
            current_touch_action: 0xff, // TouchAction::kAuto (cc/input/touch_action.h)
        };
        event
            .BaseEventMut()
            .SetEventPathClass(crate::core::dom::events::event::EventPathClass::Touch);
        event
    }

    // Source: touch_event.cc:92-98 TouchEvent(type, TouchEventInit): the
    // key state from the EventModifierInit, each TouchList created from its
    // sequence<Touch> (TouchList::Create), touch action kAuto, no native
    // event.
    pub fn WithInitializer(
        event_type: impl Into<String>,
        initializer: &EventModifierInit,
        touches: TouchList,
        target_touches: TouchList,
        changed_touches: TouchList,
        platform_time_stamp: TimeTicks,
    ) -> Self {
        let mut event = Self {
            key_state: UIEventWithKeyState::WithInitializer(
                event_type,
                initializer,
                platform_time_stamp,
            ),
            touches: list(touches),
            target_touches: list(target_touches),
            changed_touches: list(changed_touches),
            native_event: None,
            current_touch_action: 0xff, // TouchAction::kAuto (cc/input/touch_action.h)
        };
        event
            .BaseEventMut()
            .SetEventPathClass(crate::core::dom::events::event::EventPathClass::Touch);
        event
    }

    /// The key state a TouchEvent's altKey / metaKey / ctrlKey / shiftKey
    /// read (touch_event.idl redeclares UIEventWithKeyState's members).
    pub fn KeyState(&self) -> &UIEventWithKeyState {
        &self.key_state
    }
}
impl EventInterface for TouchEvent {
    fn AsUIEventMut(&mut self) -> Option<&mut crate::core::events::ui_event::UIEvent> {
        self.key_state.AsUIEventMut()
    }
    fn AsUIEvent(&self) -> Option<&crate::core::events::ui_event::UIEvent> {
        self.key_state.AsUIEvent()
    }
    fn AsTouchEvent(&self) -> Option<&TouchEvent> {
        Some(self)
    }
    fn PrepareDispatchHook<'a>(
        &self,
        _nested: &'a dyn super::mouse_event::MouseNestedDispatch,
    ) -> Box<dyn EventDispatchHook + 'a> {
        Box::new(TouchDispatchHook)
    }
    fn BaseEvent(&self) -> &Event {
        self.key_state.BaseEvent()
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        self.key_state.BaseEventMut()
    }
    fn InterfaceName(&self) -> &str {
        "TouchEvent"
    }
    fn IsTouchEvent(&self) -> bool {
        true
    }
    fn IsUIEvent(&self) -> bool {
        true
    }
    fn AsUIEventWithKeyState(&self) -> Option<&UIEventWithKeyState> {
        Some(&self.key_state)
    }
}

// Source: touch.cc CloneWithNewTarget and touch.h accessors.
impl Touch {
    // Source: touch.cc:99-108 Touch(LocalFrame*, const TouchInit*): every
    // coordinate as given; the absolute location is the page position
    // (PageToAbsolute with a zoom factor of 1 and no frame scroll offset:
    // the frame's LocalFrameView is not reachable from the bindings).
    #[allow(clippy::too_many_arguments)]
    pub fn FromInit(
        target: EventTargetRef,
        identifier: i32,
        client: (f64, f64),
        screen: (f64, f64),
        page: (f64, f64),
        radius: (f32, f32),
        rotation_angle: f32,
        force: f32,
    ) -> Self {
        let point = |(x, y): (f64, f64)| PointF::new(x as f32, y as f32);
        Self {
            identifier,
            target,
            screen_position: point(screen),
            document_position: point(page),
            client_position: point(client),
            absolute_location: PointF::new((page.0 as f32).floor(), (page.1 as f32).floor()),
            radius_x: radius.0,
            radius_y: radius.1,
            rotation_angle,
            force,
        }
    }
    // Source: touch.h:61-73 (the IDL attribute getters).
    pub fn screenX(&self) -> f64 {
        self.screen_position.x() as f64
    }
    pub fn screenY(&self) -> f64 {
        self.screen_position.y() as f64
    }
    pub fn clientY(&self) -> f64 {
        self.client_position.y() as f64
    }
    pub fn pageX(&self) -> f64 {
        self.document_position.x() as f64
    }
    pub fn pageY(&self) -> f64 {
        self.document_position.y() as f64
    }
    /// Touch::clientX reads the original retained client_pos_, distinct from
    /// page coordinates and AbsoluteLocation (touch.h:87, touch.cc:61-76).
    pub fn ClientX(&self) -> f64 {
        self.client_position.x() as f64
    }
    /// Touch::AbsoluteLocation, retained with this retargeted Touch.
    pub fn AbsoluteLocation(&self) -> PointF {
        self.absolute_location
    }
    pub fn target(&self) -> Option<EventTargetRef> {
        Some(self.target.clone())
    }
    pub fn CloneWithNewTarget(&self, target: EventTargetRef) -> path::TouchRef {
        Rc::new(Self {
            target,
            ..self.clone()
        })
    }
}

/// Blink's TouchList (touch_list.h): the Touch values one list view holds.
pub struct TouchListValues(Vec<path::TouchRef>);
impl TouchListValues {
    // Source: touch_list.h TouchList::Create(const HeapVector<Member<Touch>>&).
    pub fn Create(touches: Vec<path::TouchRef>) -> path::TouchListRef {
        Rc::new(RefCell::new(Self(touches)))
    }
    pub fn length(&self) -> usize {
        self.0.len()
    }
    pub fn item(&self, index: usize) -> path::TouchRef {
        self.0[index].clone()
    }
    pub fn Append(&mut self, touch: path::TouchRef) {
        self.0.push(touch);
    }
}
fn list(values: TouchList) -> path::TouchListRef {
    Rc::new(RefCell::new(TouchListValues(values.iter().cloned().collect())))
}
fn empty_list() -> path::TouchListRef {
    Rc::new(RefCell::new(TouchListValues(Vec::new())))
}
// Source: touch_event_context.cc. Scope-specific lists replace the same event's
// list views immediately before that scope's listeners are called.
pub struct TouchEventContext {
    touches: path::TouchListRef,
    target: path::TouchListRef,
    changed: path::TouchListRef,
}
impl TouchEventContext {
    /// TreeScopeEventContext::EnsureTouchEventContext's
    /// MakeGarbageCollected<TouchEventContext>() (touch_event_context.cc).
    pub fn Create() -> path::TouchEventContextRef {
        Rc::new(Self {
            touches: empty_list(),
            target: empty_list(),
            changed: empty_list(),
        })
    }
    pub fn Touches(&self) -> path::TouchListRef {
        self.touches.clone()
    }
    pub fn TargetTouches(&self) -> path::TouchListRef {
        self.target.clone()
    }
    pub fn ChangedTouches(&self) -> path::TouchListRef {
        self.changed.clone()
    }
    pub fn HandleLocalEvents(&self, event: &crate::core::dom::events::event::EventRef) {
        let owner = event
            .Typed::<TouchEvent>()
            .expect("canonical TouchEvent owner");
        let mut touch = owner.borrow_mut();
        touch.touches = self.touches.clone();
        touch.target_touches = self.target.clone();
        touch.changed_touches = self.changed.clone();
    }
}
struct TouchDispatchHook;
impl EventDispatchHook for TouchDispatchHook {
    fn DispatchEvent(&self, dispatcher: &mut EventDispatcher<'_>) -> DispatchEventResult {
        let event = dispatcher.GetEvent();
        if event.borrow().BaseEvent().isTrusted() {
            let touch = event
                .Typed::<TouchEvent>()
                .expect("canonical TouchEvent owner");
            dispatcher
                .GetEventPath()
                .borrow()
                .AdjustForTouchEvent(&*touch.borrow());
        }
        dispatcher.Dispatch()
    }
}
