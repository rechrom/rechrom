//! Key and character dispatch for one widget. The selected engine can be
//! shared by a Page. Each local root lends its own state on every call.
#![allow(non_snake_case)]

mod web_frame_widget_impl;
pub use web_frame_widget_impl::KeyboardInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::host::input_preferences::InputPreferences;
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use std::cell::Cell;

// Source: core/frame/web_frame_widget_impl.h:1316-1324.
#[derive(Default)]
pub struct WidgetKeyboardState {
    pub suppress_next_keypress_event: Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusedPluginKeyboardState {
    NotEmbeddedObject,
    EmbeddedObject {
        supports_keyboard_focus: Option<bool>,
    },
}

// Kept: web_frame_widget_impl.cc:1436-1470. Access key handling may run
// script. The subsequent character still belongs to the same LocalFrame.
pub trait IKeyboardInputFrame {
    fn KeyEvent(&self, event: &WebKeyboardEvent) -> WebInputEventResult;
    fn HandleAccessKey(&self, event: &WebKeyboardEvent) -> bool;
}

// Kept: WebFrameWidgetImpl resolves focus and the local root through the
// embedding (web_frame_widget_impl.cc:1061-1150,1419-1470).
pub trait IKeyboardInputClient {
    fn HandlePopupKeyEvent(&self, event: &WebKeyboardEvent) -> Option<WebInputEventResult>;
    fn WithFocusedFrame(
        &self,
        run: &dyn Fn(&dyn IKeyboardInputFrame) -> WebInputEventResult,
    ) -> Option<WebInputEventResult>;
    fn HasLocalRoot(&self) -> bool;
    fn FocusedPluginKeyboardState(&self) -> Option<FocusedPluginKeyboardState>;
    fn SendKeyboardContextMenu(&self);
}

// Kept: web_frame_widget_impl.cc:1061-1150,1419-1470. KeyDown and Char
// share suppression and popup ordering independently of editor commands.
pub trait IKeyboardInputEngine: 'static {
    fn HandleInput(
        &self,
        event: &WebKeyboardEvent,
        state: &WidgetKeyboardState,
        preferences: &InputPreferences,
        client: &dyn IKeyboardInputClient,
    ) -> WebInputEventResult;
}
