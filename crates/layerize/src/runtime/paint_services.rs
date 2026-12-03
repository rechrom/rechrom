//! Production Paint value capabilities of the main half (moved from
//! compositor/src/runtime/paint_services.rs; the impl half keeps only the
//! value lease `CpuImplPaintServices` and the TreeSynchronizer trace binding).
//! This owner holds independent raster value/diagnostic leases, never a Page,
//! Layer, PAC or PaintArtifact backpointer. It is concrete over the one cc
//! family (`MainFamily`) and the one Skia value backend (`SkRegion`).
use super::paint::{self, CpuGeometryMapper, SkiaPaintPlatform};
use crate::{
    adapter::{
        main_layer::MainLayerServices, picture_layer::PictureLayerServices,
    },
    commit::{
        commit_family::MainFamily,
        geometry::{Point, PointF, RRectF, Rect, RectF, Vector2dF},
        input_types::ElementId,
        paint::NodeId,
        skia_region::SkRegion,
        transform::Transform,
    },
};
use compositor_values::color4f::Color4f;
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc,
};

pub use crate::commit::main_paint_config::CpuPaintFeatures;

/// Main-thread (Layerize) paint services: PaintArtifactCompositor and
/// PaintChunksToCcLayer conversion, the GeometryMapper, PaintRecord
/// production and the main cc Layer services. Chromium reaches these from
/// LocalFrameView::PushPaintArtifactToCompositor on the main thread
/// (local_frame_view.cc:3348). The impl half never holds this owner; it
/// receives [`CpuImplPaintServices`].
pub struct CpuMainPaintServices {
    pub features: CpuPaintFeatures,
    values: Arc<dyn paint::CpuPaintValueServices<SkRegion>>,
    mapper: Arc<CpuGeometryMapper>,
    /// Native diagnostics and the external SkPicture recording target. All
    /// recording, invalidation, conversion and layerization policy stays
    /// canonical.
    platform: Arc<SkiaPaintPlatform>,
}
impl CpuMainPaintServices {
    pub fn new(
        features: CpuPaintFeatures,
        values: Arc<dyn paint::CpuPaintValueServices<SkRegion>>,
        tracking: Arc<dyn paint::CpuRasterTrackingServices>,
        platform: Arc<SkiaPaintPlatform>,
    ) -> Self {
        Self {
            mapper: Arc::new(CpuGeometryMapper::new(
                features.singular_transform_fix,
                tracking,
            )),
            features,
            values,
            platform,
        }
    }
    pub fn PrepareInput(
        &self,
        artifact: Arc<paint::PaintArtifact>,
    ) -> Result<paint::PaintInput, paint::PaintInputError> {
        paint::PaintInput::new(artifact)
    }
    pub fn GeometryMapper(&self) -> &Arc<CpuGeometryMapper> {
        &self.mapper
    }
    pub fn CreatePaintOpBuffer(&self) -> paint::CpuPaintOpBuffer<SkRegion> {
        paint::CpuPaintOpBuffer::new(self.values.clone())
    }
    /// The shared cc/paint value capability; the impl half leases it as
    /// `CpuImplPaintServices`.
    pub fn PaintValues(&self) -> Arc<dyn paint::CpuPaintValueServices<SkRegion>> {
        self.values.clone()
    }
    /// The embedding's diagnostics/recording platform.
    pub fn Platform(&self) -> &Arc<SkiaPaintPlatform> {
        &self.platform
    }
    pub fn CreateDisplayItemList(&self) -> paint::ContentDisplayItemList<SkRegion> {
        paint::ContentDisplayItemList::new_with_buffer(self.CreatePaintOpBuffer())
    }
}
// Source: cc/layers/layer.cc:79,97-100. AtomicSequenceNumber starts at zero;
// canonical Layer::GetNextLayerId adds one at its original source call site.
static NEXT_LAYER_ID: AtomicI32 = AtomicI32::new(0);
impl MainLayerServices for CpuMainPaintServices {
    fn TraceLayer(&self, event: &str, element: Option<ElementId>) {
        self.platform.TraceLayer(event, element)
    }
    fn Vector2dFToString(&self, value: Vector2dF) -> String {
        self.platform.Vector2dFToString(value)
    }
    fn NextLayerIdSequenceValue(&self) -> i32 {
        NEXT_LAYER_ID.fetch_add(1, Ordering::Relaxed)
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.features.cc_slimming
    }
    fn RasterInducingScrollEnabled(&self) -> bool {
        self.features.raster_inducing_scroll
    }
    fn ScrollingContentsCullRectOnScrollNodeEnabled(&self) -> bool {
        self.features.scrolling_contents_cull_rect
    }
}
impl PictureLayerServices<MainFamily> for CpuMainPaintServices {
    fn CreateObjectTracker(&self, id: i32) -> paint::ObjectTracker {
        self.platform.CreateObjectTracker(id)
    }
    fn BeginPushPropertiesTrace(&self) -> paint::PaintTraceScope {
        self.platform.BeginPushPropertiesTrace()
    }
    fn BeginUpdateTrace(&self, frame: i32) -> paint::PaintTraceScope {
        self.platform.BeginUpdateTrace(frame)
    }
    fn BeginUpdateLayerTask(&self, id: i32, host: i32) -> paint::PaintTraceScope {
        self.platform.BeginUpdateLayerTask(id, host)
    }
    fn CreatePictureRecorder(&self) -> paint::CpuPictureRecorder {
        self.platform.CreatePictureRecorder()
    }
}
impl 
    crate::adapter::solid_color_layer::SolidColorLayerServices<MainFamily>
    for CpuMainPaintServices
{
    fn CreateSolidPictureRecorder(&self) -> paint::CpuPictureRecorder {
        self.platform.CreatePictureRecorder()
    }
}

