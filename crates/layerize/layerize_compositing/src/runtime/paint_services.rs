//! Production Paint value capabilities of the main half (moved from
//! compositor/src/runtime/paint_services.rs; the impl half keeps only the
//! value lease `CpuImplPaintServices` and the TreeSynchronizer trace binding).
//! This owner holds independent raster value/diagnostic leases, never a Page,
//! Layer, PAC or PaintArtifact backpointer. It is concrete over the
//! cc value types and the one Skia value backend (`SkRegion`).
//!
//! The cc main layer services (layer ids, cc feature switches, DisplayItemList
//! creation, picture recording, trace hooks) are the cc-side
//! `MainLayerServices` in layerize_commit, which the cc layers name. This
//! owner adds the Blink side on top of it: the GeometryMapper context, the
//! PaintArtifact input and the PaintArtifactCompositor entry points. It
//! dereferences to the cc services, so Blink code lends them to the cc
//! LayerContext unchanged.
use super::paint::{self, GeometryMapperContext};
use crate::{
    commit::{
        geometry::{Point, PointF, RRectF, Rect, RectF, Vector2dF},
        input_types::ElementId,
        paint::NodeId,
        skia_region::SkRegion,
        transform::Transform,
    },
};
use compositor_values::color4f::Color4f;
use paint_chunk_conversion::paint_chunks_to_cc_layer::{ConversionFeatures, ConversionServices};
use std::sync::Arc;

pub use layerize_commit::runtime::paint_services::MainLayerServices;
pub use crate::runtime::main_paint_config::PaintFeatureValues;

/// Main-thread (Layerize) paint services: PaintArtifactCompositor and
/// PaintChunksToCcLayer conversion, the GeometryMapper, PaintRecord
/// production and the main cc Layer services. Chromium reaches these from
/// LocalFrameView::PushPaintArtifactToCompositor on the main thread
/// (local_frame_view.cc:3348). The impl half never holds this owner; it
/// receives [`CpuImplPaintServices`].
///
/// No single Chromium class matches: this bundles what Blink's main-thread
/// compositing code reaches as globals or through cc::LayerTreeHost
/// (RuntimeEnabledFeatures, the GeometryMapper context, the raster
/// invalidation tracking switches and the cc main layer services).
pub struct MainPaintServices {
    cc: Arc<MainLayerServices>,
    mapper: Arc<GeometryMapperContext>,
    tracking: Arc<dyn paint::RasterInvalidationTrackingServices>,
}
impl MainPaintServices {
    pub fn new(
        cc: Arc<MainLayerServices>,
        tracking: Arc<dyn paint::RasterInvalidationTrackingServices>,
    ) -> Self {
        Self {
            mapper: Arc::new(GeometryMapperContext::new(cc.features.singular_transform_fix)),
            tracking,
            cc,
        }
    }
    /// The raster-diagnostics service RasterInvalidator hands to the
    /// RasterInvalidationTracking it creates (raster_invalidator.cc:26-37).
    pub fn RasterTrackingServices(&self) -> &Arc<dyn paint::RasterInvalidationTrackingServices> {
        &self.tracking
    }
    /// The services PaintChunksToCcLayer's drawing half
    /// (`paint_chunk_conversion`) runs on: this GeometryMapper context, the
    /// cc/paint value capability and the RasterInducingScroll switch.
    pub fn ConversionServices(&self) -> ConversionServices<'_> {
        ConversionServices::new(
            &self.mapper,
            self.cc.PaintValues(),
            ConversionFeatures {
                raster_inducing_scroll: self.cc.features.raster_inducing_scroll,
            },
        )
    }
    /// The cc main layer services the LayerContext lends and the commit
    /// lease carries to FinishCommit's TreeSynchronizer trace.
    pub fn CcServices(&self) -> &Arc<MainLayerServices> {
        &self.cc
    }
    pub fn PrepareInput(
        &self,
        artifact: Arc<paint::PaintArtifact>,
    ) -> Result<paint::PaintInput, paint::PaintInputError> {
        paint::PaintInput::new(artifact)
    }
    pub fn GeometryMapper(&self) -> &Arc<GeometryMapperContext> {
        &self.mapper
    }
}
impl std::ops::Deref for MainPaintServices {
    type Target = MainLayerServices;
    fn deref(&self) -> &MainLayerServices {
        &self.cc
    }
}

use crate::cc::layers::layer::LayerContext;
use crate::third_party::blink::renderer::platform::graphics::paint::{
    float_clip_rect::FloatClipRect, geometry_mapper::GeometryMapper,
    geometry_mapper_clip_cache::OverlayScrollbarClipBehavior,
};

