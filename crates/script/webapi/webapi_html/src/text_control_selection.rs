//! TextControlElement's selection API (Blink
//! core/html/forms/text_control_element.cc) for HTMLInputElement and
//! HTMLTextAreaElement, moved from the bootstrap's selection block and the
//! facade's `PrepareTextControlSelection`. Interaction's retained editing
//! state owns the selection: the generated members record a
//! [`SelectionRequest`], and the facade runs it through its
//! TextControlSelectionHost door with [`Run`] once the document borrow is
//! released. WebAPI never stores a second selection.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction::editor::TextControlSelectionSnapshot;

pub use crate::idl::SelectionMode;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::value;
use webapi_bindings::idl::{DOMString, IDLException};

/// A selection attribute of the generated members.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionField {
    Start,
    End,
    Direction,
}

/// One selection member call.
#[derive(Clone, Debug, PartialEq)]
pub enum SelectionRequest {
    /// selectionStart / selectionEnd / selectionDirection's getter.
    /// `nullable`: HTMLInputElement's `unsigned long?` / `DOMString?`
    /// (null when the input type does not support selection).
    Get { field: SelectionField, nullable: bool },
    /// selectionStart's setter (text_control_element.cc:332-335).
    SetStart(u32),
    /// selectionEnd's setter (text_control_element.cc:337-340).
    SetEnd(u32),
    /// selectionDirection's setter (text_control_element.cc:342-344).
    SetDirection(DOMString),
    /// setSelectionRange(start, end, direction)
    /// (TextControlElement::setSelectionRangeForBinding).
    SetRange {
        start: u32,
        end: u32,
        direction: Option<DOMString>,
    },
    /// select() (text_control_element.cc:346-355): the whole value.
    Select,
    /// setRangeText(replacement[, start, end[, selectionMode]])
    /// (text_control_element.cc:406-479): `range` is None for the
    /// one-argument overload (the current selection, "preserve"). The
    /// caller has checked the input type and start <= end; the facade runs
    /// it with [`RunSetRangeText`].
    SetRangeText {
        replacement: DOMString,
        range: Option<(u32, u32)>,
        mode: SelectionMode,
    },
}

/// text_control_element.cc:418-425: IndexSizeError when start > end.
pub fn CheckRangeTextBounds(start: u32, end: u32) -> Result<(), IDLException> {
    if start > end {
        return Err(IDLException::DOM(
            "IndexSizeError",
            format!(
                "The provided start value ({start}) is larger than the provided end value ({end})."
            ),
        ));
    }
    Ok(())
}

/// TextControlElement::setRangeText (text_control_element.cc:413-479) on
/// the text control `receiver` whose value (InnerEditorValue) is `value`:
/// the replaced value is set without events (SetValue(kDispatchNoEvent,
/// kDoNotSet), the DOM owner's kSetControlValue emitted through `emit`),
/// then the selection follows `mode` (setSelectionRangeForBinding with no
/// direction, through the door's `write`).
pub fn RunSetRangeText(
    replacement: &[u16],
    range: Option<(u32, u32)>,
    mode: SelectionMode,
    receiver: u64,
    value: &[u16],
    read: &dyn Fn(u64) -> Option<TextControlSelectionSnapshot>,
    write: &dyn Fn(u64, usize, usize, bool) -> bool,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let selection = read(receiver).unwrap_or(TextControlSelectionSnapshot {
        start: 0,
        end: 0,
        backward: false,
    });
    let (selection_start, selection_end) = (selection.start, selection.end);
    // setRangeText(replacement): selectionStart(), selectionEnd(), preserve.
    let (start, end) = range.map_or((selection_start, selection_end), |(start, end)| {
        (start as usize, end as usize)
    });
    let text_length = value.len();
    let start = start.min(text_length);
    let end = end.min(text_length);
    let mut text = Vec::with_capacity(start + replacement.len() + (text_length - end.max(start)));
    text.extend_from_slice(&value[..start]);
    text.extend_from_slice(replacement);
    text.extend_from_slice(&value[end.max(start)..]);
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kSetControlValue,
        target_node_id: receiver,
        value: String::from_utf16_lossy(&text),
        utf16_value: Some(text.into()),
        ..Default::default()
    });
    let replacement_length = replacement.len();
    let (mut new_start, mut new_end) = (selection_start, selection_end);
    match mode {
        SelectionMode::Select => {
            new_start = start;
            new_end = start + replacement_length;
        }
        SelectionMode::Start => {
            new_start = start;
            new_end = start;
        }
        SelectionMode::End => {
            new_start = start + replacement_length;
            new_end = new_start;
        }
        SelectionMode::Preserve => {
            let delta = replacement_length as isize - (end as isize - start as isize);
            if new_start > end {
                new_start = (new_start as isize + delta).max(0) as usize;
            } else if new_start > start {
                new_start = start;
            }
            if new_end > end {
                new_end = (new_end as isize + delta).max(0) as usize;
            } else if new_end > start {
                new_end = start + replacement_length;
            }
        }
    }
    write(receiver, new_start, new_end, false);
    HostResult::default()
}

