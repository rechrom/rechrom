#![allow(non_snake_case)]

//! PrePaint property, coordinate, cull, and invalidation lifecycle.
//!
//! Shared property values remain owned by `paint_artifact`; this package owns
//! `PrePaintTreeWalk`, property-tree construction, `CullRectUpdater`, and paint
//! invalidation, and the retained-state equality proofs a clean child needs
//! (`pre_paint_state_compare`). Recording traversal stays in `paint_walk`.

pub use paint_artifact::paint_property_tree;
pub use paint_artifact::property_node_geometry;
pub mod pre_paint_state_compare;

pub mod background_geometry;
pub mod block_paint_invalidator;
pub mod box_paint_invalidator;
pub mod client_rects;
pub mod committed_paint_clients;
pub mod clip_path_clipper;
pub mod compositing_reason_finder;
pub mod contoured_border_geometry;
pub mod cull_rect_updater;
pub mod fragment_data;
pub mod nine_piece_geometry;
pub mod nine_piece_image_grid;
pub mod object_paint_invalidator;
pub mod object_paint_properties;
pub mod paint_invalidator;
// PaintLayer classification of a Layout fragment (core/paint/paint_layer.cc).
pub mod paint_order;
pub mod paint_shader_resolver;
pub mod pre_paint_tree_walk;
pub mod resident_hit_test;
pub mod resident_layer_clipper;
pub mod special_paint;
pub mod table_cell_paint_invalidator;

pub use block_paint_invalidator::BlockPaintInvalidator;
pub use box_paint_invalidator::BoxPaintInvalidator;
pub use compositing_reason_finder::CompositingReasonFinder;
pub use cull_rect_updater::CullRectUpdater;
pub use object_paint_invalidator::ObjectPaintInvalidator;
pub use paint_invalidator::{PaintInvalidator, PaintInvalidatorContext};
pub use pre_paint_tree_walk::{
    CompositedAnimationProperty, CompositedAnimationPropertyBinding,
    DirectCompositedAnimationPropertyUpdate, PaintFragmentSource, PaintTreeNode, PrePaintTreeWalk,
};
pub use table_cell_paint_invalidator::TableCellPaintInvalidator;

/// Trace field names of `PrePaintUpdateStats::clean_rejects`
/// (PrePaint.CleanRejects).
pub const PRE_PAINT_CLEAN_REJECT_FIELDS: [&str; 8] = [
    "forced",
    "own_property",
    "own_layout",
    "walk_state",
    "record_owner",
    "record_geometry",
    "cached_context",
    "subpixel_delta",
];

/// Trace field names of `PrePaintUpdateStats::skip_rejects`
/// (PrePaint.SkipRejects).
pub const PRE_PAINT_SKIP_REJECT_FIELDS: [&str; 8] = [
    "forced",
    "own",
    "descendants",
    "walk_state",
    "record_owner",
    "record_geometry",
    "wheel_inside",
    "no_data",
];

/// Bits of `PrePaintUpdateStats::first_child_context_change_fields`: the
/// child-context field groups whose change made a rebuilt object revisit its
/// children (PrePaint.ChildContextChange). Origin covers the flat origin and
/// paint space; transforms the flat transform list and SVG matrix; scroll
/// the nearest scroll node; properties any current property node or id.
pub const CHILD_CONTEXT_CHANGE_ORIGIN: u8 = 1 << 0;
pub const CHILD_CONTEXT_CHANGE_CLIP: u8 = 1 << 1;
pub const CHILD_CONTEXT_CHANGE_CULL: u8 = 1 << 2;
pub const CHILD_CONTEXT_CHANGE_TRANSFORMS: u8 = 1 << 3;
pub const CHILD_CONTEXT_CHANGE_SCROLL: u8 = 1 << 4;
pub const CHILD_CONTEXT_CHANGE_PROPERTIES: u8 = 1 << 5;
/// Another digest input (effect taint, canvas, flattening, subpixel delta,
/// infinite cull, flex/grid items).
pub const CHILD_CONTEXT_CHANGE_OTHER: u8 = 1 << 6;
/// The object kept no previous child context to compare with.
pub const CHILD_CONTEXT_CHANGE_UNKNOWN: u8 = 1 << 7;
/// Trace field names of the CHILD_CONTEXT_CHANGE_* bits, in bit order.
pub const CHILD_CONTEXT_CHANGE_FIELDS: [&str; 8] = [
    "origin",
    "clip",
    "cull",
    "transforms",
    "scroll",
    "properties",
    "other",
    "unknown",
];

