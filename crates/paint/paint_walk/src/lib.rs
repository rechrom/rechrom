#![allow(non_snake_case)]

//! Paint-order and phase traversal over Layout's PaintLayer tree and the
//! resident fragment cursor.
//!
//! This package classifies recording traversal and paint phases
//! (PaintLayerPainter, PaintLayerPaintOrderIterator) and dispatches each
//! painted object by type. It reaches the painters only through the
//! `PainterRegistry` bound to the recording's PaintContext; it does not
//! build property nodes, record paint operations itself, group chunks, or
//! commit an artifact.

mod paint_layer_paint_order_iterator;
pub mod paint_layer_painter;
pub mod phase;

// The painter-infrastructure and platform paint modules the walk names
// through the crate root.
use paint_artifact::ignore_paint_timing_scope;
use paint_painter_base::{paint_context, paint_info};
use prepaint::pre_paint_tree_walk;

pub use paint_artifact::{display_item_id, geometry_mapper, PaintRect};
pub use paint_artifact::{PaintPhase, PaintWalkMetrics};