/// Scroll-investigation diagnostic: what bumped the artifact's
/// `property_tree_update_generation` (LocalFrameView::
/// SetPaintArtifactCompositorNeedsUpdate), which forces the full
/// PaintArtifactCompositor update. Fields: the bumping node's `role`
/// (PaintPropertyRole discriminant, -1 unnamed), `change`
/// (PaintPropertyChangeType discriminant), `node`, `owner_client`, `bumps`
/// (generation bumps since the previous pushed artifact) and both
/// generations; the text names the role, change and store operation.
/// Callers test `browser_tracing::enabled()` first.
#[cold]
#[inline(never)]
fn TracePropertyTreeUpdateCause(previous: &paint::PaintArtifact, current: &paint::PaintArtifact) {
    let cause = current.property_tree_update_cause;
    let text = format!(
        "role={:?} change={:?} path={}",
        cause.role, cause.change, cause.path
    );
    browser_tracing::instant_with_text(
        "compositor.layerize",
        "Layerize.PropertyTreeUpdateCause",
        &text,
        &[
            ("role", cause.role.map_or(-1.0, |role| role as u32 as f64)),
            ("change", cause.change as u8 as f64),
            ("node", cause.node_id as f64),
            ("owner_client", cause.owner_client as f64),
            (
                "bumps",
                cause
                    .bumps
                    .saturating_sub(previous.property_tree_update_cause.bumps) as f64,
            ),
            ("previous_generation", previous.property_tree_update_generation as f64),
            ("generation", current.property_tree_update_generation as f64),
        ],
    );
}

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

