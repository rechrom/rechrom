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
        paint_chunks_to_cc_layer::PaintChunksTypes,
        painted_scrollbar_layer::PaintedScrollbarLayerTypes,
        picture_layer::PictureLayerTypes,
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
