//! Layout invalidation: stable reason symbols, the marking state stored on
//! each LayoutObject, the ancestor/descendant propagation walks behind its
//! dirty-bit setters, and the `layout_invalidation.` trace phases.
//!
//! Formerly the `layout_invalidation` crate. In Blink these are LayoutObject
//! methods (core/layout/layout_object.cc SetNeedsLayout,
//! MarkContainerChainForLayout), so the walks work on the concrete
//! LayoutObject; the module keeps the trace names and out-of-line profiler
//! symbols of the former package.

// Translated Chromium identifiers keep their C++ spelling.
#![allow(non_snake_case)]

pub mod content_change_type;
pub mod layout_invalidation_reason;
// Definitions of the `layout_invalidation_reason.h` extern arrays
// (layout_invalidation_reason.cc), beside the declarations.
mod layout_invalidation_reason_symbols;
pub mod layout_invalidation_state;
pub mod propagation;
pub mod trace;

pub use content_change_type::ContentChangeType;
pub use layout_invalidation_state::{LayoutInvalidationState, MarkingBehavior};
pub use propagation::{
    propagate_container_chain_for_layout, propagate_inside_multicol,
    propagate_intrinsic_widths_dirty, propagate_layout_paint_invalidation,
    propagate_may_contain_anchor, propagate_needs_collect_inlines, propagate_paint_invalidation,
    propagate_spanner_or_oof_parent_change, propagate_subtree_change_listener,
};
pub use trace::{span as trace_span, TracePhase};
