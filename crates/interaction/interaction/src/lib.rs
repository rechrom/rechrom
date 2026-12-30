//! Page-facing facade for the staged Chromium interaction translation.
//!
//! The engine owns the frame controllers. Page supplies services, chooses
//! rendering opportunities and receives synchronous outputs.
//!
//! Doors (AGENTS.md 1.4 `interaction`): the frame's [`Interaction`] takes
//! every outside input through `Apply(InteractionMutation, TurnScope)`, every
//! construction-time service through `Bind(InteractionBinding)`, and answers
//! reads through `Query()`; [`InteractionEngine`] owns the Page's frames and
//! applies one turn of a frame (`Apply`, with the script runtime the
//! `TurnScope` lends) and emits every frame's outputs through the Page's one
//! sink. `ApplyInTurn` preserves the outer turn's form submission barrier.
//! Outside code names only these owners and the topics below.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

/// Blink core/input, core/frame and core/events input conversion
/// (crate `interaction_event_handling`).
pub(crate) use interaction_event_handling::core;
pub(crate) mod default_actions_unit;
pub(crate) mod editing_unit;
pub(crate) mod engine;
pub(crate) mod event_dispatch_unit;
pub(crate) mod event_handling_unit;
pub(crate) mod focus_unit;
pub(crate) mod frame;
pub(crate) mod frame_attachment;
pub(crate) mod frame_host;
pub(crate) mod frame_tasks;
pub(crate) mod hit_testing_unit;
pub(crate) mod interaction_contract;
pub(crate) mod native_interaction;
pub(crate) mod page_interaction;
pub(crate) mod scrolling_unit;

// Page topics: the doors' values (`mutation`, `queries`, `output`), the host
// input values (`input_events`) and the embedder services the Page
// implements (`embedder`).
pub mod embedder;
pub mod input_events;
pub mod mutation;
pub mod output;
pub mod queries;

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

/// The Page's interaction entity and the frame owner it holds.
pub use engine::InteractionEngine;
pub use frame::Interaction;

// Crate-internal names the units reach through the crate root.
pub(crate) use engine::InteractionFrameId;
pub(crate) use interaction_contract::{
    InteractionDocument, InteractionEffect, InteractionOutput, InteractionResult,
    InteractionState,
};
pub(crate) use event_handling_unit::{frame_aligned_input_queue, host_event_clock, input_event};
pub(crate) use editing_unit::editing_owners;
pub(crate) use default_actions_unit::input_type;
pub(crate) use event_dispatch_unit::{dispatcher as event_dispatcher, event};

pub(crate) mod ownership {
    pub(crate) use crate::interaction_contract::{
        HasAttribute, InteractionDOMMutationEmitter, InteractionDocument,
        ReadNode,
    };
}
/// The ScrollingUnit's crate (`interaction_scrolling`), under its unit name.
pub(crate) use interaction_scrolling as scroll;

/// Canonical selected cursor values; native cursor construction belongs to the host.
pub(crate) mod cursor {
    pub(crate) use crate::core::input::event_handler_cursor::Cursor;
}
