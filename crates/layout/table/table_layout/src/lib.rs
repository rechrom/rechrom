//! Size a table and produce fragments using the selected row and section algorithms.
//!
//! ```
//! use table_layout::{Register, TableLayoutEngine, TableRowEngine, TableSectionEngine};
//! let mut registry = layout_base::layout_registry::LayoutRegistry::default();
//! let table = TableLayoutEngine::new(Box::new(TableRowEngine), Box::new(TableSectionEngine));
//! Register(&mut registry, std::sync::Arc::new(table));
//! assert!(registry.objects.table.is_some() && registry.algorithms.table.is_some());
//! ```
mod algorithm;
mod borders;
mod caption;
mod cell;
mod children;
mod column;
mod columns;
mod constants;
mod constraints;
mod data;
mod distribution;
#[cfg(test)]
mod distribution_tests;
mod engine;
mod focus;
mod fragments;
mod insert;
mod measurement;
mod node;
#[cfg(test)]
mod object_tests;
mod objects;
mod row;
mod section;
mod sizing;
mod table;
#[cfg(test)]
mod test_thread;
mod token;
mod types;

pub use engine::{Register, TableLayoutEngine};
pub use table_row::TableRowEngine;
pub use table_section::TableSectionEngine;