impl MainPaintServices {
    /// Engine-internal construction of the actual canonical PAC. The caller
    /// attaches RootLayer to LayerTreeHost using its live main context.
    pub fn CreateCompositor(&self,callbacks:std::sync::Weak<super::pac_scroll::PacScrollCallbacks>,c:&mut LayerContext<'_>)->crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor{
        crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor::new(callbacks,c,self)
    }
    /// Source: PaintArtifactCompositor::DirectlyUpdateTransform and
    /// DirectlyUpdateCompositedOpacityValue (paint_artifact_compositor.cc:
    /// 1458-1469,1479-1495), called per node as in
    /// paint_property_tree_builder.cc:1672-1714,2143-2363
    /// (FragmentPaintPropertyTreeBuilder::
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
    ) -> Result<(), paint::PaintInputError> {
        let mut classify_trace =
            browser_tracing::span("layerize", "Layerize.UpdateCompositor.Classify");
        let viewport = input.ViewportProperties();
        let mut context =
            crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositorContext {
                layer: c,
                services: self,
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
            // instead. Reusing layerization when an input the resident
            // scrollbar layer reads changed would leave it attached to the
            // old snapshot, so only those repaints are promoted to the
            // canonical full layer update (ScrollbarLayerInputChange). The
            // thumb position is not such an input: the impl scrollbar layer
            // computes it from the scroll tree (painted_scrollbar_layer.cc:
            // 167-168, scrollbar_layer_impl_base.cc ComputeThumbQuadRect), so
            // a thumb move stays on the repaint fast path as in Chromium,
            // whose PaintArtifactCompositor picks the update type from chunk
            // and layer structure only.
            // A shared display-item list carries the same payloads. Items the
            // PaintController moved into the repainted artifact left
            // tombstones in `previous` (paint_controller.cc:283-286,737-820)
            // and carry their payload unchanged, as Chromium's moved
            // ScrollbarDisplayItem keeps its cc::Scrollbar; so only
            // re-recorded scrollbar items are compared: each live old one
            // with the new item of the same id, and any new one that neither
            // replaces a live old item nor was moved from the cache.
            let scrollbar_input_change = if !repainted
                || previous
                    .display_items
                    .PtrEq(&input.artifact().display_items)
            {
                None
            } else {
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
                    let mut change = None;
                    'chunks: for chunk in input.artifact().chunks.get(&access).iter() {
                        let range = chunk.begin_index as usize..chunk.end_index as usize;
                        for item in &new_items[range] {
                            let Some(data) = item.scrollbar.as_ref() else {
                                continue;
                            };
                            change = match old_live.remove(&item.id) {
                                Some(old) => ScrollbarLayerInputChange(old, data),
                                None => (!chunk.is_moved_from_cached_subsequence
                                    && !moved_items.contains(&item.id))
                                .then_some(ScrollbarInputChange::Added),
                            };
                            if change.is_some() {
                                break 'chunks;
                            }
                        }
                    }
                    change.or_else(|| (!old_live.is_empty()).then_some(ScrollbarInputChange::Removed))
                };
            let scrollbar_inputs_changed = scrollbar_input_change.is_some();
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
            if generation_changed && browser_tracing::enabled() {
                TracePropertyTreeUpdateCause(previous, input.artifact());
            }
            let property_trees_changed = generation_changed || unabsorbed_scroll_offset_change;
            // Attribution of the update request (Performance report input).
            classify_trace.set("property_generation_changed", generation_changed as u8 as f64);
            classify_trace.set(
                "unabsorbed_scroll_offset_change",
                unabsorbed_scroll_offset_change as u8 as f64,
            );
            classify_trace.set("scrollbar_inputs_changed", scrollbar_inputs_changed as u8 as f64);
            // Which scrollbar input forced the full update (0 when none);
            // see ScrollbarInputChange.
            classify_trace.set(
                "scrollbar_input_change",
                scrollbar_input_change.map_or(0.0, |change| change as u8 as f64),
            );
            // The reason the update is a full PaintArtifactCompositor update
            // (FullUpdateReason; 0 when the repaint or no-update path holds).
            let full_update_reason = if generation_changed {
                FullUpdateReason::PropertyGeneration
            } else if unabsorbed_scroll_offset_change {
                FullUpdateReason::UnabsorbedScrollOffset
            } else if scrollbar_inputs_changed {
                FullUpdateReason::ScrollbarInput
            } else {
                FullUpdateReason::None
            };
            classify_trace.set("full_update_reason", full_update_reason as u8 as f64);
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

/// Why a repaint was promoted to a full PaintArtifactCompositor update
/// (`full_update_reason` on `Layerize.UpdateCompositor.Classify`).
#[derive(Clone, Copy)]
#[repr(u8)]
enum FullUpdateReason {
    None = 0,
    /// PrePaint asked for a full update through the artifact's
    /// `property_tree_update_generation` (local_frame_view.cc:3545-3563).
    PropertyGeneration = 1,
    /// A scroll translation changed only its offset, but the direct scroll
    /// update could not absorb it (paint_artifact_compositor.cc:1500-1521).
    UnabsorbedScrollOffset = 2,
    /// A re-recorded ScrollbarDisplayItem changed an input its resident
    /// scrollbar layer reads (ScrollbarInputChange).
    ScrollbarInput = 3,
}

/// The ScrollbarDisplayItem input that changed between two recordings
/// (`scrollbar_input_change` on `Layerize.UpdateCompositor.Classify`).
#[derive(Clone, Copy)]
#[repr(u8)]
enum ScrollbarInputChange {
    /// A scrollbar item was recorded that replaces no live old item.
    Added = 1,
    /// A live old scrollbar item has no recorded successor.
    Removed = 2,
    /// Element id, orientation, side, overlay or hit-test opaqueness: the
    /// layer identity CreateOrReuseLayer sets (scrollbar_display_item.cc:
    /// 77-108; ScrollbarLayerBase::CreateOrReuse).
    Layer = 3,
    /// Track rect, thumb size or minimum thumb length
    /// (PaintedScrollbarLayer::UpdateGeometry, painted_scrollbar_layer.cc:
    /// 140-185; SolidColorScrollbarLayer thickness and track start).
    Geometry = 4,
    /// Thumb color, painted opacity or thumb width, or the theme's solid
    /// color / painted choice (painted_scrollbar_layer.cc:185-283).
    Appearance = 5,
    /// The live Scrollbar asked for a thumb or track repaint
    /// (ThumbNeedsRepaint / TrackAndButtonsNeedRepaint), which the resident
    /// layer would read through Chromium's live adapter.
    Repaint = 6,
}

/// Compares the inputs a resident scrollbar layer reads from its
/// cc::Scrollbar. Excluded are the thumb location, which the impl layer
/// derives from the scroll tree ("Ignore ThumbRect's location because the
/// PaintedScrollbarLayerImpl will compute it from scroll offset",
/// painted_scrollbar_layer.cc:167-168), and NeedsUpdateDisplay, which a
/// thumb move sets on every theme (scrollbar.cc:858-859) and which
/// Chromium's repaint fast path does not read for a composited scrollbar
/// (PendingLayer::UpdateCompositedLayerForRepaint leaves layers that
/// require their own chunk alone).
fn ScrollbarLayerInputChange(
    old: &paint_artifact::ScrollbarDisplayItemData,
    new: &paint_artifact::ScrollbarDisplayItemData,
) -> Option<ScrollbarInputChange> {
    if new.thumb_needs_repaint || new.track_and_buttons_need_repaint {
        return Some(ScrollbarInputChange::Repaint);
    }
    if old.element_id != new.element_id
        || old.horizontal != new.horizontal
        || old.left_side_vertical != new.left_side_vertical
        || old.overlay != new.overlay
        || old.hit_test_opaqueness != new.hit_test_opaqueness
    {
        return Some(ScrollbarInputChange::Layer);
    }
    if old.track_rect != new.track_rect
        || old.thumb_rect.width != new.thumb_rect.width
        || old.thumb_rect.height != new.thumb_rect.height
        || old.minimum_thumb_length != new.minimum_thumb_length
    {
        return Some(ScrollbarInputChange::Geometry);
    }
    if old.thumb_color != new.thumb_color
        || old.painted_opacity != new.painted_opacity
        || old.painted_thumb_width != new.painted_thumb_width
        || old.rounded_thumb != new.rounded_thumb
        || old.is_solid_color != new.is_solid_color
        || old.uses_macos_painted_scrollbars != new.uses_macos_painted_scrollbars
        || old.uses_fluent_scrollbars != new.uses_fluent_scrollbars
        || old.back_button != new.back_button
        || old.forward_button != new.forward_button
    {
        return Some(ScrollbarInputChange::Appearance);
    }
    None
}

