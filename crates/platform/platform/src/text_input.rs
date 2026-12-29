//! Per-window text input on the UI sequence. Commands go to the focused
//! widget. Page replies carry its editable state and geometry.
//! See content/browser/renderer_host/render_widget_host_view_ios.mm:765-794,
//! 812-829,865-876 and render_widget_host_view_ios_uiview.mm:457-464,1090-1158.

pub use foundation::paint_rect::PaintRect as CaretRect;
pub use interaction::input_events::{ImeTextSpan, ImeTextSpanThickness, ImeTextSpanUnderlineStyle};
use interaction::input_events::{
    CompositionEvent, CompositionEventType, InputEvent, TextInputEvent, TextInputRange,
};
pub use interaction::queries::{TextInputAction, TextInputMode, TextInputState, TextInputTraits, TextInputType};
use std::{cell::OnceCell, io, ops::Range, rc::Rc};

/// A visible editable control in window DIPs. The identity relates a tap
/// to a subsequent TextInputState without exposing unfocused field values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInputRegion {
    pub document_token: [u64; 2],
    pub node_id: u64,
    pub bounds: foundation::paint_rect::PaintRect,
    pub traits: TextInputTraits,
}

/// The platform owns the native text client. It may share its window or
/// surface with other providers. All calls and callbacks stay on the UI thread.
pub trait TextInputProvider {
    fn commands(&self) -> &ImeCommands;
    fn update_state(&self, state: Option<TextInputState>);
    fn update_geometry(&self, caret: Option<CaretRect>);
    /// Optional snapshot for hosts requiring synchronous user activation.
    /// An empty slice invalidates the previous frame's targets.
    fn update_input_regions(&self, _regions: &[TextInputRegion]) {}
    /// Discard native marked text on a change of editor. Never commit it
    /// into the new field. The Page owns the previous editing transaction.
    fn cancel_composition(&self);
}

/// UTF-16 offsets. The preedit selection is relative to the new string.
/// Selection and replacement ranges are absolute in the focused editable.
#[derive(Debug)]
pub enum ImeCommand {
    SetComposition {
        text: String,
        selection: Option<Range<usize>>,
        spans: Vec<ImeTextSpan>,
    },
    CommitText(String),
    FinishComposition,
    SetSelection(Range<usize>),
    ReplaceText {
        range: Range<usize>,
        text: String,
    },
}

impl ImeCommand {
    /// The editor starts composition on the first nonempty update. An
    /// empty update removes preedit, whereas finishing keeps the text.
    pub fn into_input(self, ime_sequence: u64) -> InputEvent {
        let (text, range) = match self {
            Self::SetComposition {
                text,
                selection,
                spans,
            } => {
                return InputEvent::Composition(CompositionEvent {
                    ime_sequence,
                    r#type: CompositionEventType::kUpdate,
                    data: text,
                    selection: selection.map(|r| (r.start, r.end)),
                    spans,
                    ..Default::default()
                });
            }
            Self::FinishComposition => {
                return InputEvent::Composition(CompositionEvent {
                    ime_sequence,
                    r#type: CompositionEventType::kEnd,
                    ..Default::default()
                });
            }
            Self::CommitText(text) => (text, None),
            Self::SetSelection(range) => (String::new(), Some(TextInputRange::Select(range))),
            Self::ReplaceText { range, text } => (text, Some(TextInputRange::Replace(range))),
        };
        InputEvent::TextInput(TextInputEvent {
            ime_sequence,
            range,
            text,
            ..Default::default()
        })
    }
}

/// A window and its native callbacks share one endpoint. Delivery is inline
/// so a following key cannot overtake a commit. The receiver only enqueues
/// work on the existing browser queue and never calls back into the platform.
#[derive(Clone, Default)]
pub struct ImeCommands(Rc<OnceCell<Box<dyn Fn(ImeCommand, u64)>>>);

impl ImeCommands {
    /// Connect exactly once, when the window is attached.
    pub fn connect(&self, enqueue: impl Fn(ImeCommand, u64) + 'static) -> io::Result<()> {
        self.0.set(Box::new(enqueue)).map_err(|_| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "IME already connected to a window",
            )
        })
    }

    pub fn send(&self, command: ImeCommand) {
        self.send_with_sequence(command, 0);
    }

    /// A nonzero sequence is echoed by TextInputState after dispatch,
    /// including when the document rejects the edit.
    pub fn send_with_sequence(&self, command: ImeCommand, sequence: u64) {
        if let Some(enqueue) = self.0.get() {
            enqueue(command, sequence);
        }
    }
}
