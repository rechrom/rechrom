#![feature(allocator_api, btreemap_alloc)]
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

//! Blink platform/graphics/paint: the recorded PaintArtifact and everything
//! that records, groups and caches it.
//!
//! Source: third_party/blink/renderer/platform/graphics/paint (and the
//! platform/geometry values it names). This package owns paint phase
//! identifiers, coordinate values, display-item identity and the recorded
//! paint op, paint property trees and GeometryMapper, CullRect, paths and
//! filters (the former `paint_model`); DisplayItem grouping into PaintChunks
//! (`PaintChunker`, the former `paint_chunk`); PaintController, the display
//! item list, the subsequence cache, the recorder scopes and the
//! `GraphicsContext` they operate on, and the `PaintRecording` artifact (the
//! platform half of the former `paint_record`); and the reuse counters (the
//! former `paint_reuse`).
//!
//! It names no Layout crate: only the value roots `foundation` and
//! `paint_input_types`. The painted object reaches the recorders as a
//! [`DisplayItemClient`]; core/paint (`prepaint`, `paint_painter_base`,
//! the painters and `paint_walk`) walks Layout and records through it.
//! cc/paint and compositor packages name it as a value root.

// --- Values (former paint_model). ---
pub mod boundary;
pub mod contoured_border_geometry;
pub mod cull;
pub mod cull_rect;
pub mod dark_mode_filter;
pub mod display_item;
pub mod display_item_id;
pub mod geometry;
pub mod geometry_mapper;
pub mod paint_clip_path;
pub mod paint_flags;
pub mod paint_op;
pub mod paint_phase;
pub mod paint_property_tree;
pub mod paint_result;
pub mod property_cell;
pub mod property_filter_operations;
pub mod property_node_geometry;
pub mod stroke_data;
pub mod styled_stroke_data;
pub mod svg_filter_geometry;
pub mod svg_image_geometry;
pub mod viewport;
pub mod wavy_geometry;

