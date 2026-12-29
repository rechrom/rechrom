//! One native text client per canvas. As with the UIKit text client,
//! the Page owns the editing state. All offsets are UTF-16 code units.
use platform::text_input::{
    CaretRect, ImeCommand, ImeCommands, ImeTextSpan, ImeTextSpanThickness as Thickness,
    ImeTextSpanUnderlineStyle as Underline, TextInputAction, TextInputMode, TextInputProvider,
    TextInputState, TextInputType,
};
use std::{cell::Cell, rc::Rc};

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn text_input(
        editor: u32,
        sequence: u32,
        text: *const u16,
        len: usize,
        start: usize,
        end: usize,
        kind: u8,
        mode: u8,
        action: u8,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        show_ime_if_needed: bool,
    );
    fn text_input_end();
}

/// Reverse Blink's TextFormat mapping (core/editing/ime/edit_context.cc:138-190).
/// The web API exposes the underline only. Leave other ui::ImeTextSpan
/// attributes at their composition defaults.
pub fn composition_spans(formats: &[u8], text: &str) -> Vec<ImeTextSpan> {
    if formats.is_empty() {
        return Vec::new();
    }
    let len = text.encode_utf16().count();
    formats
        .chunks_exact(10)
        .filter_map(|record| {
            let start_offset = u32::from_le_bytes(record[0..4].try_into().unwrap());
            let end_offset = u32::from_le_bytes(record[4..8].try_into().unwrap());
            if start_offset >= end_offset || end_offset as usize > len {
                return None;
            }
            let underline_style = match record[8] {
                0 => Underline::kNone,
                1 => Underline::kSolid,
                2 => Underline::kDot,
                3 => Underline::kDash,
                4 => Underline::kSquiggle,
                _ => return None,
            };
            let thickness = match record[9] {
                0 => Thickness::kNone,
                1 => Thickness::kThin,
                2 => Thickness::kThick,
                _ => return None,
            };
            Some(ImeTextSpan {
                start_offset,
                end_offset,
                underline_style,
                thickness,
                ..Default::default()
            })
        })
        .collect()
}

#[derive(Clone, Default)]
pub(super) struct TextInput {
    commands: ImeCommands,
    editor: Rc<Cell<u32>>,
    caret: Cell<Option<CaretRect>>,
}

impl TextInputProvider for TextInput {
    fn commands(&self) -> &ImeCommands {
        &self.commands
    }

    fn update_geometry(&self, caret: Option<CaretRect>) {
        self.caret.set(caret);
    }

    fn cancel_composition(&self) {
        // Ignore commands still in transit from a previously focused editor.
        self.editor.set(self.editor.get().wrapping_add(1));
        unsafe { text_input_end() }
    }

    fn update_state(&self, state: Option<TextInputState>) {
        let Some(s) = state else {
            // The window cancels the previous editor before publishing None.
            return;
        };
        let kind = match s.input_type {
            TextInputType::Text => 0,
            TextInputType::TextArea => 1,
            TextInputType::Password => 2,
            TextInputType::Search => 3,
            TextInputType::Email => 4,
            TextInputType::Number => 5,
            TextInputType::Telephone => 6,
            TextInputType::Url => 7,
        };
        let mode = match s.mode {
            TextInputMode::Default => 0,
            TextInputMode::None => 1,
            TextInputMode::Text => 2,
            TextInputMode::Tel => 3,
            TextInputMode::Url => 4,
            TextInputMode::Email => 5,
            TextInputMode::Numeric => 6,
            TextInputMode::Decimal => 7,
            TextInputMode::Search => 8,
        };
        let action = match s.action {
            TextInputAction::Default => 0,
            TextInputAction::Enter => 1,
            TextInputAction::Done => 2,
            TextInputAction::Go => 3,
            TextInputAction::Next => 4,
            TextInputAction::Previous => 5,
            TextInputAction::Search => 6,
            TextInputAction::Send => 7,
        };
        let r = self.caret.get().unwrap_or_default();
        // Do not mirror password contents into the embedding document.
        let ptr = if s.input_type == TextInputType::Password {
            std::ptr::null()
        } else {
            s.text.as_ptr()
        };
        unsafe {
            text_input(
                self.editor.get(),
                s.ime_sequence as u32,
                ptr,
                s.text.len(),
                s.selection.start,
                s.selection.end,
                kind,
                mode,
                action,
                r.x,
                r.y,
                r.width,
                r.height,
                s.show_ime_if_needed,
            )
        }
    }
}

impl super::CanvasWindow {
    pub fn ime(&self, editor: u32, sequence: u32, command: ImeCommand) {
        if self.text_input.editor.get() == editor {
            self.text_input
                .commands
                .send_with_sequence(command, sequence.into());
        }
    }
}