use crate::adapter::main_layer::LayerContext;
use crate::third_party::blink::renderer::platform::graphics::paint::{
    float_clip_rect::FloatClipRect, geometry_mapper::GeometryMapper,
    geometry_mapper_clip_cache::OverlayScrollbarClipBehavior,
};

/// Whether two artifact objects carry the one recording Paint kept without
/// a PaintController cycle: every recording backing, resource catalog and
/// resource-revision sidecar is the same allocation. Paint republishes a
/// kept recording under a new header only for live property-value changes;
/// a resource or retained-scroll update replaces one of these backings.
fn SharesRecording(previous: &paint::PaintArtifact, current: &paint::PaintArtifact) -> bool {
    Arc::ptr_eq(&previous.items, &current.items)
        && previous.display_items.PtrEq(&current.display_items)
        && previous.chunks.PtrEq(&current.chunks)
        && Arc::ptr_eq(&previous.image_content_revisions, &current.image_content_revisions)
        && Arc::ptr_eq(&previous.resource_changed_chunks, &current.resource_changed_chunks)
        && match (&previous.resources, &current.resources) {
            (None, None) => true,
            (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
            _ => false,
        }
}

impl CpuMainPaintServices {
    /// Engine-internal construction of the actual canonical PAC. The caller
    /// attaches RootLayer to CpuMainLayerHost using its live main context.
    pub fn CreateCompositor(&self,callbacks:std::sync::Weak<super::pac_scroll::PacScrollCallbacks>,c:&mut LayerContext<'_>)->crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor{
        crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor::new(callbacks,c,self)
    }
    /// Source: PaintArtifactCompositor::DirectlyUpdateTransform and
    /// DirectlyUpdateCompositedOpacityValue (paint_artifact_compositor.cc:
    /// 1458-1469,1479-1495), called per node as in
    /// paint_property_tree_builder.cc (FragmentPaintPropertyTreeBuilder::
    /// UpdateTransform / UpdateEffect; CompositorSimpleValuesUpdated,
    /// paint_property_node.h:82-85). Page has already run Blink's deferred
    /// property builder and admitted only simple animated values. Returns
    /// whether every node was updated directly; otherwise the caller runs
    /// the full Paint, whose PaintArtifactCompositor::Update rewrites the
    /// rejected nodes (local_frame_view.cc:2965-2975,3348).
    pub fn ApplyCompositedAnimationProperties(
        &self,
        pac: &crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor,
        update: &::paint::artifact::CompositedAnimationPropertyUpdate,
        context: &mut LayerContext<'_>,
    ) -> bool {
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.DirectAnimationPropertyUpdate",
        );
        trace.set("transform_updates", update.transforms.len() as f64);
        trace.set("effect_updates", update.effects.len() as f64);
        if let Some(node) = update.transforms.first() {
            let values = paint_artifact::property_cell::with_access(|a| node.Matrix(a).values);
            trace.set("transform_x", values[12]);
            trace.set("transform_y", values[13]);
        }
        if let Some(node) = update.effects.first() {
            trace.set(
                "opacity",
                paint_artifact::property_cell::with_access(|a| node.state(a).opacity) as f64,
            );
        }
        // Per node, as FragmentPaintPropertyTreeBuilder::UpdateTransform /
        // UpdateEffect call PAC: an accepted node becomes
        // kChangedOnlyCompositedValues; a rejected one keeps
        // kChangedOnlySimpleValues and reaches PAC's full Update through the
        // same lifecycle's Paint.
        let mut rejected = 0usize;
        for node in &update.transforms {
            let transform = paint::TransformNode::from_arc(node.clone());
            if pac.DirectlyUpdateTransform(&transform, context) {
                paint_artifact::property_cell::with_access(|a| node.lifecycle.CompositorSimpleValuesUpdated(a));
            } else {
                rejected += 1;
            }
        }
        for node in &update.effects {
            let effect = paint::EffectNode::from_arc(node.clone());
            if pac.DirectlyUpdateCompositedOpacityValue(&effect, context) {
                paint_artifact::property_cell::with_access(|a| node.lifecycle.CompositorSimpleValuesUpdated(a));
            } else {
                rejected += 1;
            }
        }
        trace.set("rejected", rejected as f64);
        trace.set("applied", (rejected == 0) as u8 as f64);
        rejected == 0
    }

    pub fn ApplyScrollbarPaintMutation(
        &self,
        pac: &crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor,
        element: ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
        context: &mut LayerContext<'_>,
    ) -> bool {
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.ScrollbarPaintMutation",
        );
        trace.set("element", element.GetInternalValue() as f64);
        trace.set("opacity", f64::from(opacity));
        trace.set("thumb_width", thumb_width as f64);
        let applied = pac.UpdateScrollbarPaintedAnimation(
            element,
            opacity,
            thumb_width,
            needs_repaint,
            context,
            self,
        );
        trace.set("applied", applied as u8 as f64);
        applied
    }

    /// Validation happens before any canonical owner is mutated. Input retains
    /// exactly the supplied artifact Arc; all layerization stays inside PAC.
    pub fn UpdateCompositor(
        &self,
        pac:&mut crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor,
        input: paint::PaintInput,
        previous_artifact: Option<&Arc<paint::PaintArtifact>>,
        requests: Vec<Box<crate::commit::view_transition_request::ViewTransitionRequest>>,
        c: &mut LayerContext<'_>,
        sequence: &mut i32,
    ) -> Result<(), paint::PaintInputError> {
        let mut classify_trace =
            browser_tracing::span("layerize", "Layerize.UpdateCompositor.Classify");
        let viewport = input.ViewportProperties();
        let mut context =
            crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositorContext {
                layer: c,
                services: self,
                property_tree_sequence_number: sequence,
            };
        // A compositor scroll translation whose simple-values change the
        // direct update below did not absorb (no direct compositing reasons
        // or rejected by PAC): Chromium's builder then keeps the change and
        // requests the full update (paint_property_tree_builder.cc:3798-3827).
        let mut unabsorbed_scroll_offset_change = false;
        if previous_artifact.is_some() {
            // PaintPropertyTreeBuilder::UpdateScrollAndScrollTranslation pushes
            // a composited scroll offset straight into the resident cc
            // transform node during PrePaint and, when PAC accepts it,
            // downgrades the node's marker to kChangedOnlyCompositedValues.
            // A scroll step therefore never reaches PAC as a property-tree
            // change, and LocalFrameView requests only the repaint update.
            // Paint's immutable artifact reaches this boundary after PrePaint,
            // so perform that same direct update here, before the full/repaint
            // classification below reads the markers.
            //
            // Source: paint_property_tree_builder.cc:3801-3836;
            //         paint_property_node.h:82-85;
            //         paint_artifact_compositor.cc:1470-1478.
            let mut direct_scroll_updates = 0usize;
            for node in &input
                .artifact()
                .compositor_viewport
                .as_ref()
                .expect("validated native viewport")
                .scroll_translation_nodes
            {
                if paint_artifact::property_cell::with_access(|a| node.lifecycle.node_changed(a))
                    !=::paint::artifact::paint_property_tree::PaintPropertyChangeType::ChangedOnlySimpleValues
                    || !paint_artifact::property_cell::with_access(|a| node.HasDirectCompositingReasons(a))
                {
                    continue;
                }
                let transform = paint::TransformNode::from_arc(node.clone());
                if pac.DirectlyUpdateScrollOffsetTransform(&transform, context.layer) {
                    paint_artifact::property_cell::with_access(|a| node.lifecycle.CompositorSimpleValuesUpdated(a));
                    direct_scroll_updates += 1;
                }
            }
            unabsorbed_scroll_offset_change = input
                .artifact()
                .compositor_viewport
                .as_ref()
                .expect("validated native viewport")
                .scroll_translation_nodes
                .iter()
                .any(|node| {
                    paint_artifact::property_cell::with_access(|a| node.lifecycle.node_changed(a))
                        == ::paint::artifact::paint_property_tree::PaintPropertyChangeType::ChangedOnlySimpleValues
                });
            browser_tracing::instant(
                "compositor.layerize",
                "Layerize.DirectScrollOffsetUpdate",
                &[("updated", direct_scroll_updates as f64)],
            );
        }
        if let Some(previous) = previous_artifact {
            // LocalFrameView::PaintTree calls SetNeedsUpdateAfterRepaint only
            // after a PaintController cycle committed a new artifact
            // (local_frame_view.cc:3185-3227). A frame that kept the artifact
            // pushes the very same object, or, when only live property values
            // changed, a new header over the very same recording backings;
            // either leaves PAC's update type alone, so a pending
            // raster-inducing scroll stays on its fast path instead of being
            // promoted to a full update by an identical "repaint"
            // (paint_artifact_compositor.cc:82-112). Property changes still
            // reach SetNeedsUpdate below; a resource or retained-scroll
            // version replaces a backing and is classified as before.
            let repainted = !Arc::ptr_eq(previous, input.artifact())
                && !SharesRecording(previous, input.artifact());
            // Chromium's ScrollbarDisplayItem retains a live cc::Scrollbar
            // adapter. PaintedScrollbarLayer can therefore reuse its layer on
            // the repaint fast path and still observe changing geometry and
            // opacity through that adapter (scrollbar_display_item.h:93-106,
            // painted_scrollbar_layer.cc:185-283). The paint_record package
            // boundary retains the same inputs as an immutable payload
            // instead. Reusing layerization when that payload changed would
            // leave PaintedScrollbarLayer attached to the old snapshot.
            // Promote only those repaints to the canonical full layer update;
            // all other repaint and resize fast paths remain unchanged.
            // A shared display-item list carries the same payloads. Items the
            // PaintController moved into the repainted artifact left
            // tombstones in `previous` (paint_controller.cc:283-286,737-820)
            // and carry their payload unchanged, as Chromium's moved
            // ScrollbarDisplayItem keeps its cc::Scrollbar; so only
            // re-recorded scrollbar items are compared: each live old one
            // with the new item of the same id, and any new one that neither
            // replaces a live old item nor was moved from the cache.
            let scrollbar_inputs_changed = repainted
                && !previous
                    .display_items
                    .PtrEq(&input.artifact().display_items)
                && {
                    let access = ::paint::artifact::artifact_access();
                    let old_items = previous.display_items.get(&access);
                    let mut old_live: std::collections::HashMap<_, _> = old_items
                        .iter()
                        .filter(|item| !item.IsTombstone())
                        .filter_map(|item| item.scrollbar.as_ref().map(|data| (item.id, data)))
                        .collect();
                    let moved_items: std::collections::HashSet<_> = old_items
                        .iter()
                        .filter(|item| item.IsTombstone() && !item.IsSubsequenceTombstone())
                        .map(|item| item.id)
                        .collect();
                    let new_items = input.artifact().display_items.get(&access);
                    let mut changed = false;
                    'chunks: for chunk in input.artifact().chunks.get(&access).iter() {
                        let range = chunk.begin_index as usize..chunk.end_index as usize;
                        for item in &new_items[range] {
                            let Some(data) = item.scrollbar.as_ref() else {
                                continue;
                            };
                            let differs = match old_live.remove(&item.id) {
                                Some(old) => old != data,
                                None => {
                                    !chunk.is_moved_from_cached_subsequence
                                        && !moved_items.contains(&item.id)
                                }
                            };
                            if differs {
                                changed = true;
                                break 'chunks;
                            }
                        }
                    }
                    let changed = changed || !old_live.is_empty();
                    changed
                };
            // Blink's PrePaint calls LocalFrameView::
            // SetPaintArtifactCompositorNeedsUpdate when a property node
            // changed beyond composited values, before LocalFrameView calls
            // SetNeedsUpdateAfterRepaint (local_frame_view.cc:3545-3563;
            // paint_artifact_compositor.cc:468-515,646-671). PrePaint's typed
            // value for that request is the artifact's update generation; the
            // live nodes themselves are shared by both artifacts. Same
            // artifact contents with changed properties therefore still
            // reach the full update.
            let generation_changed = previous.property_tree_update_generation
                != input.artifact().property_tree_update_generation;
            let property_trees_changed = generation_changed || unabsorbed_scroll_offset_change;
            // Attribution of the update request (Performance report input).
            classify_trace.set("property_generation_changed", generation_changed as u8 as f64);
            classify_trace.set(
                "unabsorbed_scroll_offset_change",
                unabsorbed_scroll_offset_change as u8 as f64,
            );
            classify_trace.set("scrollbar_inputs_changed", scrollbar_inputs_changed as u8 as f64);
            if property_trees_changed || scrollbar_inputs_changed {
                pac.SetNeedsUpdate();
            } else if repainted {
                pac.SetNeedsUpdateAfterRepaint(previous, input.artifact(), self);
            }
        }
        drop(classify_trace);
        if !pac.TryFastPathUpdate(input.artifact().clone(), &mut context) {
            pac.Update(
                input.artifact().clone(),
                &viewport,
                input.ScrollTranslationNodes().collect(),
                requests,
                &mut context,
            );
        }
        // Blink's LocalFrameView sends simple scroll-value changes through
        // PaintArtifactCompositor's direct scroll API. Our immutable artifact
        // boundary carries that value together with repaint data, so apply it
        // after PAC has retained or rebuilt the scroll node and before the
        // main tree is committed. This prevents PAC's retained node value
        // from replacing the newer main-thread absolute offset.
        //
        // Source: local_frame_view.cc:3545-3563;
        //         paint_artifact_compositor.cc:1500-1521.
        let _scroll_trace =
            browser_tracing::span("layerize", "Layerize.UpdateCompositor.DirectScrollOffsets");
        for scroll_translation in &input
            .artifact()
            .compositor_viewport
            .as_ref()
            .expect("validated native viewport")
            .scroll_translation_nodes
        {
            let Some((element, matrix)) = paint_artifact::property_cell::with_access(|a| {
                let scroll = scroll_translation.ScrollNode(a)?;
                Some((scroll.GetCompositorElementId(a), *scroll_translation.Matrix(a)))
            }) else {
                continue;
            };
            let value = element.GetInternalValue();
            if !ElementId::IsValidInternalValue(value) {
                continue;
            }
            let offset = PointF::new(
                -matrix.values[12] as f32,
                -matrix.values[13] as f32,
            );
            // PaintPropertyTreeBuilder updates the cc transform even when the
            // retained Paint node reports no effective change. This matters
            // after ApplyCompositorChanges has reflected the impl delta into
            // the main scroll map: PushMainToPending can then see equal
            // SyncedScrollOffset values, so the copied transform itself must
            // already carry the absolute offset before activation.
            //
            // Source: paint_property_tree_builder.cc:3801-3827;
            //         property_tree_manager.cc:138-177.
            let transform = paint::TransformNode::from_arc(scroll_translation.clone());
            let direct = pac.DirectlyUpdateScrollOffsetTransform(&transform, context.layer);
            if !direct {
                // The direct transform path intentionally declines nodes that
                // must be realized on main. Keep ScrollingCoordinator's
                // independent scroll-map update for that source case.
                pac.DirectlySetScrollOffset(ElementId::new(value), &offset, context.layer);
            }
        }
        Ok(())
    }
}


// Source: cc/trees/tree_synchronizer.cc TRACE_EVENT scopes, which
// FinishCommit runs on impl with the main services lent to the commit.
// Moved from compositor/src/runtime/paint_services.rs.
impl crate::commit::main_callbacks::SynchronizationTrace
    for CpuMainPaintServices
{
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.Platform().TraceScope("cc", name, count)
    }
}

// Source: platform/graphics/compositor_element_id.cc:11-14,33-38
// (CompositorElementIdFromUniqueObjectId(NewUniqueObjectId(),
// kUniqueObjectId)): the element id of a synthesized clip or root effect.
pub(crate) fn NewUniqueElementId() -> ElementId {
    ElementId::new(
        foundation::CompositorElementIdFromUniqueObjectId(
            foundation::NewUniqueObjectId(),
            foundation::CompositorElementIdNamespace::kUniqueObjectId,
        )
        .GetInternalValue(),
    )
}
