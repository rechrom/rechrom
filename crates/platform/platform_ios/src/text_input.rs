//! UIKit text client. Keep the weak surface token for the provider's lifetime.
//! render_widget_host_view_ios_uiview.mm:457-464,1003-1006,1090-1158.
use super::{Event, Handle, Scene};
use platform::text_input::{CaretRect, ImeCommand, ImeCommands, TextInputProvider, TextInputState};
use platform::text_input::{ImeTextSpan, TextInputAction, TextInputMode, TextInputType};
use std::{ffi::c_void, sync::Arc};

pub(super) struct TextInput {
    pub handle: Arc<Handle>,
    pub commands: ImeCommands,
}

impl TextInputProvider for TextInput {
    fn commands(&self) -> &ImeCommands {
        &self.commands
    }

    fn cancel_composition(&self) {
        unsafe { rc_cancel_composition(self.handle.0) }
    }

    fn update_geometry(&self, caret: Option<CaretRect>) {
        let (x, y, w, h) = caret.map_or((0., 0., 0., 0.), |r| (r.x, r.y, r.width, r.height));
        unsafe { rc_caret(self.handle.0, x, y, w, h) }
    }

    fn update_state(&self, state: Option<TextInputState>) {
        let view = self.handle.0;
        let Some(s) = state else {
            unsafe { rc_editable(view, std::ptr::null(), std::ptr::null(), 0) };
            return;
        };
        // ios_extended_text_input_traits.mm: KeyboardTypeForState first consults
        // inputmode, then the control type. Values below are RCBridge.h tags.
        let keyboard = match s.mode {
            TextInputMode::Email => 1,
            TextInputMode::Url => 2,
            TextInputMode::Tel => 3,
            TextInputMode::Numeric => 4,
            TextInputMode::Decimal => 5,
            TextInputMode::Search => 6,
            TextInputMode::Text | TextInputMode::Default | TextInputMode::None => {
                match s.input_type {
                    TextInputType::Email => 1,
                    TextInputType::Url => 2,
                    TextInputType::Telephone => 3,
                    TextInputType::Number => 4,
                    TextInputType::Search => 6,
                    _ => 0,
                }
            }
        };
        let action = match s.action {
            TextInputAction::Done => 1,
            TextInputAction::Go => 2,
            TextInputAction::Next => 3,
            TextInputAction::Search => 4,
            TextInputAction::Send => 5,
            TextInputAction::Default | TextInputAction::Enter | TextInputAction::Previous => 0,
        };
        let marked = s.composition.clone().unwrap_or(0..0);
        let state = TextState {
            document: s.document_token,
            node: s.node_id,
            sequence: s.ime_sequence,
            start: s.selection.start,
            end: s.selection.end,
            marked_start: marked.start,
            marked_end: marked.end,
            keyboard,
            action,
            secure: s.input_type == TextInputType::Password,
            hide_keyboard: s.mode == TextInputMode::None,
        };
        unsafe { rc_editable(view, &state, s.text.as_ptr(), s.text.len()) };
    }
}

// Borrowed by the UIKit responder only during rc_editable. The document token
// distinguishes identical node IDs in different Pages or across navigation.
#[repr(C)]
struct TextState {
    document: [u64; 2],
    node: u64,
    sequence: u64,
    start: usize,
    end: usize,
    marked_start: usize,
    marked_end: usize,
    keyboard: u8,
    action: u8,
    secure: bool,
    hide_keyboard: bool,
}

extern "C" {
    fn rc_editable(handle: *const c_void, state: *const TextState, text: *const u16, len: usize);
    fn rc_caret(handle: *const c_void, x: f64, y: f64, w: f64, h: f64);
    fn rc_cancel_composition(handle: *const c_void);
}

// Selection is relative to marked text for ImeSetComposition and absolute
// for SetEditableSelectionOffsets / replacement. All offsets are UTF-16.
#[no_mangle]
unsafe extern "C" fn rc_text(
    scene: &Scene,
    kind: u8,
    ime_sequence: u64,
    units: *const u16,
    len: usize,
    start: usize,
    end: usize,
) {
    let text = if len == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(std::slice::from_raw_parts(units, len))
    };
    let command = match kind {
        0 => ImeCommand::CommitText(text),
        1 => {
            // One solid underline covers the preedit, including surrogate pairs.
            let spans = if len == 0 {
                Vec::new()
            } else {
                vec![ImeTextSpan {
                    end_offset: u32::try_from(len).unwrap_or(u32::MAX),
                    ..Default::default()
                }]
            };
            ImeCommand::SetComposition {
                text,
                selection: (start <= end && end <= len).then_some(start..end),
                spans,
            }
        }
        2 => ImeCommand::FinishComposition,
        3 if start <= end => ImeCommand::SetSelection(start..end),
        4 if start <= end => ImeCommand::ReplaceText {
            range: start..end,
            text,
        },
        _ => return,
    };
    scene.send(Event::Ime(command, ime_sequence));
}
