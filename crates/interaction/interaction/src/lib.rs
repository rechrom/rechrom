//! Page-facing facade for the staged Chromium interaction translation.
//!
//! Page retains the existing source state owners and binds translated native
//! EventHandler/managers for each synchronous raw-input transaction.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

/// Blink core/input, core/frame and core/events input conversion
/// (crate `interaction_event_handling`).
pub use interaction_event_handling::core;
pub mod default_actions_unit;
pub mod editing_unit;
pub mod engine;
pub mod event_dispatch_unit;
pub mod event_handling_unit;
pub mod focus_unit;
pub mod frame;
pub mod hit_testing_unit;
pub mod interaction_contract;
pub mod native_interaction;
pub mod page_interaction;
pub mod scrolling_unit;

// WebAPI topics: the Blink core classes the bindings call, each listed by
// item (AGENTS.md 1.4 `javascript / webapi`). WebAPI names only these.
pub mod abort;
pub mod clipboard;
pub mod close_watcher;
pub mod editor;
pub mod events;
pub mod fileapi;
pub mod forms;
pub mod navigation;
pub mod performance;
pub mod pointer;
pub mod script;

pub use engine::{
    DispatchHost, InteractionEngine, InteractionFrameId, InteractionMutation, NoScriptDispatchHost,
    TurnScope,
};

pub use event_dispatch_unit::dom_event::{DomEventListenerQuery, DomEventPaths, DomEventTargets};
pub use frame::{
    DOMSelectionSnapshot, DocumentEditorCommandOperation, DocumentEditorCommandResult,
    FormDataCreation, PointerCaptureError, TextControlSelectionSnapshot,
};
pub use interaction_contract::{
    FormNavigationPreparation, FormSubmissionParameters, FormSubmissionScheduling,
    InteractionDOMMutationEmitter, InteractionDocument, InteractionEffect, InteractionOutput,
    InteractionOutputEmitter, InteractionResult, InteractionState, InteractionStateMutation,
    PreparedFormSubmission,
};
pub use native_interaction::{
    Interaction as NativeInteraction, InteractionAssembly, InteractionDOMAssembly,
    InteractionDOMDispatch, InteractionDOMEvents, InteractionError, InteractionFocusInput,
    InteractionFormSubmission, InteractionHost, InteractionInputCompletion, InteractionInputMethod,
    InteractionInputResult, InteractionPort, InteractionStateOwner, InteractionWheelInput,
};
pub use page_interaction::Interaction;
pub use scrolling_unit::blocking_wheel_event_regions::BlockingWheelEventRegions;
pub use scrolling_unit::wheel_dom_acknowledgement::{
    WheelDOMAcknowledgement, WheelDOMAcknowledgements,
};
pub use event_handling_unit::{
    frame_aligned_input_queue, generated_fling_input, host_event_clock, input_event,
};
pub(crate) use editing_unit::editing_owners;
pub use default_actions_unit::input_type;
pub use event_dispatch_unit::{dispatcher as event_dispatcher, event};
/// The translated EventPath (crate `interaction_event_dispatch`).
pub use interaction_event_dispatch::core::dom::events::event_path;

pub mod ownership {
    pub use crate::interaction_contract::{
        Attribute, HasAttribute, InteractionDOMMutationEmitter, InteractionDocument, IsElement,
        ReadNode,
    };
}
// I1-A: still used by the Page (WebAPI names the topic modules above).
pub use interaction_default as default;
pub use interaction_editing as editing;
pub use interaction_event_dispatch as dispatch;
pub use interaction_focus as focus;
pub use interaction_hit_testing as hit_test;
pub use interaction_input as input;
pub use interaction_scrolling as scroll;
pub use interaction_output as output;
/// The DefaultActionsUnit's popup lifecycle (popover, dialog, CloseWatcher,
/// details toggle task, user activation; D2 (f)): its posted task values,
/// error and the Page's task / geometry services.
pub use interaction_default::default_actions_unit::popup_lifecycle;

/// Canonical selected cursor values; native cursor construction belongs to the host.
pub mod cursor {
    pub use crate::core::input::event_handler_cursor::{Cursor, CursorBitmap, CursorType};
}
pub use cursor::{Cursor, CursorType};

pub use crate::event_handling_unit::keyboard_event_manager::{
    PageKeyboardKeycodeConverter, PageKeyboardScrollNodesForPage,
};