// cpp: text_control_element.cc:728-743 DirectionString. The retained
// selection records a backward flag; a selection without one reads as
// forward, as before.
fn Direction(snapshot: &TextControlSelectionSnapshot) -> &'static str {
    if snapshot.backward {
        "backward"
    } else {
        "forward"
    }
}

/// Run `request` on the text control `receiver` through the door's `read`
/// and `write` (start, end, backward; false when the control's type does
/// not support selection).
pub fn Run(
    request: SelectionRequest,
    receiver: u64,
    read: &dyn Fn(u64) -> Option<TextControlSelectionSnapshot>,
    write: &dyn Fn(u64, usize, usize, bool) -> bool,
) -> HostResult {
    let snapshot = read(receiver);
    // select() on an input whose type does not support selection does
    // nothing (HTMLInputElement::select raises no exception).
    let is_select = request == SelectionRequest::Select;
    let current = || {
        snapshot.unwrap_or(TextControlSelectionSnapshot {
            start: 0,
            end: 0,
            backward: false,
        })
    };
    let (start, end, backward) = match request {
        SelectionRequest::Get { field, nullable } => {
            let Some(snapshot) = snapshot else {
                return if nullable {
                    value(HostValue::Null(JavaScriptNull))
                } else {
                    let empty = match field {
                        SelectionField::Direction => HostValue::String("forward".into()),
                        _ => HostValue::Number(0.0),
                    };
                    value(empty)
                };
            };
            return value(match field {
                SelectionField::Start => HostValue::Number(snapshot.start as f64),
                SelectionField::End => HostValue::Number(snapshot.end as f64),
                SelectionField::Direction => HostValue::String(Direction(&snapshot).into()),
            });
        }
        SelectionRequest::SetStart(start) => {
            let current = current();
            let start = start as usize;
            (start, start.max(current.end), current.backward)
        }
        SelectionRequest::SetEnd(end) => {
            let current = current();
            let end = end as usize;
            (end.min(current.start), end, current.backward)
        }
        SelectionRequest::SetDirection(direction) => {
            let current = current();
            (current.start, current.end, direction.ToText() == "backward")
        }
        SelectionRequest::SetRange {
            start,
            end,
            direction,
        } => (
            start as usize,
            end as usize,
            direction.is_some_and(|direction| direction.ToText() == "backward"),
        ),
        SelectionRequest::Select => (0, u32::MAX as usize, false),
        // Run by `RunSetRangeText`, which also needs the value.
        SelectionRequest::SetRangeText { .. } => {
            return webapi_bindings::host_result::type_error("Illegal invocation")
        }
    };
    if write(receiver, start, end, backward) {
        return HostResult::default();
    }
    if is_select {
        return HostResult::default();
    }
    // HTMLInputElement::setSelectionRangeForBinding and the selection
    // setters: the input type does not support the selection API.
    IDLException::DOM(
        "InvalidStateError",
        "The input element's type does not support selection.",
    )
    .IntoHostResult()
}
