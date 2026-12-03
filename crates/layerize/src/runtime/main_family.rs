//! The main-half type traits of the cc layer and Blink compositing
//! translations, implemented for the one concrete commit family
//! (`MainFamily`, over the `SkRegion` Skia value backend). Moved from
//! compositor/src/runtime/{picture_types,owner_types}.rs.
//!
//! These impls exist only while the translations they serve are still
//! generic over their type-trait families; each impl goes away with its
//! trait.
use super::paint;
use crate::{
    adapter::{
        main_layer::MainLayerTypes,
        paint_artifact_compositor::{PaintArtifactCompositorTypes, SynthesizedClipTypes},
        paint_chunks_to_cc_layer::PaintChunksTypes,
        painted_scrollbar_layer::PaintedScrollbarLayerTypes,
        pending_layer::PendingLayerTypes,
        picture_layer::PictureLayerTypes,
        property_tree_manager::PropertyTreeManagerTypes,
        scrollbar_layer_base::{ScrollbarConstructor, ScrollbarLayerTypes},
        solid_color_layer::SolidColorLayerTypes,
        solid_color_scrollbar_layer::SolidColorScrollbarLayerTypes,
    },
    commit::{
        commit_family::MainFamily,
        geometry::{RRectF, Rect, Size},
        input_types::ElementId,
        main_callbacks,
        paint::NodeId,
        skia_region::SkRegion,
        transform::Transform,
        viz_metadata as metadata,
    },
};
impl PaintArtifactCompositorTypes for MainFamily {
    type CanvasSnapshotCallback = std::sync::Arc<dyn paint::CpuCanvasSnapshot>;
    type CompositingReasons = paint::CpuCompositingReasons;
    type LayersAsJson = paint::CpuLayersAsJson;
    type CrashKeyScope = paint::PaintTraceScope;
    type UpdateTraceScope = paint::PaintTraceScope;
}
impl PaintChunksTypes for MainFamily {
    type ChunkMapper = paint::CpuGeometryMapper;
    type RoundedRect = RRectF;
    type PaintPath = std::sync::Arc<::paint::artifact::paint_clip_path::PaintClipPath>;
    type ScrollNode = paint::ScrollNode;
    type PaintFlags = paint::CpuPaintFlags<SkRegion>;
    type PaintFilter = paint::CpuPaintFilter;
    type FilterOperations = ::paint::artifact::cc::paint::filter_operations::FilterOperations;
    type HitTestData = ::paint::artifact::PaintHitTestData;
    type RegionCaptureData = Vec<([u64; 2], ::paint::artifact::PaintRect)>;
    type TrackedData = Vec<::paint::artifact::PaintTrackedElementRect>;
    type SelectionData = ::paint::artifact::PaintLayerSelectionData;
    type CaptureId = metadata::RegionCaptureCropId;
    type TrackingFeature = metadata::TrackedElementFeature;
    type TrackedId = [u64; 2];
    type FrameToken = Option<metadata::FrameToken>;
    type PaintRecorder = paint::CpuConversionRecorder;
    type UnderInvalidationPicture = paint::CpuPaintRecord<SkRegion>;
}
impl SynthesizedClipTypes for MainFamily {
    type SkRoundedRect = crate::commit::skia_region::SkRoundedRect;
}
impl PropertyTreeManagerTypes for MainFamily {
    // TransformPaintPropertyNode::Root() and its clip, effect and scroll
    // equivalents return the sequence's static sentinel by reference
    // (transform_paint_property_node.cc:117-122); retain only that node.
    fn RootTransformNode() -> paint::TransformNode {
        ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
            paint::TransformNode::from_arc(root.transform.clone())
        })
    }
    fn RootClipNode() -> paint::ClipNode {
        ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
            paint::ClipNode::from_arc(root.clip.clone())
        })
    }
    fn RootEffectNode() -> paint::EffectNode {
        ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
            paint::EffectNode::from_arc(root.effect.clone())
        })
    }
    fn RootScrollNode() -> paint::ScrollNode {
        ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
            paint::ScrollNode::from_arc(paint_artifact::property_cell::with_access(|a| {
                root.transform
                    .ScrollNode(a)
                    .expect("native ScrollRoot")
                    .clone()
            }))
        })
    }
    fn ScrollNodeForTransform(
        t: &paint::TransformNode,
    ) -> Option<paint::ScrollNode> {
        paint_artifact::property_cell::with_access(|a| {
            t.node()
                .ScrollNode(a)
                .map(|s| paint::ScrollNode::from_arc(s.clone()))
        })
    }
    fn UniformScaleTransform(scale: f32) -> Transform<SkRegion> {
        let mut t = Transform::default();
        t.transform_mut().Scale(scale, scale);
        t
    }
    fn SourceToDestinationProjection(
        s: &paint::TransformNode,
        d: &paint::TransformNode,
    ) -> Transform<SkRegion> {
        crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper::GeometryMapper::<paint::CpuGeometryMapper>::SourceToDestinationProjection(s,d)
    }
    // Source: platform/graphics/compositor_element_id.cc:41-49. Replace only
    // namespace bits, preserving the original unique object identity.
    fn EffectMaskElementId(effect: ElementId) -> ElementId {
        let n = foundation::CompositorElementIdNamespace::kEffectMask as u64;
        let bits = foundation::compositor_element_id::kCompositorNamespaceBitCount
            + foundation::compositor_element_id::kCompositorReservedBitCount;
        ElementId::new(
            (effect.GetInternalValue() & !((1u64 << bits) - 1))
                | (n << foundation::compositor_element_id::kCompositorReservedBitCount),
        )
    }
    fn NewUniqueElementId() -> ElementId {
        super::paint_services::NewUniqueElementId()
    }
}
impl PendingLayerTypes for MainFamily {
    type ContentDisplayItemList = paint::ContentDisplayItemList<SkRegion>;
    type RasterInvalidator = paint::CpuRasterInvalidator;
    type RasterInvalidationTracking=crate::third_party::blink::renderer::platform::graphics::paint::raster_invalidation_tracking::RasterInvalidationTracking<paint::CpuRasterTrackingTypes>;
    type PaintRecord = paint::CpuPaintRecord<SkRegion>;
    type PaintOpBuffer = paint::CpuPaintOpBuffer<SkRegion>;
    type Json = serde_json::Value;
    type JsonArray = Vec<serde_json::Value>;
    type LoggingCanvas = paint::CpuLoggingCanvas;
    type PaintArtifact = paint::PaintArtifact;
    type PaintChunk = paint::PaintChunk;
    type DisplayItem = paint::DisplayItem;
    type PaintChunkSubset = paint::PaintChunkSubset;
    type PropertyTreeState = paint::PropertyTreeState;
    type TransformNode = paint::TransformNode;
    type ClipNode = paint::ClipNode;
    type EffectNode = paint::EffectNode;
    type PropertyNodeIdentity = usize;
    type PaintPropertyChange = paint::PaintPropertyChange;
    type DomNodeId = NodeId;
    type ClientId = usize;
    type CanvasChildPaintRecord = paint::CpuCanvasChildPaintRecord;
    type CanvasChildPaintState =
        std::sync::Arc<::paint::artifact::paint_property_tree::PaintCanvasChildState>;
    fn UnchangedPaintPropertyChange() -> Self::PaintPropertyChange {
        Self::PaintPropertyChange::Unchanged
    }
    fn ChangedOnlySimpleValues() -> Self::PaintPropertyChange {
        Self::PaintPropertyChange::ChangedOnlySimpleValues
    }
    fn InvalidDomNodeId() -> Self::DomNodeId {
        NodeId(0)
    }
}
impl PictureLayerTypes for MainFamily {
    type Recording = paint::CpuRecordingTypes;
    type ObjectTracker = paint::ObjectTracker;
    type TraceScope = paint::PaintTraceScope;
    type LayerTreeTask = paint::PaintTraceScope;
    type PictureRecorder = paint::CpuPictureRecorder;
}
impl SolidColorLayerTypes for MainFamily {
    type SolidPictureRecorder = paint::CpuPictureRecorder;
}
impl MainLayerTypes for MainFamily {
    type DidScrollCallback = main_callbacks::DidScrollCallback;
    type NodeInfo = crate::commit::paint::node_info::NodeInfo;
    type Picture = paint::Picture;
    type LayerSelection = crate::cc::input::layer_selection_bound::LayerSelection;
    type MicroBenchmark = paint::MicroBenchmark<Self>;
    type TaskRunner = main_callbacks::TaskRunner;
    type DerivedServices = dyn paint::CpuPaintServices<Self>;
}
impl ScrollbarLayerTypes for MainFamily {
    type ScrollbarCanvas = paint::ScrollbarCanvas;
    type Scrollbar = paint::Scrollbar;
    fn RasterizeScrollbarThumb(
        scrollbar: &mut Self::Scrollbar,
        logical_size: Size,
        pixel_size: Size,
    ) -> <Self as crate::commit::CommitTypes>::UIResourceBitmap {
        // Source: cc/layers/painted_scrollbar_layer.cc RasterizeScrollbarPart.
        // The thumb is painted on the main thread; the family allocates the
        // impl-side UIResourceBitmap from the painted pixels. PaintThumb runs
        // on the layer's adapter itself so its ClearThumbNeedsRepaint sticks.
        use crate::cc::input::scrollbar::Scrollbar as _;
        let mut canvas = paint::ScrollbarCanvas::new(logical_size, pixel_size);
        scrollbar.PaintThumb(
            &mut canvas,
            &Rect::new(0, 0, logical_size.width(), logical_size.height()),
        );
        crate::commit::ui_resource::UIBitmap::FromPixels(
            canvas.pixel_size(),
            canvas.pixels().to_vec(),
            canvas.row_bytes(),
            false,
        )
    }
    fn WithPaintedScrollbarAnimation(
        scrollbar: &Self::Scrollbar,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    ) -> std::sync::Arc<Self::Scrollbar> {
        std::sync::Arc::new(scrollbar.WithPaintedAnimation(opacity, thumb_width, needs_repaint))
    }
    fn PaintedScrollbarConstructor() -> Option<ScrollbarConstructor<Self>> {
        Some(crate::cc::layers::painted_scrollbar_layer::PaintedScrollbarLayer::<Self>::Constructor)
    }
}
impl SolidColorScrollbarLayerTypes for MainFamily {}
impl PaintedScrollbarLayerTypes for MainFamily {}
