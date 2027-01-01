//! Structural deletion in an existing composite edit and undo group.
#![allow(non_snake_case)]

mod boundaries;
mod delete;

pub use interaction_editing_core::core::editing::commands::selection_deletion::{
    ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionOptions,
    SelectionDeletionResult,
};

pub struct SelectionDeletionEngine;
