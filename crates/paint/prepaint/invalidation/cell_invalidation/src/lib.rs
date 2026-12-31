#![allow(non_snake_case)]

//! Detect cell geometry changes and decide which table ancestors repaint.
mod engine;
pub use engine::{CellAncestorUpdate, ICellInvalidationEngine, TableCellPaintInvalidator};
