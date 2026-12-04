//! TextControlElement's selection API (Blink
//! core/html/forms/text_control_element.cc) for HTMLInputElement and
//! HTMLTextAreaElement, moved from the bootstrap's selection block and the
//! facade's `PrepareTextControlSelection`. Interaction's retained editing
//! state owns the selection: the generated members record a
//! [`SelectionRequest`], and the facade runs it through its
//! TextControlSelectionHost door with [`Run`] once the document borrow is
//! released. WebAPI never stores a second selection.

use interaction::editor::TextControlSelectionSnapshot;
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
