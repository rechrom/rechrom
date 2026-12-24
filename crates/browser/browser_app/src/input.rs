//! Browser accelerators shared by window implementations.
use crate::engine::Command;
use interaction::input_events::EventModifiers;

pub(crate) fn accelerator(key: &str, modifiers: EventModifiers) -> Option<Command> {
    let command = modifiers.control || modifiers.meta;
    if command && key.eq_ignore_ascii_case("l") {
        Some(Command::FocusAddress)
    } else if command && key.eq_ignore_ascii_case("r") {
        Some(Command::Reload)
    } else if command && key.eq_ignore_ascii_case("t") {
        Some(Command::NewTab)
    } else if command && key.eq_ignore_ascii_case("w") {
        Some(Command::CloseActiveTab)
    } else if modifiers.control && key == "Tab" {
        Some(Command::CycleTab(if modifiers.shift { -1 } else { 1 }))
    } else if modifiers.alt && key == "ArrowLeft" {
        Some(Command::Back)
    } else if modifiers.alt && key == "ArrowRight" {
        Some(Command::Forward)
    } else {
        None
    }
}
