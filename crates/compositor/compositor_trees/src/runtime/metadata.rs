//! The cc producer facets of viz::CompositorFrameMetadata. The metadata
//! values are components/viz/common (`viz_common::compositor_frame_metadata`);
//! all source decisions remain in LayerTreeHostImpl; setters write exactly
//! one field.
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::Vector2dF;
use compositor_input::offset_tag::OffsetTag;
use crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage;
use crate::cc::trees::layer_tree_host_impl::services::HostContentFrameIntervalType;
use crate::cc::trees::layer_tree_impl::services::Color4f;
use crate::cc::trees::layer_tree_impl::services::OverlayTransform;
use crate::cc::trees::layer_tree_impl::services::UnguessableToken;
use compositor_scheduler::TimeDelta;
use compositor_scheduler::TimeTicks;
pub use viz_common::compositor_frame_metadata::{
    CompositorFrameMetadata, ContentFrameIntervalInfo, DelegatedInkMetadata, FrameDeadline,
    FrameIntervalInputs, FrameMetadataValueTypes, MetadataValues, OffsetTagConstraints,
    OffsetTagDefinition, OffsetTagValue, SharedTransitionElement, TransitionDirective,
    TransitionDirectiveType, TreesInVizTiming,
};
// The viz values a main Layer carries into the commit.
pub use viz_common::surfaces::{
    FrameToken, RegionCaptureBounds, RegionCaptureCropId, TrackedElementFeature,
    TrackedElementRect, TrackedElementRects,
};

/// Native zero-invalid token generator, incremented by the host's external
/// value service; no scheduling or submission policy is implemented here.
#[derive(Default)]
pub struct FrameTokenGenerator {
    frame_token: u32,
}
impl FrameTokenGenerator {
    pub fn Next(&mut self) -> u32 {
        assert!(
            self.frame_token < u32::MAX,
            "native FrameTokenGenerator overflow CHECK"
        );
        self.frame_token += 1;
        self.frame_token
    }
    pub fn current(&self) -> u32 {
        self.frame_token
    }
}


// Source dependency: ui/gfx/selection_bound.h:24-80; selection_bound.cc:15-57.
#[derive(Clone, Debug, Default)]
pub struct SelectionBound {
    pub kind: crate::cc::trees::layer_tree_impl::services::SelectionBoundType,
    pub edge_start: PointF,
    pub edge_end: PointF,
    pub visible_edge_start: PointF,
    pub visible_edge_end: PointF,
    pub edge_start_rounded: layerize_commit::geometry::Point,
    pub edge_end_rounded: layerize_commit::geometry::Point,
    pub visible: bool,
}
impl PartialEq for SelectionBound {
    fn eq(&self, rhs: &Self) -> bool {
        self.kind == rhs.kind
            && self.visible == rhs.visible
            && self.edge_start == rhs.edge_start
            && self.edge_end == rhs.edge_end
            && self.visible_edge_start == rhs.visible_edge_start
            && self.visible_edge_end == rhs.visible_edge_end
    }
}
// Source: cc/input/layer_selection_bound.h (viz::SelectionBound accessors).
impl SelectionBound {
    pub fn r#type(&self) -> crate::cc::trees::layer_tree_impl::services::SelectionBoundType {
        self.kind
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn edge_start(&self) -> PointF {
        self.edge_start
    }
    pub fn edge_end(&self) -> PointF {
        self.edge_end
    }
    pub fn SetEdgeStart(&mut self, point: PointF) {
        self.edge_start = point;
        self.edge_start_rounded = layerize_commit::geometry::Point::new(
            point.x().round() as i32,
            point.y().round() as i32,
        );
    }
    pub fn SetEdgeEnd(&mut self, point: PointF) {
        self.edge_end = point;
        self.edge_end_rounded = layerize_commit::geometry::Point::new(
            point.x().round() as i32,
            point.y().round() as i32,
        );
    }
    pub fn SetVisibleEdgeStart(&mut self, point: PointF) {
        self.visible_edge_start = point;
    }
    pub fn SetVisibleEdgeEnd(&mut self, point: PointF) {
        self.visible_edge_end = point;
    }
    pub fn set_type(&mut self, value: crate::cc::trees::layer_tree_impl::services::SelectionBoundType) {
        self.kind = value;
    }
    pub fn SetEdge(&mut self, start: PointF, end: PointF) {
        self.SetEdgeStart(start);
        self.SetEdgeEnd(end);
    }
    pub fn SetVisibleEdge(&mut self, start: PointF, end: PointF) {
        self.SetVisibleEdgeStart(start);
        self.SetVisibleEdgeEnd(end);
    }
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
}
// gfx::PresentationFeedback, gfx::SwapTimings and viz::FrameTimingDetails are
// components/viz/common values (viz_common::frame_timing_details).
pub use viz_common::frame_timing_details::{FrameTimingDetails, PresentationFeedback, SwapTimings};


