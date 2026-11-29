// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/public/mojom/input/input_handler.mojom
// (struct EditCommand)
//! The browser's edit commands for the next key event
//! (`blink.mojom.EditCommand`), sent with the key through
//! `WidgetInputHandler::DispatchEvent` after
//! `SetEditCommandsForNextKeyEvent`. Blink keeps the vector on
//! WebFrameWidgetImpl (`edit_commands_`) and executes each one by name in
//! `HandleCurrentKeyboardEvent` (`WebLocalFrameImpl::ExecuteCommand(name,
//! value)` -> `Editor::ExecuteCommand`), which resolves the name to its
//! `EditingCommandType`.

/// blink.mojom.EditCommand { string name; string value; }.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditCommand {
    pub name: String,
    pub value: String,
}
impl EditCommand {
    /// A command without a value, as the platform key bindings send it.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: String::new(),
        }
    }
}
