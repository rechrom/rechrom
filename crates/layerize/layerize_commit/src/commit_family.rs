//! The commit family: the one concrete cc type set the commit vocabulary
//! (CommitState, ThreadUnsafeCommitState) is instantiated over.
//!
//! Chromium has one cc::Layer / CommitState / Proxy message definition,
//! named by both threads (cc/trees/commit_state.h:62-214, cc/trees/proxy_main.h:38-270,
//! cc/trees/proxy_impl.h:56-296), over concrete value types (gfx::Transform,
//! cc::FilterOperations, viz::SurfaceRange, ...). This type is that set. The
//! main half (LayerizeEngine, ProxyMain, cc main layers, the Proxy messages)
//! names only the concrete `MainFamily`. The impl family (the compositor's
//! LayerImpl family) names it as its `Main`; the bounds of that associated
//! type are the single place that equates the main values with the impl
//! family's, so the impl reads a moved `CommitState<MainFamily>` while the
//! main half names no impl type.
//!
//! Kept: impl family (compositor plan). The commit-family traits stay
//! because the compositor's impl family implements `CommitTypes` too and
//! names `CommitState<B>` over its `Main`; this family is concrete over the
//! one Skia value backend, `SkRegion`.
use super::{
    animation_host::AnimationHostOwner,
    commit_state::{CommitStateTypes, CommitTypes},
    paint::{CpuFilterQuality, DrawImage, DynamicRangeLimit, NodeId},
    presentation_time_callback::{PresentationCallback, SuccessfulPresentationCallback},
    push_properties::PushPropertiesTypes,
    skia_region::SkRegion,
    surface_range::SurfaceRangeTypes,
    swap_promise::SwapPromise,
    transform::Transform,
    ui_resource::{UIBitmap, UIResourceRequest},
    view_transition_request::ViewTransitionRequest,
    viz_metadata::{RegionCaptureBounds, TrackedElementRects},
};
use crate::cc::layers::layer::{LayerBorrow, LayerRef};
use compositor_values::surface_id::{LocalSurfaceId, SurfaceId, SurfaceRange};
use paint_artifact::cc::paint::filter_operations::FilterOperations;

/// The concrete commit family over the one Skia value backend, `SkRegion`.
pub struct CommitFamily;

/// The production family over the CPU Skia region backend: the only family
/// the main half names.
pub type MainFamily = CommitFamily;

impl CommitTypes for CommitFamily {
    type Transform = Transform<SkRegion>;
    type RegionBackend = SkRegion;
    type UIResourceBitmap = UIBitmap;
    type Filters = FilterOperations;
    type Path = <SkRegion as cc_paint::skia_backend::RecordSkiaBackend>::Path;
    type CopyOutputRequest = viz_common::copy_output_request::CopyOutputRequest;
    type DisplayColorSpaces = compositor_values::display_color_spaces::RasterDisplayColorSpaces;
    type LocalSurfaceId = LocalSurfaceId;
    type SurfaceRange = SurfaceRange;
    type SwapPromise = SwapPromise;
    type CompositorFrameMetadata = viz_common::compositor_frame_metadata::CompositorFrameMetadata<
        viz_common::SoftwareMetadataValues,
    >;
    type UIResourceRequest = UIResourceRequest;
    type PresentationCallback = PresentationCallback;
    type SuccessfulPresentationCallback = SuccessfulPresentationCallback;
    type EventMetrics = compositor_values::event_metrics::EventMetrics;
    type DelegatedInkMetadata = viz_common::compositor_frame_metadata::DelegatedInkMetadata;
    type ViewTransitionRequest = ViewTransitionRequest;
}

impl PushPropertiesTypes for CommitFamily {
    type NodeId = NodeId;
    type RegionCaptureBounds = RegionCaptureBounds;
    type TrackedElementRects = TrackedElementRects;
    type FilterQuality = CpuFilterQuality;
    type DynamicRangeLimit = DynamicRangeLimit;
}

impl CommitStateTypes for CommitFamily {
    type BeginMainFrameMetrics = compositor_values::begin_main_frame_metrics::BeginMainFrameMetrics;
    type DrawImage = DrawImage;
    // The main cc::Layer handles (cc/trees/commit_state.h:206-208
    // scoped_refptr<Layer> root_layer / raw_ptr<Layer> layer_id_map).
    type MainRootLayer = LayerRef;
    type MainLayerRef = LayerBorrow;
    // The main AnimationHost itself (commit_state.h:205 raw_ptr<MutatorHost>);
    // its MutatorEvents are LayerTreeHostImpl::TakeMutatorEvents' value.
    type MutatorHostHandle = AnimationHostOwner;
}

impl SurfaceRangeTypes for CommitFamily {
    fn DefaultSurfaceRange() -> SurfaceRange {
        Default::default()
    }
    fn SurfaceRangesEqual(a: &SurfaceRange, b: &SurfaceRange) -> bool {
        a == b
    }
    // Source: components/viz/common/surfaces/surface_range.cc:54-75 IsValid.
    fn SurfaceRangeIsValid(range: &SurfaceRange) -> bool {
        let valid = |id: &SurfaceId| {
            id.frame_sink_id.client_id != 0
                && id.frame_sink_id.sink_id != 0
                && id.local_surface_id.parent_sequence_number != 0
                && id.local_surface_id.child_sequence_number != 0
                && id.local_surface_id.embed_token != [0, 0]
        };
        valid(&range.end) && range.start.as_ref().is_none_or(valid)
    }
}
