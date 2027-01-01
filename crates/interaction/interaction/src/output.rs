//! One synchronous mutation stream per Page. The sink is replaceable even
//! after attachment. Delivery never holds a borrow of the sink slot. Input
//! dispositions and wheel acknowledgements remain replies to their callers.

pub use interaction_hit_testing::frame::{FrameMutation, ScrollIntoView};
pub use crate::frame_attachment::PageOutputSink;
pub use crate::engine::clients::{HostMutation, HostOutput};
pub use interaction_editing::{FragmentMutation, FragmentSource};
pub use layout::values::{EditingMutation, EditingOutput, SelectionMutation};

/// A frame-scoped mutation always carries its original frame id. Chrome
/// already carries its frame or Document identity. Cursor and validation
/// belong to the Page's widget.
pub enum OutputMutation<'a> {
    Frame { frame: u64, mutation: InteractionOutput<'a> },
    Host(HostOutput<'a>),
    Editing { frame: u64, output: EditingOutput<'a> },
    Chrome(ChromeEffect),
    Cursor(Cursor),
    Validation(crate::embedder::validation::ValidationMessageOutput),
}

/// Apply before returning: a listener may inspect the result or re-enter
/// dispatch immediately. Borrowed mutations cannot be queued by the sink.
// Kept: embedders implement the Page side of Blink's frame and widget outputs.
pub trait IInteractionOutput {
    fn Apply(&self, mutation: OutputMutation<'_>);
}

pub use crate::default_actions_unit::input_type::{
    FormDataAdmission, FormDataConstructionErrorFor, FormSubmissionToken,
    PrepareFormEntryListResult,
};
pub use crate::frame::FormDataCreation;
pub use crate::interaction_contract::{
    FormSubmissionParameters, FormSubmissionScheduling,
    InteractionDOMMutationEmitter, InteractionEffect, InteractionOutput, InteractionOutputEmitter,
    InteractionResult, InteractionStateMutation, PreparedFormSubmission,
};
pub use crate::native_interaction::InteractionError;
pub use crate::scrolling_unit::wheel_dom_acknowledgement::{
    WheelDOMAcknowledgement, WheelDOMAcknowledgements,
};
pub use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
// core/input/event_handler.cc SelectCursor's values (cursor.h, ui/base/cursor).
pub use interaction_event_handling::core::input::event_handler_cursor::{
    ColorScheme, Cursor, CursorBitmap, CursorType, SizeF,
};
pub use interaction_output::{ChromeEffect, MouseOverFacts};