#[derive(Clone, Copy, Debug, Default)]
pub struct PrePaintUpdateStats {
    /// Objects PaintPropertyTreeBuilder built (visited) this pass.
    pub computed_nodes: usize,
    /// Subtrees the walk returned from before building a context for their
    /// root (pre_paint_tree_walk.cc:1477-1482).
    pub skipped_subtrees: usize,
    pub invalidation_nodes: usize,
    /// Visited objects that needed no property update: the walk advanced
    /// their children's context from their FragmentData without a build
    /// (paint_property_tree_builder.cc, !NeedsPaintPropertyUpdate).
    pub clean_visits: usize,
    /// Deferred transform updates applied in place before the walk
    /// (PaintPropertyTreeBuilder::DirectlyUpdateTransformMatrix).
    pub direct_transform_updates: usize,
    /// A post-walk pass (logical out-of-flow effect fix-ups, inline outline
    /// groups) or a direct transform update rewrote FragmentData outside the
    /// walk.
    pub post_walk: bool,
    /// The walk's source is a replacement LayoutResult of the committed
    /// Paint publication state.
    pub source_result_replaced: bool,
    /// Objects whose cull-rect change forced a layer repaint this pass.
    pub cull_change_repaints: usize,
    /// Visited objects the builder's context-only path refused, by the first
    /// failing condition group (PRE_PAINT_CLEAN_REJECT_FIELDS).
    pub clean_rejects: [u32; 8],
    /// Children the walk could not return from before building their
    /// context, by the first failing condition group
    /// (PRE_PAINT_SKIP_REJECT_FIELDS).
    pub skip_rejects: [u32; 8],
    /// Rebuilt objects whose children's context digest differs from their
    /// last build's (the children are revisited rather than skipped).
    pub child_context_changes: u32,
    /// The DOM node id (ViewNodeId) of the first such object this pass.
    pub first_child_context_change_node: u64,
    /// Its changed field groups (CHILD_CONTEXT_CHANGE_* bits).
    pub first_child_context_change_fields: u8,
    /// Walk self time by section, excluding child recursion. Recorded only
    /// while tracing is enabled.
    pub profile_admission_ns: u64,
    pub profile_build_ns: u64,
    pub profile_invalidation_ns: u64,
    pub profile_children_setup_ns: u64,
    pub profile_child_loop_ns: u64,
    pub profile_tail_ns: u64,
    /// S7.0 evidence (S7 design F2, section 4 counter 1), recorded only
    /// while RECHROM_TRACE_S7_EVIDENCE is set: built occurrences whose flat
    /// replay space differs from their chunk's local property space (flat
    /// paint offset delta != 0, or not a translation), by cause
    /// (PRE_PAINT_S7_FLAT_DELTA_FIELDS).
    pub s7_flat_delta: [u32; 3],
}

/// Trace field names of `PrePaintUpdateStats::s7_flat_delta`
/// (PrePaint.S7FlatDelta): an ElementCanvasTransform, which the flat list
/// omits; a projection FlatToWorldSpaceOffset could not express as a
/// translation (None, read as 0); any other non-zero delta.
pub const PRE_PAINT_S7_FLAT_DELTA_FIELDS: [&str; 3] =
    ["canvas_transform", "none_projection", "other"];
