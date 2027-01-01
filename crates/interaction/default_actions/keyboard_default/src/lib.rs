// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/keyboard_event_manager.h:1-91
// Source: third_party/blink/renderer/core/input/keyboard_event_manager.cc:1-699
//! Default actions for the DOM keyboard event. The input manager owns
//! the live frame and scroll sequence across keydown and keyup.
#![allow(non_snake_case, non_upper_case_globals)]

use interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef;
use interaction_input::public::common::input::web_input_event::WebInputEvent;
use interaction_input::ui::events::types::scroll_types::ScrollGranularity;
use interaction_scrolling::core::scroll::scroll_types::ScrollDirection;

pub enum KeyboardScroll {
    Logical(ScrollDirection),
    Bubbling(ScrollDirection, ScrollGranularity),
}

// Kept: KeyboardEventManager's LocalFrame, Editor and ScrollManager calls
// (keyboard_event_manager.cc:426-653) share the active input turn.
pub trait IKeyboardDefaultFrame {
    fn HasPage(&self) -> bool;
    fn HandleEditor(&self);
    fn HandleFocusgroup(&self) -> bool;
    fn HandleTab(&self);
    fn CloseOnEscape(&self);
    fn SpatialNavigationEnabled(&self) -> bool;
    fn MacDisableCtrlHomeEndEnabled(&self) -> bool;
    fn Scroll(&self, request: KeyboardScroll) -> bool;
    fn FinishScroll(&self, key_code: i32);
}

pub struct KeyboardDefaultInput<'a> {
    pub event: &'a KeyboardEventRef,
    pub frame: &'a dyn IKeyboardDefaultFrame,
}

