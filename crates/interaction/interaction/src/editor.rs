//! WebAPI topic: Blink core/editing values the bindings call: Document
//! execCommand / queryCommand* (Editor commands), the DOM Selection and the
//! text-control selection snapshots.

pub use crate::event_dispatch_unit::dispatcher::EditorCommandError;
pub use crate::frame::{
    DOMSelectionSnapshot, DocumentEditorCommandOperation, DocumentEditorCommandResult,
    TextControlSelectionSnapshot,
};
/// core/xml XMLSerializer's markup (MarkupAccumulator in forced XML mode,
/// crate `interaction_editing`).
pub use interaction_editing::core::editing::serializers::markup_accumulator::SerializeToXMLString;
