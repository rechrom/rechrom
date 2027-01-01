//! BeforeTextInsertedEvent input shared by typing, fragment replacement and IME.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! typing_command.cc:402-448, html_text_area_element.cc:94-102,512-548,
//! text_field_input_type.cc:670-712.
use super::{editing_event_dispatch::EditingEventDispatch, editing_owners::ReadNode};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    TextField,
    TextArea,
}

// HTMLTextAreaElement::ComputeLengthForAPIValue, also used by constraint validation.
pub fn ComputeLengthForAPIValue(text: &[u16]) -> usize {
    text.len() - text.windows(2).filter(|pair| pair == &&[13, 10]).count()
}

impl ControlKind {
    pub fn Length(self, text: &[u16]) -> usize {
        match self {
            Self::TextField => text.len(),
            Self::TextArea => ComputeLengthForAPIValue(text),
        }
    }

    /// Measure the selection while the iterator borrows its layout. A CR and
    /// LF in separate runs still form one textarea API character.
    pub(crate) fn RenderedLength(
        self,
        positions: &super::editing_position_context::EditingPositionContext<'_>,
        range: dom::DOMStaticRange,
    ) -> usize {
        use super::{
            editing_position_context::RangePositions,
            iterators::{
                text_iterator::TextIterator, text_iterator_behavior::TextIteratorBehavior,
            },
        };
        let (start, end) = RangePositions(range);
        let mut behavior = TextIteratorBehavior::default();
        behavior.SetEmitsOriginalText(false);
        let mut text = TextIterator::new(positions, &start, &end, behavior);
        let mut length = 0;
        let mut after_cr = false;
        while !text.AtEnd() {
            length += self.RunLength(text.GetTextState().CurrentRun(), &mut after_cr);
            text.Advance();
        }
        length
    }

    fn RunLength(self, run: &[u16], after_cr: &mut bool) -> usize {
        if self == Self::TextField || run.is_empty() {
            return run.len();
        }
        let joined = *after_cr && run[0] == 10;
        *after_cr = run.last() == Some(&13);
        self.Length(run) - usize::from(joined)
    }
}

pub struct ControlInsertionContext<'a> {
    pub kind: ControlKind,
    pub current: &'a [u16],
    pub max_length: i32,
    /// Only a focused control can replace a selection. Reading a fragment's
    /// live range may require layout and may invalidate the edit.
    pub selected_length: Option<&'a dyn Fn() -> Option<usize>>,
}

// Kept: the frame installs the input policy independently of the DOM value owner.
pub trait IControlInsertionEngine: 'static {
    /// None aborts the edit. An empty slice can still replace a range.
    fn Filter<'t>(
        &self,
        context: &ControlInsertionContext<'_>,
        text: &'t [u16],
    ) -> Option<Cow<'t, [u16]>>;
}

pub(super) struct ControlValue {
    pub value: Vec<u16>,
    kind: ControlKind,
    max_length: i32,
    focused: bool,
}

impl ControlValue {
    pub fn Read(frame: &dyn EditingEventDispatch, id: u64) -> Option<Self> {
        let focused = frame
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id)
            == Some(id);
        ReadNode(frame.Document(), id, |document, node, i| Self {
            value: document.TextControlInnerEditorBuffer(i),
            kind: if node.IsHTMLElement("textarea") {
                ControlKind::TextArea
            } else {
                ControlKind::TextField
            },
            max_length: document.TextControlMaxLength(i),
            focused,
        })
    }

    pub fn Filter<'t>(
        &self,
        frame: &dyn EditingEventDispatch,
        text: &'t [u16],
        selected: impl Fn(ControlKind) -> Option<usize>,
    ) -> Option<Cow<'t, [u16]>> {
        let length = || selected(self.kind);
        frame.ControlInsertionEngine()?.Filter(
            &ControlInsertionContext {
                kind: self.kind,
                current: &self.value,
                max_length: self.max_length,
                selected_length: self.focused.then_some(&length),
            },
            text,
        )
    }
}

#[test]
fn selected_length_matches_the_whole_value_across_utf16_runs() {
    let text = [0xd83d, 0xde00, 13, 10, 13, 13, 10, 10, 0xd800, 13];
    for kind in [ControlKind::TextField, ControlKind::TextArea] {
        for split in 0..=text.len() {
            let mut after_cr = false;
            let length: usize = [&text[..split], &[], &text[split..]]
                .into_iter()
                .map(|run| kind.RunLength(run, &mut after_cr))
                .sum();
            assert_eq!(length, kind.Length(&text), "split at {split}");
        }
    }
}
