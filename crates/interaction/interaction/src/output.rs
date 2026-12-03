//! Page topic: what leaves the Interaction doors. Every synchronous output
//! goes through the frame's `InteractionOutputEmitter` as an
//! [`InteractionOutput`] (a `DOMMutation`, an `InteractionStateMutation` or an
//! [`InteractionEffect`]); `Apply` returns the input's [`InteractionResult`]
//! or an [`InteractionError`]. Also the selected cursor, the ChromeClient
//! outputs (crate `interaction_output`), the wheel DOM acknowledgements the
//! compositor's input handler waits for, and the form-submission values a
//! `PrepareFormSubmission` / `SubmitForm` effect carries.
//!
//! Each item is listed by name; this topic never re-exports a whole crate.

pub use crate::default_actions_unit::input_type::{
    FormDataAdmission, FormDataConstructionErrorFor, FormSubmissionToken,
    PrepareFormEntryListResult,
};
pub use crate::frame::FormDataCreation;
pub use crate::interaction_contract::{
    FormNavigationPreparation, FormSubmissionParameters, FormSubmissionScheduling,
    InteractionDOMMutationEmitter, InteractionEffect, InteractionOutput, InteractionOutputEmitter,
    InteractionResult, InteractionStateMutation, PreparedFormSubmission,
};
pub use crate::native_interaction::InteractionError;
pub use crate::scrolling_unit::blocking_wheel_event_regions::BlockingWheelEventRegions;
pub use crate::scrolling_unit::wheel_dom_acknowledgement::{
    WheelDOMAcknowledgement, WheelDOMAcknowledgements,
};
pub use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
// core/input/event_handler.cc SelectCursor's values (cursor.h, ui/base/cursor).
pub use interaction_event_handling::core::input::event_handler_cursor::{
    ColorScheme, Cursor, CursorBitmap, CursorType, SizeF,
};
pub use interaction_output::{ChromeEffect, MouseOverFacts};
