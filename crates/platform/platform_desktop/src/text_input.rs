//! Desktop input method client. The window event loop and the application
//! share the IME session, including the composing bit used by hardware keys.
use platform::text_input::{CaretRect, ImeCommand, ImeCommands, TextInputProvider, TextInputState};
use std::{cell::Cell, rc::Rc, sync::Arc};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::Ime,
    window::Window,
};

#[derive(Default)]
pub(super) struct DesktopIme {
    commands: ImeCommands,
    composing: Cell<bool>,
}

impl DesktopIme {
    pub fn bind(self: &Rc<Self>, window: Arc<Window>) -> Box<dyn TextInputProvider> {
        window.set_ime_allowed(true);
        Box::new(DesktopTextInput {
            window,
            ime: self.clone(),
        })
    }

    pub fn composing(&self) -> bool {
        self.composing.get()
    }

    pub fn finish(&self) {
        if self.composing.replace(false) {
            self.commands.send(ImeCommand::FinishComposition);
        }
    }

    pub fn handle(&self, event: Ime) {
        match event {
            Ime::Preedit(text, selection) => {
                // winit can clear the old preedit immediately before Commit.
                // Clearing removes the text but does not end the IME session.
                if text.is_empty() && !self.composing() {
                    return;
                }
                self.composing.set(true);
                // winit uses UTF-8 byte offsets. Blink uses UTF-16 code units.
                let offset = |byte: usize| {
                    text[..text.floor_char_boundary(byte.min(text.len()))]
                        .encode_utf16()
                        .count()
                };
                let selection = selection.map(|(start, end)| offset(start)..offset(end));
                self.commands.send(ImeCommand::SetComposition {
                    text,
                    selection,
                    spans: Vec::new(),
                });
            }
            Ime::Commit(text) if !text.is_empty() => {
                self.composing.set(false);
                self.commands.send(ImeCommand::CommitText(text));
            }
            Ime::Commit(_) | Ime::Disabled => self.finish(),
            Ime::Enabled => {}
        }
    }
}

struct DesktopTextInput {
    window: Arc<Window>,
    ime: Rc<DesktopIme>,
}

impl TextInputProvider for DesktopTextInput {
    fn commands(&self) -> &ImeCommands {
        &self.ime.commands
    }

    fn update_geometry(&self, caret: Option<CaretRect>) {
        if let Some(rect) = caret {
            self.window.set_ime_cursor_area(
                LogicalPosition::new(rect.x, rect.y),
                LogicalSize::new(rect.width, rect.height),
            );
        }
    }

    fn update_state(&self, state: Option<TextInputState>) {
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::{ImeTextState, WindowExtMacOS};
            self.window.set_ime_text_state(state.map(|s| ImeTextState {
                text: String::from_utf16_lossy(&s.text),
                selection: s.selection,
                composition: s.composition,
            }));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = state;
    }

    fn cancel_composition(&self) {
        // Clear the local flag before winit queues Disabled. No finish
        // command may be delivered to a different focused widget.
        if self.ime.composing.replace(false) {
            self.window.set_ime_allowed(false);
            self.window.set_ime_allowed(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn capture() -> (DesktopIme, Rc<RefCell<Vec<ImeCommand>>>) {
        let ime = DesktopIme::default();
        let received = Rc::new(RefCell::new(Vec::new()));
        let sink = received.clone();
        ime.commands
            .connect(move |command, _| sink.borrow_mut().push(command))
            .unwrap();
        (ime, received)
    }

    #[test]
    fn ime_preedit_converts_utf8_byte_selection_and_finishes_on_focus_loss() {
        let (ime, events) = capture();
        ime.handle(Ime::Preedit("你🙂好".into(), Some((3, 7))));
        assert!(ime.composing());
        ime.finish();
        assert!(!ime.composing());
        ime.handle(Ime::Commit("新".into()));
        assert!(matches!(&events.borrow()[..], [
            ImeCommand::SetComposition { selection: Some(range), .. },
            ImeCommand::FinishComposition,
            ImeCommand::CommitText(text),
        ] if *range == (1..3) && text == "新"));
    }

    #[test]
    fn ime_clear_before_commit_does_not_commit_or_duplicate_text() {
        let (ime, events) = capture();
        ime.handle(Ime::Preedit("ni".into(), Some((2, 2))));
        ime.handle(Ime::Preedit(String::new(), None));
        ime.handle(Ime::Commit("你".into()));
        ime.handle(Ime::Disabled);
        assert!(matches!(&events.borrow()[..], [
            ImeCommand::SetComposition { text: before, .. },
            ImeCommand::SetComposition { text: clear, .. },
            ImeCommand::CommitText(text),
        ] if before == "ni" && clear.is_empty() && text == "你"));
    }
}