// Kept: Node::DefaultEventHandler (node.cc:3406-3413) and the early
// text-field base-class call use the same installed policy.
pub trait IKeyboardDefaultEngine {
    fn HandleKey(&self, input: &KeyboardDefaultInput<'_>);
}

pub struct KeyboardDefaultEngine;

// Source: keyboard_event_manager.cc:53,55-65,67-189
const kVKeyProcessKey: i32 = 229;
const VKEY_PRIOR: i32 = 0x21;
const VKEY_NEXT: i32 = 0x22;
const VKEY_END: i32 = 0x23;
const VKEY_HOME: i32 = 0x24;
const VKEY_LEFT: i32 = 0x25;
const VKEY_UP: i32 = 0x26;
const VKEY_RIGHT: i32 = 0x27;
const VKEY_DOWN: i32 = 0x28;

// Source: keyboard_event_manager.cc:55-65
fn IsPageUpOrDownKeyEvent(key_code: i32, modifiers: i32) -> bool {
    if modifiers & WebInputEvent::kAltKey != 0 {
        key_code == VKEY_UP || key_code == VKEY_DOWN
    } else if key_code == VKEY_PRIOR || key_code == VKEY_NEXT {
        modifiers == WebInputEvent::kNoModifiers
    } else {
        false
    }
}

// Source: keyboard_event_manager.cc:67-189. An Option replaces the bool plus
// out parameters. The omitted WebFeature output is instrumentation only.
fn MapKeyCodeForScroll(
    mut key_code: i32,
    modifiers: i32,
    disable_ctrl_home_end: bool,
    control_alt_document_scroll: bool,
) -> Option<(ScrollDirection, ScrollGranularity)> {
    if modifiers & (WebInputEvent::kShiftKey | WebInputEvent::kMetaKey) != 0 {
        return None;
    }
    // Source: keyboard_event_manager.cc:76-97
    if control_alt_document_scroll
        && modifiers & WebInputEvent::kKeyModifiers
            == (WebInputEvent::kControlKey | WebInputEvent::kAltKey)
    {
        let direction = match key_code {
            VKEY_UP => Some(ScrollDirection::kScrollUpIgnoringWritingMode),
            VKEY_DOWN => Some(ScrollDirection::kScrollDownIgnoringWritingMode),
            _ => None,
        };
        if let Some(direction) = direction {
            // TODO(instrumentation): RecordKeyboardShortcutForAndroid(top/bottom).
            return Some((direction, ScrollGranularity::kScrollByDocument));
        }
    }
    // Source: keyboard_event_manager.cc:99-122
    if modifiers & WebInputEvent::kAltKey != 0 {
        key_code = match key_code {
            VKEY_UP => VKEY_PRIOR,
            VKEY_DOWN => VKEY_NEXT,
            _ => return None,
        };
    }
    if modifiers & WebInputEvent::kControlKey != 0 {
        if disable_ctrl_home_end {
            return None;
        }
        if key_code != VKEY_HOME && key_code != VKEY_END {
            return None;
        }
    }
    // Source: keyboard_event_manager.cc:124-133
    // TODO(instrumentation): Android PageUp/PageDown shortcut recorder.
    // Source: keyboard_event_manager.cc:135-188
    Some(match key_code {
        VKEY_LEFT => (
            ScrollDirection::kScrollLeftIgnoringWritingMode,
            ScrollGranularity::kScrollByLine,
        ),
        VKEY_RIGHT => (
            ScrollDirection::kScrollRightIgnoringWritingMode,
            ScrollGranularity::kScrollByLine,
        ),
        VKEY_UP => (
            ScrollDirection::kScrollUpIgnoringWritingMode,
            ScrollGranularity::kScrollByLine,
        ),
        VKEY_DOWN => (
            ScrollDirection::kScrollDownIgnoringWritingMode,
            ScrollGranularity::kScrollByLine,
        ),
        VKEY_HOME => (
            ScrollDirection::kScrollUpIgnoringWritingMode,
            ScrollGranularity::kScrollByDocument,
        ),
        VKEY_END => (
            ScrollDirection::kScrollDownIgnoringWritingMode,
            ScrollGranularity::kScrollByDocument,
        ),
        VKEY_PRIOR => (
            ScrollDirection::kScrollUpIgnoringWritingMode,
            ScrollGranularity::kScrollByPage,
        ),
        VKEY_NEXT => (
            ScrollDirection::kScrollDownIgnoringWritingMode,
            ScrollGranularity::kScrollByPage,
        ),
        _ => return None,
    })
}

// Page::GetSpatialNavigationController (spatial_navigation_controller.cc) is
// not translated. Every call sits behind IsSpatialNavigationEnabled(), which
// the embedding does not enable until it supplies that controller.
fn SpatialNavigationControllerUnavailable() -> ! {
    panic!("spatial navigation requires its source controller")
}

impl IKeyboardDefaultEngine for KeyboardDefaultEngine {
    // Source: keyboard_event_manager.cc:426-490
    fn HandleKey(&self, input: &KeyboardDefaultInput<'_>) {
        let KeyboardDefaultInput { event, frame } = *input;
        if event.borrow().r#type() == "keydown" {
            let is_process_key = event.borrow().keyCode() == kVKeyProcessKey;
            if !is_process_key && matches!(event.borrow().key(), "Home" | "End") {
                if frame.HandleFocusgroup() {
                    event.borrow_mut().SetDefaultHandled();
                    return;
                }
            }
            frame.HandleEditor();
            if event.borrow().DefaultHandled() {
                return;
            }
            if is_process_key {
                return;
            }
            enum KeyAction {
                Tab,
                Escape,
                Enter,
                ImeSubmit,
                Navigation,
            }
            let action = {
                let event = event.borrow();
                match event.key() {
                    "Tab" => KeyAction::Tab,
                    "Escape" => KeyAction::Escape,
                    "Enter" => KeyAction::Enter,
                    _ if event
                        .KeyEvent()
                        .is_some_and(|key| key.dom_key == 0x00200310) =>
                    {
                        KeyAction::ImeSubmit
                    }
                    _ => KeyAction::Navigation,
                }
            };
            match action {
                KeyAction::Tab => {
                    frame.HandleTab();
                }
                KeyAction::Escape => self.Escape(frame),
                KeyAction::Enter => self.SpatialAction(frame),
                KeyAction::ImeSubmit => self.SpatialAction(frame),
                KeyAction::Navigation => self.Navigation(input),
            }
        } else if event.borrow().r#type() == "keypress" {
            frame.HandleEditor();
            if event.borrow().DefaultHandled() {
                return;
            }
            if event.borrow().key() == "Enter" {
                self.SpatialAction(frame);
            } else if event.borrow().charCode() == ' ' as i32 {
                self.Space(input);
            }
        } else if event.borrow().r#type() == "keyup" {
            if event.borrow().DefaultHandled() {
                return;
            }
            if event.borrow().key() == "Enter" {
                self.SpatialAction(frame);
            }
            let key_code = event.borrow().keyCode();
            frame.FinishScroll(key_code);
        }
    }
}

