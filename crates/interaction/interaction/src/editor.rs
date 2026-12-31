//! WebAPI topic: Blink core/editing values the bindings call: Document
//! execCommand / queryCommand* (Editor commands), the DOM Selection and the
//! text-control selection snapshots.

pub use interaction_editing::core::editing::editing_event_dispatch::EditorCommandError;
pub use crate::frame::{DOMSelectionSnapshot, TextControlSelectionSnapshot};
pub use interaction_editing::{
    DocumentEditorCommandOperation, DocumentEditorCommandResult, DocumentEditorCommandValue,
};

impl crate::Interaction<'_> {
    /// Script and native callers share the installed editing engine. The
    /// value check can call script, so release the frame's borrows first.
    pub fn DocumentEditorCommand<'v>(
        &self,
        document: &crate::mutation::InteractionDocument,
        operation: DocumentEditorCommandOperation,
        name: &str,
        value: impl Into<DocumentEditorCommandValue<'v>>,
    ) -> Result<DocumentEditorCommandResult, EditorCommandError> {
        let Some(engine) = &self.units.components.editing else {
            return Ok(operation.Unavailable());
        };
        engine.Command(self, document, operation, name, value.into())
    }
}

/// core/xml XMLSerializer's markup (MarkupAccumulator in forced XML mode,
/// crate `interaction_editing`).
pub use interaction_editing::core::editing::serializers::markup_accumulator::SerializeToXMLString;
