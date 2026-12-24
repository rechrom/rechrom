//! InputConnection events are delivered by the scene on the main Looper.
//! Both Android Editable and the Page use UTF-16 offsets.
use super::{Event, Handle, Scene};
use platform::text_input::{CaretRect, ImeCommand, ImeCommands, TextInputProvider, TextInputState};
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
        if let Some(r) = caret {
            unsafe { rc_caret(self.handle.0, r.x, r.y, r.width, r.height) }
        }
    }

    fn update_state(&self, state: Option<TextInputState>) {
        unsafe {
            match state {
                Some(s) => {
                    let (start, end) = s
                        .composition
                        .map_or((-1, -1), |r| (r.start as i32, r.end as i32));
                    rc_editable(
                        self.handle.0,
                        s.ime_sequence,
                        s.text.as_ptr(),
                        s.text.len(),
                        s.selection.start,
                        s.selection.end,
                        start,
                        end,
                    )
                }
                None => rc_editable(self.handle.0, 0, std::ptr::null(), 0, 0, 0, -1, -1),
            }
        }
    }
}

extern "C" {
    fn rc_cancel_composition(handle: *mut c_void);
    fn rc_caret(handle: *mut c_void, x: f64, y: f64, w: f64, h: f64);
    fn rc_editable(
        handle: *mut c_void,
        sequence: u64,
        text: *const u16,
        len: usize,
        start: usize,
        end: usize,
        marked_start: i32,
        marked_end: i32,
    );
}

// Ranges are UTF-16 relative to the marked text, including surrogate pairs.
#[no_mangle]
unsafe extern "C" fn rc_android_text(
    scene: &Scene,
    kind: u8,
    sequence: u64,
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
        1 => ImeCommand::SetComposition {
            text,
            selection: (start <= end && end <= len).then_some(start..end),
            spans: Vec::new(),
        },
        2 => ImeCommand::FinishComposition,
        _ => return,
    };
    scene.send(Event::Ime(command, sequence));
}