impl KeyboardDefaultEngine {
    // Source: keyboard_event_manager.cc:492-524
    fn Space(&self, input: &KeyboardDefaultInput<'_>) {
        let event = input.event;
        debug_assert_eq!(event.borrow().r#type(), "keypress");
        if event.borrow().ctrlKey() || event.borrow().metaKey() || event.borrow().altKey() {
            return;
        }
        let direction = if event.borrow().shiftKey() {
            ScrollDirection::kScrollBlockDirectionBackward
        } else {
            ScrollDirection::kScrollBlockDirectionForward
        };
        if input.frame.Scroll(KeyboardScroll::Logical(direction)) {
            event.borrow_mut().SetDefaultHandled();
        }
    }
    // Source: keyboard_event_manager.cc:526-572
    fn Navigation(&self, input: &KeyboardDefaultInput<'_>) {
        let KeyboardDefaultInput { event, frame } = *input;
        debug_assert_eq!(event.borrow().r#type(), "keydown");
        if !frame.HasPage() {
            return;
        };
        if frame.HandleFocusgroup() {
            event.borrow_mut().SetDefaultHandled();
            return;
        }
        if frame.SpatialNavigationEnabled()
            && !IsPageUpOrDownKeyEvent(event.borrow().keyCode(), event.borrow().GetModifiers())
        {
            // page->GetSpatialNavigationController().HandleArrowKeyboardEvent.
            SpatialNavigationControllerUnavailable();
        }
        if event
            .borrow()
            .KeyEvent()
            .is_some_and(|key| key.is_system_key)
        {
            return;
        }
        let (key_code, modifiers, preferences) = {
            let event = event.borrow();
            let preferences = event
                .KeyEvent()
                .map(|key| key.preferences)
                .unwrap_or_default();
            (event.keyCode(), event.GetModifiers(), preferences)
        };
        let Some((direction, granularity)) = MapKeyCodeForScroll(
            key_code,
            modifiers,
            preferences.reserve_control_home_end && frame.MacDisableCtrlHomeEndEnabled(),
            preferences.control_alt_document_scroll,
        ) else {
            return;
        };
        if frame.Scroll(KeyboardScroll::Bubbling(direction, granularity)) {
            event.borrow_mut().SetDefaultHandled();
        }
    }
    // Source: keyboard_event_manager.cc:618-631
    fn Escape(&self, frame: &dyn IKeyboardDefaultFrame) {
        if !frame.HasPage() {
            return;
        }
        if frame.SpatialNavigationEnabled() {
            SpatialNavigationControllerUnavailable();
        }
        frame.CloseOnEscape();
    }
    // Source: keyboard_event_manager.cc:633-653. Enter and IME submit
    // only reach the spatial navigation controller.
    fn SpatialAction(&self, frame: &dyn IKeyboardDefaultFrame) {
        if frame.HasPage() && frame.SpatialNavigationEnabled() {
            SpatialNavigationControllerUnavailable();
        }
    }
}