pub use boundary::{DisplayMaskLayer, ResolveDocumentImageContainerKey};
pub use cull_rect::CullRect;
pub use geometry::PaintRect;
pub use paint_flags::PaintFlags;
pub use paint_phase::PaintPhase;
pub use paint_result::{kMaxPaintResult, PaintResult};
pub use viewport::{
    PaintCompositorViewport, PaintCompositorViewportMode, PaintVisualViewportState,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintWalkMetrics {
    pub layer_visits: usize,
    pub phase_visits: usize,
    pub skipped_hidden: usize,
    pub skipped_phase: usize,
    /// Painted layers that created a subsequence scope.
    pub subsequence_layers: usize,
    /// Of those, layers whose PaintLayer still needed repaint (no reuse attempt).
    pub subsequence_needs_repaint: usize,
}

pub mod cc {
    pub mod paint {
        pub mod blend_mode;
        pub mod clear_for_opaque_raster;
        pub mod color;
        pub mod color_filter;
        pub mod discardable_image_map;
        pub mod draw_looper;
        pub mod filter_operation;
        pub mod filter_operations;
        pub mod paint_flags;
        pub mod paint_op;
        pub mod paint_op_buffer;
        pub mod paint_op_buffer_iterator;
        pub mod path_effect;
        pub mod render_surface_filters;
        pub mod sampling_options;
        pub mod solid_color_analyzer;
        pub mod tile_mode;
    }
}

pub mod geometry_mapper_source;
pub mod source_enum_set;
pub mod source_geometry;
pub mod source_input_geometry;
/// gfx::Transform property-tree facets, owned by the `gfx` value root.
pub use gfx::transform as source_transform;

pub mod contoured_rect;

pub mod paint_timing;

// --- DisplayItem grouping (former paint_chunk). ---
pub mod display_item_client;
pub mod hit_test_data;
pub mod layer_selection_data;
pub mod paint_chunk;
pub mod paint_chunker;
pub mod painted_selection_bound;
pub mod region_capture_data;
pub mod tracked_element_data;

pub use display_item_client::{
    DisplayItemClient, DisplayItemClientInfo, ForcesNewChunk, MeasureChunks, PaintChunkMetrics,
};
pub use hit_test_data::{NullableHitTestDataToString, PaintHitTestData};
pub use layer_selection_data::PaintLayerSelectionData;
pub use paint_chunk::{
    PaintChunk, PaintChunkBackgroundColorInfo, PaintChunkCompositorData, PaintChunks,
    PaintHitTestOpaqueness, K_MIN_BACKGROUND_COLOR_COVERAGE_RATIO,
};
pub use paint_chunker::PaintChunker;
pub use painted_selection_bound::{PaintSelectionBound, PaintSelectionBoundType};
pub use region_capture_data::{PaintRegionCaptureData, RegionCaptureDataToString};
pub use tracked_element_data::{
    PaintFrameToken, PaintTrackedElementRect, PaintTrackedElementRects,
    PaintTrackedElementRelativeRect, PaintTrackedElementSubRect, PaintTrackedElementSubRectType,
    TrackedElementRectsToString,
};

// --- Recording: PaintController, DisplayItemList, recorders (the platform
// half of the former paint_record). ---
pub mod artifact;
pub mod artifact_access;
pub mod blocking_wheel_event_regions;
pub mod display_item_cache_skipper;
pub mod display_item_list;
pub mod drawing_display_item;
pub mod drawing_recorder;
pub mod foreign_layer_display_item;
pub mod graphics_context;
pub mod ignore_paint_timing_scope;
pub mod paint_controller;
pub mod paint_under_invalidation_checker;
pub mod recorded_display_item;
pub mod scoped_effectively_invisible;
pub mod scoped_paint_chunk_properties;
pub mod scrollbar_display_item;
pub mod subsequence_recorder;

pub use artifact::{
    ImageDependencyIndex, ImagePaintDependency, PaintRecording, ResourceMutation,
    ResourceMutationResult,
};
pub use artifact_access::{
    artifact_access, artifact_writer, ArtifactAccess, ArtifactAccessScope, ArtifactData,
    ArtifactWriter, ArtifactWriterScope,
};
pub use display_item::{DecorationPaintPass, DisplayItem, DisplayItemBuffer};
pub use display_item_cache_skipper::DisplayItemCacheSkipper;
pub use display_item_list::{DisplayItemList, DisplayItemListJsonOption};
pub use drawing_recorder::DrawingRecorder;
pub use foreign_layer_display_item::{
    ForeignLayer, ForeignLayerDisplayItemData, ForeignLayerSize, NewForeignLayerDisplayItem,
    RecordForeignLayer,
};
pub use foundation::graphics_types::graphics::paint::display_item_client_types::RasterEffectOutset;
pub use graphics_context::{GraphicsContext, GraphicsContextOwner};
pub use paint_controller::{PaintController, PaintControllerPersistentData, SubsequencesData};
pub use paint_op::PaintOpType;
pub use paint_op::PaintOpType as DisplayItemType;
pub use paint_under_invalidation_checker::{PaintUnderInvalidationChecker, SubsequenceMarkers};
pub use recorded_display_item::{
    CaretGeometry, RecordSource, RecordedDisplayItem, RecordedDisplayItemKind,
};
pub use scoped_effectively_invisible::ScopedEffectivelyInvisible;
pub use scoped_paint_chunk_properties::ScopedPaintChunkProperties;
pub use scrollbar_display_item::{
    ScrollbarArrowButtonPaint, ScrollbarArrowGlyphPaint, ScrollbarDisplayItemData,
};
pub use subsequence_recorder::SubsequenceRecorder;

// --- Reuse counters (former paint_reuse). ---
pub mod paint_reuse_metrics;

pub use paint_reuse_metrics::PaintReuseMetrics;

// --- S7.0 local-space evidence counters (runtime switch, off by default). ---
pub mod s7_evidence;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintRecordMetrics {
    pub paint_ops: usize,
    pub display_items: usize,
}
