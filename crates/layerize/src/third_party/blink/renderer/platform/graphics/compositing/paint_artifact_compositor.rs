// Translation status: complete
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:1-43.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1-52.
// Includes, namespaces and export/allocation decorations map to Rust modules.
use paint_artifact::geometry_mapper_source::traits::FloatClipRectTransform;
use crate::cc::layers::layer::{LayerContext};
use super::adjust_mask_layer_geometry::AdjustMaskLayerGeometry;
use crate::{
    commit::{geometry::{Rect, RectF, ToEnclosingRect, Vector2dF}, input_types::ElementId},
    cc::layers::{
        content_layer_client::ContentLayerClient,
        layer::{LayerRef, PictureLayerRef},
        picture_layer::{PictureLayer, PictureLayerClientWeak},
    },
    runtime::paint as rp,
};
use crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper::GeometryMapper;
use std::{
    collections::HashSet,
    sync::{Arc, RwLock, Weak},
};

// Paint's concrete values PaintArtifactCompositor, PendingLayer and
// PropertyTreeManager read (Blink's `const XPaintPropertyNode*`, PaintChunk,
// PaintArtifact ...), over the one Skia backend. Aliases only.
pub(crate) type SkRegion = crate::commit::skia_region::SkRegion;
pub(crate) type TransformPaintPropertyNode = rp::TransformNode;
pub(crate) type ClipPaintPropertyNode = rp::ClipNode;
pub(crate) type EffectPaintPropertyNode = rp::EffectNode;
pub(crate) type ScrollPaintPropertyNode = rp::ScrollNode;
pub(crate) type PropertyTreeState = rp::PropertyTreeState;
pub(crate) type PaintArtifact = rp::PaintArtifact;
pub(crate) type PaintChunk = rp::PaintChunk;
pub(crate) type DisplayItem = rp::DisplayItem;
pub(crate) type PaintChunkSubset = rp::PaintChunkSubset;
pub(crate) type PaintPropertyChange = rp::PaintPropertyChange;
pub(crate) type DomNodeId = crate::commit::paint::NodeId;
pub(crate) type GfxTransform = crate::commit::transform::Transform<SkRegion>;
pub(crate) type MainPaintServices = crate::runtime::paint_services::CpuMainPaintServices;
pub(crate) type GeometryMapperContext = rp::CpuGeometryMapper;
pub(crate) type PaintRecord = rp::CpuPaintRecord<SkRegion>;
pub(crate) type CanvasChildPaintRecord = rp::CanvasChildPaintRecord;
// Source: paint_artifact_compositor.h GetCanvasSnapshotCallback, a
// base::RepeatingCallback<std::optional<cc::PaintRecord>(uint32_t)>.
pub(crate) type CanvasSnapshotCallback = Arc<dyn Fn(DomNodeId) -> Option<PaintRecord>>;
pub(crate) type CompositingReasons = rp::CompositingReasons;
pub(crate) type ContentDisplayItemList = rp::ContentDisplayItemList<SkRegion>;
pub(crate) type SkRoundedRect = crate::commit::skia_region::SkRoundedRect;
pub(crate) type PaintPath = Arc<::paint::artifact::paint_clip_path::PaintClipPath>;
pub(crate) type ViewTransitionRequest = crate::commit::view_transition_request::ViewTransitionRequest;
pub(crate) type LayerSelection = crate::cc::input::layer_selection_bound::LayerSelection;
pub(crate) use super::property_tree_manager::{
    NewUniqueElementId, RootClipNode, RootEffectNode, RootEffectElementId, RootTransformNode,
};
pub(crate) use crate::runtime::paint::PaintTraceScope;
use crate::runtime::paint::CompositingReason;

// PaintChunk's invalid DOMNodeId (dom_node_id.h kInvalidDOMNodeId).
pub(crate) fn InvalidDomNodeId() -> DomNodeId {
    crate::commit::paint::NodeId(0)
}

// Source: platform/graphics/compositor_element_id.cc:51-56.
fn CompositorElementIdFromDomNodeId(id: DomNodeId) -> ElementId {
    assert!(id.0 >= 0);
    let ns = foundation::CompositorElementIdNamespace::kDOMNodeId as u64;
    ElementId::new(
        (((id.0 as u64) << foundation::compositor_element_id::kCompositorNamespaceBitCount) + ns)
            << foundation::compositor_element_id::kCompositorReservedBitCount,
    )
}

// Source: platform/graphics/compositor_element_id.cc:63-68.
fn IsScrollbarElementId(id: ElementId) -> bool {
    let ns = (id.GetInternalValue() >> foundation::compositor_element_id::kCompositorReservedBitCount)
        % foundation::CompositorElementIdNamespace::kMaxRepresentable;
    ns == foundation::CompositorElementIdNamespace::kVerticalScrollbar as u64
        || ns == foundation::CompositorElementIdNamespace::kHorizontalScrollbar as u64
}

// VLOG / DVLOG of the layer JSON (paint_artifact_compositor.cc:1390-1395,
// 1440-1445,1818-1826).
fn DebugVlogLayers(services: &MainPaintServices, event: &str, json: serde_json::Value) {
    services.Platform().Diagnostic(&format!("{event}: {json}"))
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1055-1104
// call arguments.
pub struct PaintArtifactCompositorContext<'a, 'c> {
    pub layer: &'a mut LayerContext<'c>,
    pub services: &'a MainPaintServices,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:44-56.
pub struct LayerListBuilder {
    list_valid_: bool,
    list_: Vec<LayerRef>,
    layer_ids_: HashSet<i32>,
}
impl Default for LayerListBuilder {
    fn default() -> Self {
        Self {
            list_valid_: true,
            list_: Vec::new(),
            layer_ids_: HashSet::new(),
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:57-103.
// Only source fields are stored; native client identity is the same allocation's
// weak vtable. No LayerContext, host reference, or cached layer bounds is held.
pub struct SynthesizedClip {
    rrect_is_local_: bool,
    path_: Option<PaintPath>,
    mask_effect_id_: ElementId,
    mask_isolation_id_: ElementId,
    layer_: Option<PictureLayerRef>,
    rrect_: SkRoundedRect,
    projection_: GfxTransform,
    identity_: PictureLayerClientWeak,
    destroyed_: bool,
}
impl SynthesizedClip {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:71-76.
    pub fn new() -> Arc<RwLock<Self>> {
        Arc::new_cyclic(|weak: &Weak<RwLock<Self>>| {
            let client: PictureLayerClientWeak = weak.clone();
            let isolation = NewUniqueElementId();
            let effect = NewUniqueElementId();
            RwLock::new(Self {
                projection_: GfxTransform::default(),
                rrect_: Default::default(),
                layer_: None,
                mask_isolation_id_: isolation,
                mask_effect_id_: effect,
                path_: None,
                rrect_is_local_: false,
                identity_: client,
                destroyed_: false,
            })
        })
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:77-80.
    pub fn Destroy(&mut self, c: &mut LayerContext<'_>) {
        assert!(!self.destroyed_);
        if let Some(layer) = &self.layer_ {
            layer.WithPictureLayer(c, |layer, c| layer.ClearClient(c));
        }
        self.destroyed_ = true;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:85-87.
    pub fn Layer(&self) -> Option<&PictureLayerRef> {
        self.layer_.as_ref()
    }
    pub fn GetMaskIsolationId(&self) -> ElementId {
        self.mask_isolation_id_
    }
    pub fn GetMaskEffectId(&self) -> ElementId {
        self.mask_effect_id_
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:979-1026.
    pub fn UpdateLayer(
        &mut self,
        clip: &ClipPaintPropertyNode,
        transform: &TransformPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) {
        if self.layer_.is_none() {
            let layer = PictureLayer::Create(Some(self.identity_.clone()), c);
            layer.LayerRef().SetIsDrawable(true, c);
            layer.LayerRef().SetHitTestable(true, c);
            self.layer_ = Some(layer);
        }
        let layer = self.layer_.as_ref().unwrap();
        layer.WithPictureLayer(c, |layer, _| {
            assert!(
                layer
                    .client()
                    .is_some_and(|client| client.ptr_eq(&self.identity_))
            )
        });
        let path = clip.ClipPath();
        let paint_clip_rect = clip.PaintClipRect();
        let mut new_rrect = crate::commit::skia_region::MakeSkRoundedRect(&paint_clip_rect);
        let mut layer_rect = ToEnclosingRect(paint_clip_rect.rect);
        let mut new_projection =
            GeometryMapper::<GeometryMapperContext>::SourceToDestinationProjection(
                &clip.LocalTransformSpaceUnalias(),
                transform,
            );
        layer_rect = ToEnclosingRect(::paint_artifact::geometry_mapper_source::traits::FloatClipRectTransform::MapRect(
            &new_projection,
            RectF::from(layer_rect),
        ));
        let mut offset = Vector2dF::new(layer_rect.x as f32, layer_rect.y as f32);
        let mut bounds = layer_rect.size();
        AdjustMaskLayerGeometry(transform, &mut offset, &mut bounds);
        crate::commit::property_tree_services::PropertyTreeTransform::PostTranslate(
            &mut new_projection,
            Vector2dF::new(-offset.x(), -offset.y()),
        );
        let needs_display;
        if path.is_none() && new_projection.IsIdentityOr2dTranslation() {
            crate::commit::skia_region::OffsetSkRoundedRect(
                &mut new_rrect,
                new_projection.To2dTranslation(),
            );
            needs_display = !self.rrect_is_local_ || new_rrect != self.rrect_;
            self.projection_ = GfxTransform::default();
            self.rrect_is_local_ = true;
        } else {
            needs_display = self.rrect_is_local_
                || new_rrect != self.rrect_
                || new_projection != self.projection_
                || !paint_artifact::property_cell::with_access(|a| {
                    clip.node().ClipPathEquals(a, self.path_.as_ref())
                });
            self.projection_ = new_projection;
            self.rrect_is_local_ = false;
        }
        if needs_display {
            layer.LayerRef().SetNeedsDisplay(c);
        }
        layer.LayerRef().SetOffsetToTransformParent(offset, c);
        layer.LayerRef().SetBounds(bounds, c);
        self.rrect_ = new_rrect;
        self.path_ = path;
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:89-92;
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1027-1054.
impl<'c> ContentLayerClient<ContentDisplayItemList, LayerContext<'c>> for SynthesizedClip {
    fn PaintContentsToDisplayList(
        &mut self,
        c: &mut LayerContext<'c>,
    ) -> Option<Arc<ContentDisplayItemList>> {
        let mut list = c.Services().CreateDisplayItemList();
        // cc::PaintFlags flags; flags.setAntiAlias(true);
        let mut flags = rp::CpuPaintFlags::<SkRegion>::default();
        flags.setAntiAlias(true);
        list.StartPaint();
        if self.rrect_is_local_ {
            list.push(rp::CpuPaintOp::DrawRRect(
                crate::commit::skia_region::SkRoundedRectValue(&self.rrect_),
                flags,
            ));
        } else {
            list.push(rp::CpuPaintOp::Save);
            if self.projection_.IsIdentityOr2dTranslation() {
                let t = self.projection_.To2dTranslation();
                list.push(rp::CpuPaintOp::Translate(t.x(), t.y()));
            } else {
                list.push(rp::CpuPaintOp::Concat(self.projection_.clone()));
            }
            if let Some(path) = &self.path_ {
                list.push(rp::CpuPaintOp::ClipPath {
                    path: Arc::new(rp::CpuClipPath::FromPaintPath(path)),
                    difference: false,
                    antialias: true,
                });
            }
            list.push(rp::CpuPaintOp::DrawRRect(
                crate::commit::skia_region::SkRoundedRectValue(&self.rrect_),
                flags,
            ));
            list.push(rp::CpuPaintOp::Restore);
        }
        let bounds = *self
            .layer_
            .as_ref()
            .expect("source layer")
            .LayerRef()
            .bounds(c);
        list.EndPaintOfUnpaired(Rect::new(0, 0, bounds.width(), bounds.height()));
        list.Finalize();
        Some(Arc::new(list))
    }
    fn FillsBoundsCompletely(&self) -> bool {
        false
    }
}
impl Drop for SynthesizedClip {
    fn drop(&mut self) {
        assert!(
            self.destroyed_,
            "native synthesized client ClearClient requires live finalization"
        );
    }
}
/// Native unique_ptr<SynthesizedClip> points at this one resident allocation;
/// PictureLayer receives only its nonowning dyn Weak interface.
pub struct SynthesizedClipRef(Arc<RwLock<SynthesizedClip>>);
impl SynthesizedClipRef {
    pub fn new() -> Self {
        Self(SynthesizedClip::new())
    }
    pub fn LayerRef(&self) -> Option<LayerRef> {
        self.0
            .read()
            .unwrap()
            .Layer()
            .map(|layer| layer.LayerRef().clone())
    }
    pub fn GetMaskIsolationId(&self) -> ElementId {
        self.0.read().unwrap().GetMaskIsolationId()
    }
    pub fn GetMaskEffectId(&self) -> ElementId {
        self.0.read().unwrap().GetMaskEffectId()
    }
    pub fn UpdateLayer(
        &mut self,
        clip: &ClipPaintPropertyNode,
        transform: &TransformPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) {
        self.0.write().unwrap().UpdateLayer(clip, transform, c);
    }
    pub fn Release(self, c: &mut LayerContext<'_>) {
        self.0.write().unwrap().Destroy(c);
        drop(self);
    }
}impl LayerListBuilder {
    /// The default builder with room reserved for `layers` entries.
    pub fn WithCapacity(layers: usize) -> Self {
        Self {
            list_valid_: true,
            list_: Vec::with_capacity(layers),
            layer_ids_: HashSet::with_capacity(layers),
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1803-1811.
    pub fn Add(&mut self, layer: LayerRef) {
        debug_assert!(self.list_valid_);
        if self.layer_ids_.insert(layer.id()) {
            self.list_.push(layer);
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1812-1817.
    pub fn Finalize(&mut self) -> Vec<LayerRef> {
        debug_assert!(self.list_valid_);
        self.list_valid_ = false;
        std::mem::take(&mut self.list_)
    }
}

use super::{content_layer_client_impl::CanvasStateRead, pending_layer::PendingLayer};
use super::pending_layer::LcdTextPreference;
use crate::runtime::paint::{
    ArtifactClientDebugName, ArtifactPaintChunk, ArtifactPaintChunkCount, ChunkBackgroundColor,
    ChunkBounds, ChunkHasText, ChunkHitTestOpaqueness, ChunkIdToString, ChunkOpaqueRect,
    ChunkPropertiesUnalias, ChunkSameRawProperties, ChunkSameRawTransform,
    ChunkTextKnownToBeOnOpaqueBackground, ChunkUnaliasedClip, ChunkUnaliasedEffect,
    ChunkUnaliasedTransform, DisplayItemsForChunk,
};
use crate::cc::layers::layer::Layer;
use std::collections::HashMap;

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:120-130.
pub struct ViewportProperties {
    pub overscroll_elasticity_transform: Option<TransformPaintPropertyNode>,
    pub page_scale: Option<TransformPaintPropertyNode>,
    pub inner_scroll_translation: Option<TransformPaintPropertyNode>,
    pub outer_clip: Option<ClipPaintPropertyNode>,
    pub outer_scroll_translation: Option<TransformPaintPropertyNode>,
}
impl Default for ViewportProperties {
    fn default() -> Self {
        Self {
            overscroll_elasticity_transform: None,
            page_scale: None,
            inner_scroll_translation: None,
            outer_clip: None,
            outer_scroll_translation: None,
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:131-158.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UpdateType {
    kNone,
    kRasterInducingScroll,
    kRepaint,
    kFull,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:276-293.
pub struct SynthesizedClipEntry {
    pub clip_key: ClipPaintPropertyNode,
    pub synthesized_clip: SynthesizedClipRef,
    pub in_use: bool,
    pub transform_key: TransformPaintPropertyNode,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:368-381.
#[derive(Default)]
struct ScrollTranslationInfo {
    is_composited: bool,
    force_main_thread_repaint: bool,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:104-119.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:122-127.
// The native GC Trace visits these actual four resident collections. Rust
// fields/retained Paint handles own those same roots directly; no visitor,
// copied owner graph, or second runtime collection is created.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:288-291.
// SynthesizedClipEntry's GC edges are its two retained native node handles.
// Reverse native owning-member order. All layer/client/PendingLayer instances
// are canonical resident owners, while node keys are native Paint handles.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:344-367.
pub struct PaintArtifactCompositor {
    range_dependent_scrolls_: HashSet<ScrollPaintPropertyNode>,
    painted_scroll_translations_: HashMap<TransformPaintPropertyNode, ScrollTranslationInfo>,
    get_canvas_snapshot_callback_: Option<CanvasSnapshotCallback>,
    canvas_child_layer_map_: HashMap<DomNodeId, usize>,
    pending_layers_: Vec<PendingLayer>,
    synthesized_clip_cache_: Vec<SynthesizedClipEntry>,
    root_layer_: Option<LayerRef>,
    device_pixel_ratio_: f32,
    lcd_text_preference_: LcdTextPreference,
    previous_update_for_testing_: UpdateType,
    needs_update_: UpdateType,
    should_always_update_on_scroll_: bool,
    layer_debug_info_enabled_: bool,
    tracks_raster_invalidations_: bool,
    scroll_callbacks_: std::sync::Weak<crate::runtime::pac_scroll::PacScrollCallbacks>,
    // Source: paint_artifact_compositor.cc:58 (`static int
    // g_s_property_tree_sequence_number = 1;`), advanced once per full
    // Update (:1378). Chromium's file static serves every PAC of the
    // renderer's single main thread; Rechrom Page domains share no mutable
    // state and may run on different threads, so each PAC owns the counter.
    // A paint property node belongs to the one PAC of its document, so the
    // cc node ids it caches per sequence number keep Chromium's meaning.
    property_tree_sequence_number_: i32,
}
impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:113-128.
    pub fn new(
        scroll_callbacks: std::sync::Weak<crate::runtime::pac_scroll::PacScrollCallbacks>,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) -> Self {
        let tracks = services.Platform().VlogIsOn(3);
        let root = Layer::Create(c.Services());
        Self {
            scroll_callbacks_: scroll_callbacks,
            tracks_raster_invalidations_: tracks,
            layer_debug_info_enabled_: false,
            should_always_update_on_scroll_: false,
            needs_update_: UpdateType::kFull,
            previous_update_for_testing_: UpdateType::kNone,
            lcd_text_preference_: LcdTextPreference::kIgnored,
            device_pixel_ratio_: 1.0,
            root_layer_: Some(root),
            synthesized_clip_cache_: Vec::new(),
            pending_layers_: Vec::new(),
            canvas_child_layer_map_: HashMap::new(),
            get_canvas_snapshot_callback_: None,
            painted_scroll_translations_: HashMap::new(),
            range_dependent_scrolls_: HashSet::new(),
            property_tree_sequence_number_: 1,
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:159-179.
    pub fn SetNeedsUpdate(&mut self) {
        self.SetNeedsUpdateInternal(UpdateType::kFull);
    }
    pub fn SetNeedsUpdateForRasterInducingScroll(&mut self) {
        self.SetNeedsUpdateInternal(UpdateType::kRasterInducingScroll);
    }
    pub fn NeedsUpdate(&self) -> UpdateType {
        self.needs_update_
    }
    pub fn ClearNeedsUpdateForTesting(&mut self) {
        self.needs_update_ = UpdateType::kNone;
    }
    pub fn PreviousUpdateForTesting(&self) -> UpdateType {
        self.previous_update_for_testing_
    }
    pub fn ClearPreviousUpdateForTesting(&mut self) {
        self.previous_update_for_testing_ = UpdateType::kNone;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:219-221.
    pub fn RootLayer(&self) -> Option<&LayerRef> {
        self.root_layer_.as_ref()
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:224-229.
    pub fn SetGetCanvasSnapshotCallback(&mut self, callback: Option<CanvasSnapshotCallback>) {
        self.get_canvas_snapshot_callback_ = callback;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:272-275.
    pub fn ShouldAlwaysUpdateOnScroll(&self) -> bool {
        self.should_always_update_on_scroll_
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:129-136.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:222-223.
    pub fn SetTracksRasterInvalidations(
        &mut self,
        track: bool,
        services: &MainPaintServices,
    ) {
        self.tracks_raster_invalidations_ = track || services.Platform().VlogIsOn(3);
        for pending in &self.pending_layers_ {
            if let Some(client) = pending.GetContentLayerClient() {
                client
                    .GetRasterInvalidator()
                    .SetTracksRasterInvalidations(track);
            }
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:137-141.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:230-230.
    pub fn HasCanvasChildPaintRecord(&self, child: DomNodeId) -> bool {
        self.canvas_child_layer_map_.contains_key(&child)
    }
    /// Read the original retained child index; no display-list or DOM scan.
    pub fn CanvasChildIds(&self) -> impl Iterator<Item = DomNodeId> + '_ {
        self.canvas_child_layer_map_.keys().copied()
    }
    pub fn GetCanvasChildPaintRecordReadLease(
        &self,
        child: DomNodeId,
        c: &LayerContext<'_>,
    ) -> Option<super::content_layer_client_impl::CanvasChildPaintRecordReadLease> {
        let index = *self.canvas_child_layer_map_.get(&child)?;
        self.pending_layers_[index].GetCanvasChildPaintRecordReadLease(c)
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:165-174.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:233-235.
    pub fn GetCanvasChildPaintState(&self, child: DomNodeId) -> Option<CanvasStateRead<'_>> {
        let index = self.canvas_child_layer_map_.get(&child)?;
        self.pending_layers_[*index].canvas_child_paint_state()
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:175-178.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:236-239.
    pub fn WillBeRemovedFromFrame(&self, c: &mut LayerContext<'_>) {
        self.root_layer_
            .as_ref()
            .expect("source root layer")
            .RemoveAllChildren(c);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:179-187.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:251-251.
    pub fn SetLCDTextPreference(&mut self, preference: LcdTextPreference) {
        if self.lcd_text_preference_ == preference {
            return;
        }
        self.SetNeedsUpdate();
        self.lcd_text_preference_ = preference;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:188-195.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:252-253.
    pub fn SetDevicePixelRatio(&mut self, ratio: f32) {
        if self.device_pixel_ratio_ == ratio {
            return;
        }
        self.SetNeedsUpdate();
        self.device_pixel_ratio_ = ratio;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:633-645.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:294-296.
    fn SetNeedsUpdateInternal(&mut self, update: UpdateType) {
        if (update == UpdateType::kRasterInducingScroll
            && self.needs_update_ == UpdateType::kRepaint)
            || (update == UpdateType::kRepaint
                && self.needs_update_ == UpdateType::kRasterInducingScroll)
        {
            self.needs_update_ = UpdateType::kFull;
        } else {
            self.needs_update_ = self.needs_update_.max(update);
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:82-112.
struct OldPendingLayerMatcher {
    next_index_: usize,
    pending_layers_: Vec<PendingLayer>,
}
impl OldPendingLayerMatcher {
    fn new(pending_layers: Vec<PendingLayer>) -> Self {
        Self {
            next_index_: 0,
            pending_layers_: pending_layers,
        }
    }
    fn Find(&mut self, new_layer: &PendingLayer) -> Option<&mut PendingLayer> {
        let access = ::paint::artifact::artifact_access();
        let trace = { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DIAG_LAYER_MATCH").is_some()) };
        if self.pending_layers_.is_empty() {
            if trace {
                eprintln!(
                    "layer-match new={} result=no-old-layers",
                    ChunkIdToString(new_layer.FirstPaintChunk(&access))
                );
            }
            return None;
        }
        if !new_layer.FirstPaintChunk(&access).CanMatchOldChunk() {
            if trace {
                eprintln!(
                    "layer-match new={} result=new-chunk-cannot-match",
                    ChunkIdToString(new_layer.FirstPaintChunk(&access))
                );
            }
            return None;
        }
        let mut index = self.next_index_;
        loop {
            let next = (index + 1) % self.pending_layers_.len();
            let matches = new_layer.Matches(&self.pending_layers_[index]);
            if trace {
                eprintln!(
                    "layer-match new={} new-own={} old-index={} old={} old-own={} matches={}",
                    ChunkIdToString(new_layer.FirstPaintChunk(&access)),
                    new_layer.ChunkRequiresOwnLayer(),
                    index,
                    ChunkIdToString(self.pending_layers_[index].FirstPaintChunk(&access)),
                    self.pending_layers_[index].ChunkRequiresOwnLayer(),
                    matches
                );
            }
            if matches {
                self.next_index_ = next;
                return Some(&mut self.pending_layers_[index]);
            }
            index = next;
            if index == self.next_index_ {
                break;
            }
        }
        None
    }
    fn ReleaseClients(&mut self, c: &mut LayerContext<'_>) {
        for pending in &mut self.pending_layers_ {
            pending.ReleaseContentLayerClient(c);
        }
    }
}

use super::pending_layer::CompositingType;
use super::paint_chunks_to_cc_layer::{
    hit_test_data, layer_selection_data, region_capture_data, scroll_translation,
    touch_action_rects, tracked_element_rects, wheel_event_rects, IsResizerScrollHitTest,
    IsScrollbarHitTest,
};
use crate::runtime::paint::{
    ArtifactDisplayItemType, DisplayItemForeignLayerBorrow, DisplayItemGetType,
    DisplayItemIsForeignLayer, DisplayItemIsScrollbar, DisplayItemScrollTranslation,
};

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:415-441
// (the inputs ChunkCompositingType tests, in source order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ChunkCompositingInput {
    scroll_hit_test_requires_compositing: bool,
    has_single_display_item: bool,
    single_item_is_foreign_layer: bool,
    single_item_is_scrollbar: bool,
    scrollbar_has_scroll_translation: bool,
    raster_inducing_scroll_enabled: bool,
    scrollbar_scroll_requires_compositing: bool,
}

fn ChooseChunkCompositingType(input: ChunkCompositingInput) -> CompositingType {
    if input.scroll_hit_test_requires_compositing {
        return CompositingType::kScrollHitTestLayer;
    }
    if !input.has_single_display_item {
        return CompositingType::kOther;
    }
    if input.single_item_is_foreign_layer {
        return CompositingType::kForeignLayer;
    }
    if input.single_item_is_scrollbar
        && input.scrollbar_has_scroll_translation
        && (input.raster_inducing_scroll_enabled || input.scrollbar_scroll_requires_compositing)
    {
        return CompositingType::kScrollbarLayer;
    }
    CompositingType::kOther
}

// Rust borrow-only view used by the owner and its stack-scoped manager client.
// Every reference points to the same source field; no state or map is copied.
struct CompositingScrollState<'a> {
    needs_update: &'a UpdateType,
    lcd: &'a LcdTextPreference,
    painted: &'a HashMap<TransformPaintPropertyNode, ScrollTranslationInfo>,
    services: &'a MainPaintServices,
}
impl CompositingScrollState<'_> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:251-282.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:315-316.
    fn NeedsCompositedScrolling(&self, translation: &TransformPaintPropertyNode) -> bool {
        debug_assert!(*self.needs_update == UpdateType::kFull);
        debug_assert!(translation.ScrollNode().is_some());
        if translation.HasDirectCompositingReasons() {
            return true;
        }
        if let Some(info) = self.painted.get(translation) {
            return info.is_composited;
        }
        if self.services.features.canvas_draw_element
            && translation.ScrollNode().unwrap().CompositedScrollingNotPreferred()
        {
            return false;
        }
        *self.lcd != LcdTextPreference::kStronglyPreferred
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:283-290.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:317-319.
    fn ShouldForceMainThreadRepaint(&self, translation: &TransformPaintPropertyNode) -> bool {
        debug_assert!(!self.NeedsCompositedScrolling(translation));
        self.painted
            .get(translation)
            .is_some_and(|info| info.force_main_thread_repaint)
    }
}
impl PaintArtifactCompositor {
    fn ScrollState<'a>(
        &'a self,
        services: &'a MainPaintServices,
    ) -> CompositingScrollState<'a> {
        CompositingScrollState {
            needs_update: &self.needs_update_,
            lcd: &self.lcd_text_preference_,
            painted: &self.painted_scroll_translations_,
            services,
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:239-250.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:301-303.
    fn ScrollTranslationStateForLayer(pending: &PendingLayer) -> TransformPaintPropertyNode {
        if pending.GetCompositingType() == CompositingType::kScrollHitTestLayer {
            return pending.ScrollTranslationForScrollHitTestLayer();
        }
        pending
            .GetPropertyTreeState()
            .TransformNode()
            .ScrollTranslationState()
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:291-341.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:320-322.
    fn ComputeNeedsCompositedScrolling(&self, artifact: &PaintArtifact, cursor: usize) -> bool {
        let access = ::paint::artifact::artifact_access();
        let chunk = ArtifactPaintChunk(artifact, &access, cursor)
            .expect("source current PaintChunk");
        debug_assert!(hit_test_data(chunk).is_some());
        debug_assert!(
            scroll_translation(hit_test_data(chunk).unwrap()).is_some()
        );
        debug_assert!((chunk.size() as usize) == 0);
        let translation = scroll_translation(hit_test_data(chunk).unwrap()).unwrap();
        debug_assert!(translation.ScrollNode().is_some());
        if translation.HasDirectCompositingReasons() {
            return true;
        }
        let scroll = translation.ScrollNode().unwrap();
        if !scroll.UserScrollable() {
            return false;
        }
        if scroll.CompositedScrollingNotPreferred() {
            return false;
        }
        if scroll.CompositedScrollingPreferred() {
            return true;
        }
        if self.lcd_text_preference_ != LcdTextPreference::kStronglyPreferred {
            return true;
        }
        for index in cursor + 1..ArtifactPaintChunkCount(artifact) {
            let next = ArtifactPaintChunk(artifact, &access, index).unwrap();
            if ChunkSameRawTransform(next, chunk) {
                continue;
            }
            return ChunkUnaliasedTransform(next) == translation
                && Some(ChunkUnaliasedClip(next))
                    == scroll.OverflowClipNode()
                && ChunkUnaliasedEffect(next) == ChunkUnaliasedEffect(chunk)
                && crate::runtime::paint::ChunkOpaqueRect(next)
                    .Contains(scroll.ContentsRect());
        }
        true
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:342-414.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:323-325.
    fn UpdatePaintedScrollTranslationsBeforeLayerization(
        &mut self,
        artifact: &PaintArtifact,
        cursor: usize,
        services: &MainPaintServices,
    ) {
        let access = ::paint::artifact::artifact_access();
        let chunk = ArtifactPaintChunk(artifact, &access, cursor).unwrap();
        let hit = hit_test_data(chunk);
        if let Some(translation) = hit
            .and_then(scroll_translation)
        {
            let composited = self.ComputeNeedsCompositedScrolling(artifact, cursor);
            match self.painted_scroll_translations_.entry(translation) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(ScrollTranslationInfo {
                        is_composited: composited,
                        force_main_thread_repaint: false,
                    });
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    if composited {
                        entry.get_mut().is_composited = true;
                        entry.get_mut().force_main_thread_repaint = false;
                    } else {
                        assert!(!entry.get().is_composited);
                    }
                }
            }
        }
        if services.features.raster_inducing_scroll
            && (hit.is_some_and(|hit| {
                touch_action_rects(hit).next().is_some()
                    || wheel_event_rects(hit).next().is_some()
                    || IsScrollbarHitTest(chunk)
                    || IsResizerScrollHitTest(chunk)
            }) || region_capture_data(chunk).is_some()
                || tracked_element_rects(chunk).is_some()
                || layer_selection_data(chunk).is_some())
        {
            let transform = ChunkPropertiesUnalias(chunk).TransformNode();
            let composited_ancestor = transform.NearestDirectlyCompositedAncestor();
            let mut translation = Some(transform.NearestScrollTranslationNode());
            while let Some(node) = translation {
                if node.NearestDirectlyCompositedAncestor() != composited_ancestor {
                    break;
                }
                match self.painted_scroll_translations_.entry(node.clone()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(ScrollTranslationInfo {
                            is_composited: false,
                            force_main_thread_repaint: true,
                        });
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry) => {
                        if entry.get().is_composited || entry.get().force_main_thread_repaint {
                            break;
                        }
                        entry.get_mut().force_main_thread_repaint = true;
                    }
                }
                translation = node.ParentScrollTranslationNode();
            }
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:415-441.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:326-328.
    fn ChunkCompositingType(
        &self,
        artifact: &PaintArtifact,
        chunk: &PaintChunk,
        services: &MainPaintServices,
    ) -> CompositingType {
        let access = ::paint::artifact::artifact_access();
        let scroll_hit_test_requires_compositing = hit_test_data(chunk)
            .and_then(scroll_translation)
            .map(|translation| {
                self.ScrollState(services)
                    .NeedsCompositedScrolling(&translation)
            })
            .unwrap_or(false);
        if scroll_hit_test_requires_compositing {
            return ChooseChunkCompositingType(
                ChunkCompositingInput {
                    scroll_hit_test_requires_compositing: true,
                    ..Default::default()
                },
            );
        }
        let mut input = ChunkCompositingInput {
            has_single_display_item: (chunk.size() as usize) == 1,
            ..Default::default()
        };
        if input.has_single_display_item {
            let item = &DisplayItemsForChunk(&access, artifact, chunk)[0];
            input.single_item_is_foreign_layer = DisplayItemIsForeignLayer(item);
            if input.single_item_is_foreign_layer {
                return ChooseChunkCompositingType(input);
            }
            input.single_item_is_scrollbar = DisplayItemIsScrollbar(item);
            if input.single_item_is_scrollbar {
                input.raster_inducing_scroll_enabled = services.features.raster_inducing_scroll;
                if let Some(translation) = DisplayItemScrollTranslation(item) {
                    input.scrollbar_has_scroll_translation = true;
                    input.scrollbar_scroll_requires_compositing = self
                        .ScrollState(services)
                        .NeedsCompositedScrolling(&translation);
                }
            }
        }
        let result = ChooseChunkCompositingType(input);
        if result == CompositingType::kScrollbarLayer {
            assert!(
                !ChunkPropertiesUnalias(chunk).EffectNode()
                    .IsInDrawableCanvasSubtree()
            );
        }
        result
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:442-447.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:329-330.
    fn AddRangeDependentScroll(&mut self, state: &PropertyTreeState) {
        self.range_dependent_scrolls_.insert(
            state
                .TransformNode()
                .NearestScrollTranslationNode()
                .ScrollNode()
                .expect("source scroll node"),
        );
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:448-459.
fn ForeignLayer(
    chunk: &PaintChunk,
    artifact: &PaintArtifact,
) -> Option<crate::cc::layers::layer::LayerBorrow> {
    let access = ::paint::artifact::artifact_access();
    if (chunk.size() as usize) != 1 {
        return None;
    }
    let item = &DisplayItemsForChunk(&access, artifact, chunk)[0];
    if DisplayItemIsForeignLayer(item) {
        Some(DisplayItemForeignLayerBorrow(item))
    } else {
        None
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:460-467.
// `node` and `parent` are each node's (pointer, ToJSON) pair.
fn DescribePaintPropertyNode(node: (String, String), parent: Option<(String, String)>) -> String {
    let (parent_pointer, parent_json) =
        parent.unwrap_or_else(|| (format!("{:p}", std::ptr::null::<()>()), String::new()));
    format!(
        "Parent {} : ({}) \n Self {} : ({})",
        parent_pointer, parent_json, node.0, node.1
    )
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:468-515.
fn DumpWithDifferingPaintPropertiesIncluded(
    previous: &PaintChunk,
    repainted: &PaintChunk,
    services: &MainPaintServices,
) {
    let transform = |node: TransformPaintPropertyNode| {
        DescribePaintPropertyNode(
            (node.DebugPointer(), node.DebugJSONString()),
            node.UnaliasedParent().map(|p| (p.DebugPointer(), p.DebugJSONString())),
        )
    };
    let clip = |node: ClipPaintPropertyNode| {
        DescribePaintPropertyNode(
            (node.DebugPointer(), node.DebugJSONString()),
            node.UnaliasedParent().map(|p| (p.DebugPointer(), p.DebugJSONString())),
        )
    };
    let effect = |node: EffectPaintPropertyNode| {
        DescribePaintPropertyNode(
            (node.DebugPointer(), node.DebugJSONString()),
            node.UnaliasedParent().map(|p| (p.DebugPointer(), p.DebugJSONString())),
        )
    };
    let platform = services.Platform();
    let _previous_transform = platform.CrashKey(
        "PrevTransform",
        "prev_tf_property_state",
        transform(ChunkUnaliasedTransform(previous)),
    );
    let _previous_clip = platform.CrashKey("PrevClip", "json", clip(ChunkUnaliasedClip(previous)));
    let _previous_effect =
        platform.CrashKey("PrevEffect", "json", effect(ChunkUnaliasedEffect(previous)));
    let _repainted_transform = platform.CrashKey(
        "RepaintTransform",
        "json",
        transform(ChunkUnaliasedTransform(repainted)),
    );
    let _repainted_clip =
        platform.CrashKey("RepaintClip", "json", clip(ChunkUnaliasedClip(repainted)));
    let _repainted_effect =
        platform.CrashKey("RepaintEffect", "json", effect(ChunkUnaliasedEffect(repainted)));
    let _chunk_id = platform.CrashKey("ChunkId", "id", ChunkIdToString(previous));
    platform.DumpWithoutCrashing();
    debug_assert!(
        false,
        "Paint Property Tree State differs for Paint Chunk: Missing call to PaintArtifactCompositor::SetNeedsUpdate?"
    );
}

/// Which condition of NeedsFullUpdateAfterPaintingChunk
/// (paint_artifact_compositor.cc:520-616) decided the update, in source order.
/// The discriminant is the attribution value of the
/// Compositor.Layerize.RepaintNeedsFullUpdate trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepaintLayerizationDecision {
    ReuseLayerization,
    ChunkIdentityChanged,
    BoundsChanged,
    ForeignLayerChanged,
    OpaqueRectChanged,
    OpaqueTextStateChanged,
    BackgroundTransparencyChanged,
    TextPresenceChanged,
    DrawsContentChanged,
    SolidColorStateChanged,
    HitTestOpaquenessChanged,
    RawPropertiesChanged,
}

impl RepaintLayerizationDecision {
    const fn NeedsFullUpdate(self) -> bool {
        !matches!(self, Self::ReuseLayerization)
    }
    const fn RawPropertiesDiffer(self) -> bool {
        matches!(self, Self::RawPropertiesChanged)
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:516-616.
fn NeedsFullUpdateAfterPaintingChunk(
    previous: &PaintChunk,
    previous_artifact: &PaintArtifact,
    repainted: &PaintChunk,
    repainted_artifact: &PaintArtifact,
    services: &MainPaintServices,
) -> RepaintLayerizationDecision {
    use RepaintLayerizationDecision::*;
    if repainted.Matches(previous) && repainted.is_moved_from_cached_subsequence {
        debug_assert_eq!(
            ToEnclosingRect(ChunkBounds(previous)),
            ToEnclosingRect(ChunkBounds(repainted))
        );
        debug_assert_eq!(previous.DrawsContent(), repainted.DrawsContent());
        debug_assert_eq!(ChunkOpaqueRect(previous), ChunkOpaqueRect(repainted));
        debug_assert_eq!(
            ChunkTextKnownToBeOnOpaqueBackground(previous),
            ChunkTextKnownToBeOnOpaqueBackground(repainted)
        );
        debug_assert_eq!(ChunkHasText(previous), ChunkHasText(repainted));
    }
    let raw_properties_equal = || ChunkSameRawProperties(previous, repainted);
    let transparent = ::compositor_values::color4f::Color4f::default();
    let decision = if !repainted.Matches(previous) {
        ChunkIdentityChanged
    } else if repainted.is_moved_from_cached_subsequence {
        if raw_properties_equal() {
            ReuseLayerization
        } else {
            RawPropertiesChanged
        }
    } else if ToEnclosingRect(ChunkBounds(previous)) != ToEnclosingRect(ChunkBounds(repainted)) {
        BoundsChanged
    } else if ForeignLayer(previous, previous_artifact)
        != ForeignLayer(repainted, repainted_artifact)
    {
        ForeignLayerChanged
    } else if ChunkOpaqueRect(previous) != ChunkOpaqueRect(repainted) {
        OpaqueRectChanged
    } else if ChunkTextKnownToBeOnOpaqueBackground(previous)
        != ChunkTextKnownToBeOnOpaqueBackground(repainted)
    {
        OpaqueTextStateChanged
    } else if (ChunkBackgroundColor(previous).color == transparent)
        != (ChunkBackgroundColor(repainted).color == transparent)
    {
        BackgroundTransparencyChanged
    } else if ChunkHasText(previous) != ChunkHasText(repainted) {
        TextPresenceChanged
    } else if previous.DrawsContent() != repainted.DrawsContent() {
        DrawsContentChanged
    } else if ChunkBackgroundColor(previous).is_solid_color
        != ChunkBackgroundColor(repainted).is_solid_color
    {
        SolidColorStateChanged
    } else if ChunkHitTestOpaqueness(previous) != ChunkHitTestOpaqueness(repainted) {
        HitTestOpaquenessChanged
    } else if !raw_properties_equal() {
        RawPropertiesChanged
    } else {
        ReuseLayerization
    };
    if decision.RawPropertiesDiffer() {
        DumpWithDifferingPaintPropertiesIncluded(previous, repainted, services);
    }
    decision
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:617-629.
fn GetPropertyTreeStateForPaint(
    state: &PropertyTreeState,
) -> PropertyTreeState {
    let mut result = state.clone();
    let effect = state.EffectNode();
    if effect.HasCanvasChildState() {
        result.SetClipNode(effect.CanvasChildContentClip());
        result.SetEffectNode(effect.CanvasChildContentEffect());
        result.SetTransformNode(effect.CanvasChildContentTransform());
    }
    result
}
impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:646-671.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:164-165.
    pub fn SetNeedsUpdateAfterRepaint(
        &mut self,
        previous: &PaintArtifact,
        repainted: &PaintArtifact,
        services: &MainPaintServices,
    ) {
        let access = ::paint::artifact::artifact_access();
        if self.needs_update_ == UpdateType::kFull {
            return;
        }
        if ArtifactPaintChunkCount(previous) != ArtifactPaintChunkCount(repainted) {
            browser_tracing::instant(
                "compositor.layerize",
                "Compositor.Layerize.RepaintNeedsFullUpdate",
                &[
                    ("previous_chunks", ArtifactPaintChunkCount(previous) as f64),
                    ("repainted_chunks", ArtifactPaintChunkCount(repainted) as f64),
                ],
            );
            self.SetNeedsUpdate();
            return;
        }
        for index in 0..ArtifactPaintChunkCount(previous) {
            let decision = NeedsFullUpdateAfterPaintingChunk(
                ArtifactPaintChunk(previous, &access, index).unwrap(),
                previous,
                ArtifactPaintChunk(repainted, &access, index).unwrap(),
                repainted,
                services,
            );
            if decision.NeedsFullUpdate() {
                // Attribution only: which chunk and which condition of
                // paint_artifact_compositor.cc:520-616 forced the full update
                // (RepaintLayerizationDecision discriminant, e.g. 2 =
                // BoundsChanged).
                browser_tracing::instant(
                    "compositor.layerize",
                    "Compositor.Layerize.RepaintNeedsFullUpdate",
                    &[("chunk", index as f64), ("decision", decision as u8 as f64)],
                );
                self.SetNeedsUpdate();
                return;
            }
        }
        self.SetNeedsUpdateInternal(UpdateType::kRepaint);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:672-682.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:254-257.
    pub fn HasComposited(&self, element: ElementId, c: &LayerContext<'_>) -> bool {
        debug_assert!(
            self.needs_update_ == UpdateType::kNone,
            "only after an update"
        );
        let host = self
            .root_layer_
            .as_ref()
            .expect("source root layer")
            .host_id()
            .expect("source attached host");
        c.Host(host).property_trees().HasElement(element)
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:683-745.
// The source stack object borrows the resident compositor and immutable artifact.
// Arc only retains that same artifact allocation for PendingLayer's native owner.
struct Layerizer<'a> {
    layer_merge_distance_limit_: usize,
    compositor_: &'a mut PaintArtifactCompositor,
    artifact_: Arc<PaintArtifact>,
    chunk_cursor_: usize,
    pending_layers_: Vec<PendingLayer>,
    merged_sticky_transforms_: Vec<TransformPaintPropertyNode>,
    directly_composited_transforms_: HashSet<TransformPaintPropertyNode>,
    services: &'a MainPaintServices,
}

// Layerization counters of the Compositor.Layerize.TraverseEffectGroups trace
// (moved from the deleted compositor_layerize crate).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerizeStats {
    pub input_chunks: usize,
    pub output_layers: usize,
    pub own_layer_chunks: usize,
    pub decomposited_effects: usize,
    pub effect_decomposition_rejections: usize,
    pub scroll_range_dependent_upcasts: usize,
    pub merge_attempts: usize,
    pub merged_layers: usize,
    pub overlap_barriers: usize,
    pub max_merge_search_depth: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct EffectDecompositionOutcome {
    decomposed: bool,
    rejected: bool,
    scroll_range_dependent_upcasts: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MergeSearchStats {
    attempts: usize,
    merged: bool,
    overlap_barrier: bool,
    max_search_depth: usize,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:759-835
// (the early exits of DecompositeEffect, in source order).
fn CheckEffectDecompositionBase(
    layer_matches_effect: bool,
    layer_requires_own_backing: bool,
    effect_has_direct_compositing_reason: bool,
) -> bool {
    layer_matches_effect && !layer_requires_own_backing && !effect_has_direct_compositing_reason
}

fn CheckBlendModeDecomposition(
    has_non_source_over_blend: bool,
    previous_sibling_count: usize,
    first_sibling_draws_content: bool,
    previous_sibling_draws_content: bool,
    previous_sibling_can_merge: bool,
) -> bool {
    if !has_non_source_over_blend || previous_sibling_count == 0 {
        return true;
    }
    if previous_sibling_count > 2 {
        return false;
    }
    if previous_sibling_count == 2 && first_sibling_draws_content {
        return false;
    }
    if previous_sibling_draws_content && !previous_sibling_can_merge {
        return false;
    }
    true
}

impl<'a> Layerizer<'a> {
    fn new(
        compositor: &'a mut PaintArtifactCompositor,
        artifact: Arc<PaintArtifact>,
        reserve_capacity: usize,
        services: &'a MainPaintServices,
    ) -> Self {
        let limit = services.features.layer_merge_distance_limit;
        Self {
            layer_merge_distance_limit_: usize::try_from(limit).unwrap_or(0),
            compositor_: compositor,
            artifact_: artifact,
            chunk_cursor_: 0,
            pending_layers_: Vec::with_capacity(reserve_capacity),
            merged_sticky_transforms_: Vec::new(),
            directly_composited_transforms_: HashSet::new(),
            services,
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:759-835.
    fn DecompositeEffect(
        &mut self,
        parent_effect: &EffectPaintPropertyNode,
        first_layer_in_parent_group_index: usize,
        effect: &EffectPaintPropertyNode,
        layer_index: usize,
    ) -> EffectDecompositionOutcome {
        debug_assert_eq!(layer_index, self.pending_layers_.len() - 1);
        let layer = &self.pending_layers_[layer_index];
        if !CheckEffectDecompositionBase(
            layer.GetPropertyTreeState().EffectNode() == *effect,
            layer.ChunkRequiresOwnLayer(),
            effect.HasDirectCompositingReasons(),
        ) {
            return EffectDecompositionOutcome {
                rejected: true,
                ..Default::default()
            };
        }
        let group_state = PropertyTreeState::new(
            effect.LocalTransformSpaceUnalias(),
            effect
                .OutputClip()
                .unwrap_or_else(|| layer.GetPropertyTreeState().ClipNode()),
            effect.clone(),
        );
        let scroll = self.compositor_.ScrollState(self.services);
        let mut is_composited_scroll =
            |t: &TransformPaintPropertyNode| scroll.NeedsCompositedScrolling(t);
        let Some(mut upcast_result) = group_state.CanUpcastWith(
            &layer.GetPropertyTreeState(),
            self.services.features.merge_fixed_layers,
            self.services.features.merge_sticky_layers,
            &mut is_composited_scroll,
        ) else {
            return EffectDecompositionOutcome {
                rejected: true,
                ..Default::default()
            };
        };
        let mut scroll_range_dependent_upcasts = 0;
        if upcast_result.scroll_range_dependent {
            scroll_range_dependent_upcasts = 1;
            self.compositor_
                .AddRangeDependentScroll(&upcast_result.upcasted_state);
        }
        upcast_result
            .upcasted_state
            .SetEffectNode(parent_effect.clone());
        let has_non_source_over_blend =
            effect.BlendMode() != crate::commit::property_types::BlendMode::kSrcOver;
        let previous_sibling_count = layer_index - first_layer_in_parent_group_index;
        let first_sibling_draws_content = previous_sibling_count == 2
            && self.pending_layers_[first_layer_in_parent_group_index].DrawsContent();
        let previous_sibling_draws_content = has_non_source_over_blend
            && (1..=2).contains(&previous_sibling_count)
            && self.pending_layers_[layer_index - 1].DrawsContent();
        let previous_sibling_can_merge = if previous_sibling_draws_content {
            let previous_sibling = &self.pending_layers_[layer_index - 1];
            let layer = &self.pending_layers_[layer_index];
            let scroll = self.compositor_.ScrollState(self.services);
            let mut is_composited_scroll =
                |t: &TransformPaintPropertyNode| scroll.NeedsCompositedScrolling(t);
            previous_sibling.CanMergeWithDecompositedBlendMode(
                layer,
                &upcast_result.upcasted_state,
                self.services.features.merge_fixed_layers,
                self.services.features.merge_sticky_layers,
                &mut is_composited_scroll,
                self.services,
            )
        } else {
            true
        };
        if !CheckBlendModeDecomposition(
            has_non_source_over_blend,
            previous_sibling_count,
            first_sibling_draws_content,
            previous_sibling_draws_content,
            previous_sibling_can_merge,
        ) {
            return EffectDecompositionOutcome {
                rejected: true,
                scroll_range_dependent_upcasts,
                ..Default::default()
            };
        }
        self.pending_layers_[layer_index].Upcast(&upcast_result.upcasted_state, self.services);
        EffectDecompositionOutcome {
            decomposed: true,
            scroll_range_dependent_upcasts,
            ..Default::default()
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:966-978.
    fn Layerize(mut self) -> (Vec<PendingLayer>, Vec<TransformPaintPropertyNode>, LayerizeStats) {
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.TraverseEffectGroups",
        );
        let mut stats = LayerizeStats::default();
        let root = RootEffectNode();
        self.LayerizeGroup(&root, InvalidDomNodeId(), false, &mut stats);
        debug_assert_eq!(self.chunk_cursor_, ArtifactPaintChunkCount(&self.artifact_));
        stats.output_layers = self.pending_layers_.len();
        trace.set("input_chunks", stats.input_chunks as f64);
        trace.set("output_layers", stats.output_layers as f64);
        trace.set("own_layer_chunks", stats.own_layer_chunks as f64);
        trace.set("decomposited_effects", stats.decomposited_effects as f64);
        trace.set(
            "effect_decomposition_rejections",
            stats.effect_decomposition_rejections as f64,
        );
        trace.set(
            "scroll_range_dependent_upcasts",
            stats.scroll_range_dependent_upcasts as f64,
        );
        trace.set("merge_attempts", stats.merge_attempts as f64);
        trace.set("merged_layers", stats.merged_layers as f64);
        trace.set("overlap_barriers", stats.overlap_barriers as f64);
        trace.set("max_merge_search_depth", stats.max_merge_search_depth as f64);
        drop(trace);
        // Source dependency: third_party/blink/renderer/platform/wtf/vector.h:1678-1684.
        if self.pending_layers_.len() * 2 < self.pending_layers_.capacity() {
            self.pending_layers_
                .shrink_to(self.pending_layers_.len() + self.pending_layers_.len() / 4 + 1);
        }
        stats.output_layers = self.pending_layers_.len();
        (self.pending_layers_, self.merged_sticky_transforms_, stats)
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:836-965.
    fn LayerizeGroup(
        &mut self,
        current_group: &EffectPaintPropertyNode,
        mut canvas_child_id: DomNodeId,
        force_draws_content: bool,
        stats: &mut LayerizeStats,
    ) {
        let group_canvas_child = current_group.CanvasChildId();
        if group_canvas_child != InvalidDomNodeId() {
            canvas_child_id = group_canvas_child;
        }
        let first_layer_in_current_group = self.pending_layers_.len();
        while self.chunk_cursor_ != ArtifactPaintChunkCount(&self.artifact_) {
            let chunk_index = self.chunk_cursor_;
            let chunk_effect = {
                let access = ::paint::artifact::artifact_access();
                ChunkUnaliasedEffect(ArtifactPaintChunk(&self.artifact_, &access, chunk_index).unwrap())
            };
            if chunk_effect == *current_group {
                self.compositor_.UpdatePaintedScrollTranslationsBeforeLayerization(
                    &self.artifact_,
                    chunk_index,
                    self.services,
                );
                self.PushPendingLayer(chunk_index, canvas_child_id);
                self.chunk_cursor_ += 1;
                stats.input_chunks += 1;
                if self.pending_layers_.last().unwrap().ChunkRequiresOwnLayer() {
                    stats.own_layer_chunks += 1;
                    continue;
                }
            } else {
                let Some(subgroup) = StrictUnaliasedChildOfAlongPath(current_group, &chunk_effect)
                else {
                    break;
                };
                let first_layer_in_subgroup = self.pending_layers_.len();
                let subgroup_force_draws_content = force_draws_content || subgroup.DrawsContent();
                self.LayerizeGroup(&subgroup, canvas_child_id, subgroup_force_draws_content, stats);
                if first_layer_in_subgroup != self.pending_layers_.len().wrapping_sub(1) {
                    continue;
                }
                let outcome = self.DecompositeEffect(
                    current_group,
                    first_layer_in_current_group,
                    &subgroup,
                    first_layer_in_subgroup,
                );
                stats.effect_decomposition_rejections += usize::from(outcome.rejected);
                stats.scroll_range_dependent_upcasts += outcome.scroll_range_dependent_upcasts;
                if !outcome.decomposed {
                    continue;
                }
                stats.decomposited_effects += 1;
            }

            debug_assert!(!self.pending_layers_.last().unwrap().ChunkRequiresOwnLayer());
            debug_assert!(
                self.pending_layers_.last().unwrap().GetPropertyTreeState().EffectNode()
                    == *current_group
            );
            if force_draws_content {
                self.pending_layers_.last_mut().unwrap().ForceDrawsContent();
            }
            if let Some(transform) = self
                .pending_layers_
                .last()
                .unwrap()
                .GetPropertyTreeState()
                .TransformNode()
                .NearestDirectlyCompositedAncestor()
            {
                let participates_in_merge = (self.services.features.merge_fixed_layers
                    && transform.RequiresCompositingForFixedPositionOnly())
                    || (self.services.features.merge_sticky_layers
                        && transform.RequiresCompositingForStickyPositionOnly());
                if !participates_in_merge && self.directly_composited_transforms_.insert(transform)
                {
                    continue;
                }
            }

            let merge = self.SearchMergeCandidate(first_layer_in_current_group);
            stats.merge_attempts += merge.attempts;
            stats.merged_layers += usize::from(merge.merged);
            stats.overlap_barriers += usize::from(merge.overlap_barrier);
            stats.max_merge_search_depth = stats.max_merge_search_depth.max(merge.max_search_depth);
        }
    }

    fn PushPendingLayer(&mut self, index: usize, canvas_child_id: DomNodeId) {
        let access = ::paint::artifact::artifact_access();
        let compositing_type = self.compositor_.ChunkCompositingType(
            &self.artifact_,
            ArtifactPaintChunk(&self.artifact_, &access, index).unwrap(),
            self.services,
        );
        self.pending_layers_.push(PendingLayer::new(
            self.artifact_.clone(),
            index,
            canvas_child_id,
            compositing_type,
            self.services,
        ));
        if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DIAG_WILL_CHANGE").is_some()) } {
            let pending = self.pending_layers_.last().unwrap();
            let transform = pending.GetPropertyTreeState().TransformNode();
            let direct = transform.NearestDirectlyCompositedAncestor();
            eprintln!(
                "will-change-layerize chunk={} bounds={:?} transform-direct={} nearest-direct={} compositing={:?}",
                ChunkIdToString(pending.FirstPaintChunk(&access)),
                pending.BoundsForTesting(),
                transform.HasDirectCompositingReasons(),
                direct.is_some(),
                compositing_type,
            );
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:910-955.
    // Searches nearest-first for a merge target. A failed merge that overlaps is
    // a hard barrier: layers behind it cannot be considered without reordering.
    fn SearchMergeCandidate(&mut self, first_layer_in_group: usize) -> MergeSearchStats {
        let new_index = self.pending_layers_.len() - 1;
        let merge_limit = self.layer_merge_distance_limit_;
        let composited_transform = self
            .pending_layers_
            .last()
            .unwrap()
            .GetPropertyTreeState()
            .TransformNode()
            .NearestDirectlyCompositedAncestor();
        let lcd_text_preference = self.compositor_.lcd_text_preference_;
        let device_pixel_ratio = self.compositor_.device_pixel_ratio_;
        let services = self.services;
        let mut range_dependent_states = Vec::new();
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.SearchMergeCandidate",
        );
        let mut stats = MergeSearchStats::default();
        {
            let scroll = self.compositor_.ScrollState(services);
            let mut is_composited_scroll =
                |t: &TransformPaintPropertyNode| scroll.NeedsCompositedScrolling(t);
            let pending_layers = &mut self.pending_layers_;
            let mut remaining = merge_limit;
            let mut next_exclusive = new_index;
            while remaining != 0 && next_exclusive > first_layer_in_group {
                next_exclusive -= 1;
                remaining -= 1;
                let candidate_index = next_exclusive;
                stats.attempts += 1;
                stats.max_search_depth = stats.max_search_depth.max(new_index - candidate_index);
                // TryMergeCandidate.
                let (merged, record_sticky, range_state) = {
                    let (previous, last) = pending_layers.split_at_mut(new_index);
                    let candidate_layer = &mut previous[candidate_index];
                    let new_layer = &mut last[0];
                    let merge_result = candidate_layer.Merge(
                        new_layer,
                        lcd_text_preference,
                        device_pixel_ratio,
                        &mut is_composited_scroll,
                        services,
                    );
                    if merge_result.merged {
                        let record_sticky =
                            composited_transform.as_ref().is_some_and(|transform| {
                                transform.RequiresCompositingForStickyPositionOnly()
                                    && candidate_layer
                                        .GetPropertyTreeState()
                                        .TransformNode()
                                        .NearestDirectlyCompositedAncestor()
                                        .as_ref()
                                        != Some(transform)
                            });
                        let range_state = merge_result
                            .scroll_range_dependent
                            .then(|| candidate_layer.GetPropertyTreeState());
                        (true, record_sticky, range_state)
                    } else {
                        (false, false, None)
                    }
                };
                if merged {
                    if record_sticky {
                        self.merged_sticky_transforms_
                            .push(composited_transform.clone().unwrap());
                    }
                    pending_layers.pop();
                    if let Some(state) = range_state {
                        range_dependent_states.push(state);
                    }
                    stats.merged = true;
                    break;
                }
                if pending_layers[new_index].MightOverlap(&pending_layers[candidate_index], services)
                {
                    pending_layers.last_mut().unwrap().SetCompositingTypeToOverlap();
                    stats.overlap_barrier = true;
                    break;
                }
            }
        }
        trace.set("attempts", stats.attempts as f64);
        trace.set("merged", usize::from(stats.merged) as f64);
        trace.set("overlap_barrier", usize::from(stats.overlap_barrier) as f64);
        trace.set("max_search_depth", stats.max_search_depth as f64);
        drop(trace);
        for state in range_dependent_states {
            self.compositor_.AddRangeDependentScroll(&state);
        }
        stats
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:746-758.
fn StrictUnaliasedChildOfAlongPath(
    ancestor: &EffectPaintPropertyNode,
    node: &EffectPaintPropertyNode,
) -> Option<EffectPaintPropertyNode> {
    let mut current = Some(node.clone());
    while let Some(value) = current {
        let next = value.UnaliasedParent();
        if next.as_ref() == Some(ancestor) {
            return Some(value);
        }
        current = next;
    }
    None
}
use super::property_tree_manager::PropertyTreeManager;
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1055-1104.
// This one source body is shared by the owner entry point and the manager's
// call-scoped client, borrowing only the native fields needed at this call.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:304-314.
fn CreateOrReuseSynthesizedClipLayer<'a>(
    cache: &'a mut Vec<SynthesizedClipEntry>,
    root: &LayerRef,
    layer_debug_info_enabled: bool,
    should_always_update_on_scroll: &mut bool,
    clip: &ClipPaintPropertyNode,
    transform: &TransformPaintPropertyNode,
    needs_layer: bool,
    mask_isolation_id: &mut ElementId,
    mask_effect_id: &mut ElementId,
    c: &mut LayerContext<'_>,
) -> &'a mut SynthesizedClipRef {
    let entry_index = cache.iter().position(|entry| {
        entry.clip_key == *clip && !entry.in_use && entry.transform_key == *transform
    });
    let index = entry_index.unwrap_or_else(|| {
        cache.push(SynthesizedClipEntry {
            clip_key: clip.clone(),
            synthesized_clip: SynthesizedClipRef::new(),
            in_use: false,
            transform_key: transform.clone(),
        });
        cache.len() - 1
    });
    let entry = &mut cache[index];
    entry.in_use = true;
    let synthesized_clip = &mut entry.synthesized_clip;
    if needs_layer {
        synthesized_clip.UpdateLayer(clip, transform, c);
        let layer = synthesized_clip
            .LayerRef()
            .expect("source materialized mask layer");
        layer.SetLayerTreeHost(root.host_id(), c);
        if layer_debug_info_enabled && layer.debug_info(c).is_none() {
            layer.SetDebugName("Synthesized Clip".into(), c);
        }
    }
    if !*should_always_update_on_scroll {
        let clip_transform = clip.LocalTransformSpaceUnalias();
        if clip_transform != *transform
            && clip_transform.PropertyTreeNearestScrollTranslationNode()
                != transform.PropertyTreeNearestScrollTranslationNode()
        {
            *should_always_update_on_scroll = true;
        }
    }
    *mask_isolation_id = synthesized_clip.GetMaskIsolationId();
    *mask_effect_id = synthesized_clip.GetMaskEffectId();
    synthesized_clip
}
// Stack-scoped split of native PropertyTreeManagerClient's PAC receiver. It
// stores field borrows, never another compositor owner or LayerContext.
pub(crate) struct PropertyTreeManagerClientFacade<'a> {
    cache: &'a mut Vec<SynthesizedClipEntry>,
    root: &'a LayerRef,
    layer_debug_info_enabled: bool,
    should_always_update_on_scroll: &'a mut bool,
    needs_update: &'a UpdateType,
    lcd: &'a LcdTextPreference,
    painted_mut: Option<&'a mut HashMap<TransformPaintPropertyNode, ScrollTranslationInfo>>,
    painted_shared: Option<&'a HashMap<TransformPaintPropertyNode, ScrollTranslationInfo>>,
    services: &'a MainPaintServices,
}
impl<'a> PropertyTreeManagerClientFacade<'a> {
    pub(crate) fn Painted(&self) -> &HashMap<TransformPaintPropertyNode, ScrollTranslationInfo> {
        if let Some(value) = self.painted_shared {
            value
        } else {
            self.painted_mut
                .as_deref()
                .expect("source viewport write phase")
        }
    }
    // Native writes finish with viewport registration. Narrow the unique
    // borrow of this same resident map to shared references for the source
    // iteration and synchronous client queries; no map/value is copied.
    pub(crate) fn FinishViewportWrites(&mut self) -> &'a HashMap<TransformPaintPropertyNode, ScrollTranslationInfo> {
        let value: &'a HashMap<TransformPaintPropertyNode, ScrollTranslationInfo> = self
            .painted_mut
            .take()
            .expect("finish native viewport writes once");
        self.painted_shared = Some(value);
        value
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:42-57
// (PropertyTreeManagerClient, implemented by PaintArtifactCompositor).
impl PropertyTreeManagerClientFacade<'_> {
    pub(crate) fn CreateOrReuseSynthesizedClipLayer(
        &mut self,
        clip: &ClipPaintPropertyNode,
        transform: &TransformPaintPropertyNode,
        needs_layer: bool,
        mask_isolation_id: &mut ElementId,
        mask_effect_id: &mut ElementId,
        c: &mut LayerContext<'_>,
    ) -> &mut SynthesizedClipRef {
        CreateOrReuseSynthesizedClipLayer(
            self.cache,
            self.root,
            self.layer_debug_info_enabled,
            self.should_always_update_on_scroll,
            clip,
            transform,
            needs_layer,
            mask_isolation_id,
            mask_effect_id,
            c,
        )
    }
    pub(crate) fn NeedsCompositedScrolling(&self, node: &TransformPaintPropertyNode) -> bool {
        CompositingScrollState {
            needs_update: self.needs_update,
            lcd: self.lcd,
            painted: self.Painted(),
            services: self.services,
        }
        .NeedsCompositedScrolling(node)
    }
    pub(crate) fn ShouldForceMainThreadRepaint(&self, node: &TransformPaintPropertyNode) -> bool {
        CompositingScrollState {
            needs_update: self.needs_update,
            lcd: self.lcd,
            painted: self.Painted(),
            services: self.services,
        }
        .ShouldForceMainThreadRepaint(node)
    }
}
impl PaintArtifactCompositor {
    pub fn CreateOrReuseSynthesizedClipLayer(
        &mut self,
        clip: &ClipPaintPropertyNode,
        transform: &TransformPaintPropertyNode,
        needs_layer: bool,
        mask_isolation_id: &mut ElementId,
        mask_effect_id: &mut ElementId,
        c: &mut LayerContext<'_>,
    ) -> &mut SynthesizedClipRef {
        CreateOrReuseSynthesizedClipLayer(
            &mut self.synthesized_clip_cache_,
            self.root_layer_.as_ref().expect("source root"),
            self.layer_debug_info_enabled_,
            &mut self.should_always_update_on_scroll_,
            clip,
            transform,
            needs_layer,
            mask_isolation_id,
            mask_effect_id,
            c,
        )
    }
}

struct FullUpdateAdapter<
    'compositor,
    'viewport,
    'call,
    'layer,
    'host> {
    compositor: &'compositor mut PaintArtifactCompositor,
    artifact: Arc<PaintArtifact>,
    viewport: &'viewport ViewportProperties,
    scroll_translation_nodes: Vec<TransformPaintPropertyNode>,
    transition_requests: Vec<Box<ViewTransitionRequest>>,
    context: &'call mut PaintArtifactCompositorContext<'layer, 'host>,
    update_trace: Option<PaintTraceScope>,
    old_size: usize,
    old_matcher: Option<OldPendingLayerMatcher>,
    merged_sticky_transforms: Vec<TransformPaintPropertyNode>,
}

impl FullUpdateAdapter<'_, '_, '_, '_, '_> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1153-1396.
    // The phases of PaintArtifactCompositor::Update in source order, each
    // under its own Compositor.Layerize.FullUpdate.* trace span.
    fn Run(&mut self) {
        fn RunPhase<T>(name: &'static str, run: impl FnOnce() -> T) -> T {
            let _trace = browser_tracing::span("compositor.layerize", name);
            run()
        }
        let mut trace =
            browser_tracing::span("compositor.layerize", "Compositor.Layerize.FullUpdate");
        self.validate_full_update();
        self.begin_update_trace();
        if !self.has_attached_host() {
            trace.set("attached_to_host", 0.0);
            return;
        }
        RunPhase("Compositor.Layerize.FullUpdate.InstallInputs", || {
            self.install_requests_callbacks_and_sequence()
        });
        let old_layers = RunPhase("Compositor.Layerize.FullUpdate.Prepare", || {
            self.prepare_layerization()
        });
        let layerized_layers = RunPhase("Compositor.Layerize.FullUpdate.Layerize", || {
            self.layerize_pending_layers()
        });
        let committed_layers = RunPhase("Compositor.Layerize.FullUpdate.BuildPropertyTrees", || {
            self.build_and_commit_property_trees()
        });
        RunPhase("Compositor.Layerize.FullUpdate.FinishState", || {
            self.finish_update_state()
        });
        let cleared_paint_chunks = RunPhase(
            "Compositor.Layerize.FullUpdate.ClearPropertyChanges",
            || self.clear_paint_property_change_markers(),
        );
        self.debug_log_result();
        RunPhase("Compositor.Layerize.FullUpdate.ReleaseOldLayers", || {
            self.release_old_layer_clients()
        });
        trace.set("old_layers", old_layers as f64);
        trace.set("layerized_layers", layerized_layers as f64);
        trace.set("committed_layers", committed_layers as f64);
        trace.set("paint_chunks", cleared_paint_chunks as f64);
    }
    fn validate_full_update(&self) {
        debug_assert!(self.compositor.needs_update_ == UpdateType::kFull);
        debug_assert!(self.compositor.root_layer_.is_some());
    }

    fn begin_update_trace(&mut self) {
        self.update_trace = Some(self.context.services.Platform().BeginPacUpdateTrace());
    }

    fn has_attached_host(&self) -> bool {
        self.compositor
            .root_layer_
            .as_ref()
            .expect("source root")
            .host_id()
            .is_some()
    }

    fn install_requests_callbacks_and_sequence(&mut self) {
        let host = self
            .compositor
            .root_layer_
            .as_ref()
            .expect("source root")
            .host_id()
            .expect("source attached host");
        for request in std::mem::take(&mut self.transition_requests) {
            self.context
                .layer
                .HostMut(host)
                .AddViewTransitionRequest(request);
        }
        {
            let (scroll_tree, _, state) = self
                .context
                .layer
                .HostMut(host)
                .property_trees_mut()
                .scroll_tree_with_context();
            scroll_tree.SetScrollCallbacks(self.compositor.scroll_callbacks_.clone(), state);
        }
        self.compositor
            .root_layer_
            .as_ref()
            .unwrap()
            .set_property_tree_sequence_number(
                self.compositor.property_tree_sequence_number_,
                self.context.layer,
            );
    }

    fn prepare_layerization(&mut self) -> usize {
        self.old_size = self.compositor.pending_layers_.len();
        self.old_matcher = Some(OldPendingLayerMatcher::new(std::mem::take(
            &mut self.compositor.pending_layers_,
        )));
        self.compositor.canvas_child_layer_map_.clear();
        assert!(self.compositor.painted_scroll_translations_.is_empty());
        self.compositor.range_dependent_scrolls_.clear();
        self.compositor.should_always_update_on_scroll_ = false;
        self.old_size
    }

    fn layerize_pending_layers(&mut self) -> usize {
        let access = ::paint::artifact::artifact_access();
        let (pending, merged_sticky_transforms, _) = Layerizer::new(
            self.compositor,
            self.artifact.clone(),
            self.old_size,
            self.context.services,
        )
        .Layerize();
        self.compositor.pending_layers_ = pending;
        self.merged_sticky_transforms = merged_sticky_transforms;
        if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DIAG_WILL_CHANGE").is_some()) } {
            for (index, pending) in self.compositor.pending_layers_.iter().enumerate() {
                let transform = pending.GetPropertyTreeState().TransformNode();
                eprintln!(
                    "will-change-final-before-decompose index={} first={} chunks={} bounds={:?} offset={:?} draws={} transform-direct={} nearest-direct={}",
                    index,
                    ChunkIdToString(pending.FirstPaintChunk(&access)),
                    pending.Chunks().len(),
                    pending.BoundsForTesting(),
                    pending.OffsetOfDecompositedTransforms(),
                    pending.DrawsContent(),
                    transform.HasDirectCompositingReasons(),
                    transform.NearestDirectlyCompositedAncestor().is_some(),
                );
            }
        }
        PendingLayer::DecompositeTransforms(&mut self.compositor.pending_layers_);
        if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DIAG_WILL_CHANGE").is_some()) } {
            for (index, pending) in self.compositor.pending_layers_.iter().enumerate() {
                let transform = pending.GetPropertyTreeState().TransformNode();
                eprintln!(
                    "will-change-final-after-decompose index={} first={} chunks={} bounds={:?} offset={:?} transform-direct={} nearest-direct={}",
                    index,
                    ChunkIdToString(pending.FirstPaintChunk(&access)),
                    pending.Chunks().len(),
                    pending.BoundsForTesting(),
                    pending.OffsetOfDecompositedTransforms(),
                    transform.HasDirectCompositingReasons(),
                    transform.NearestDirectlyCompositedAncestor().is_some(),
                );
            }
        }
        self.compositor.pending_layers_.len()
    }

    fn build_and_commit_property_trees(&mut self) -> usize {
        // Sub-phase attribution of paint_artifact_compositor.cc:385-520
        // (PropertyTreeManager setup, per-layer UpdateCompositedLayer and cc
        // node assignment, Finalize, layer list). Spans only; no work moves.
        let setup_trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.BuildPropertyTrees.Setup",
        );
        let host = self
            .compositor
            .root_layer_
            .as_ref()
            .expect("source root")
            .host_id()
            .expect("source attached host");
        let property_tree_sequence_number = self.compositor.property_tree_sequence_number_;
        let compositor = &mut *self.compositor;
        let old_matcher = self.old_matcher.as_mut().expect("prepared old layers");
        // Each pending layer adds one cc layer (synthesized clip mask layers
        // add more); size the builder for them instead of growing its list
        // and id set from empty on every update.
        let mut builder = LayerListBuilder::WithCapacity(compositor.pending_layers_.len());
        let root = compositor.root_layer_.as_ref().unwrap();
        let mut client = PropertyTreeManagerClientFacade {
            cache: &mut compositor.synthesized_clip_cache_,
            root,
            layer_debug_info_enabled: compositor.layer_debug_info_enabled_,
            should_always_update_on_scroll: &mut compositor.should_always_update_on_scroll_,
            needs_update: &compositor.needs_update_,
            lcd: &compositor.lcd_text_preference_,
            painted_mut: Some(&mut compositor.painted_scroll_translations_),
            painted_shared: None,
            services: self.context.services,
        };
        let scale = self.context.layer.Host(host).device_scale_factor();
        let viewport_rect = self.context.layer.Host(host).device_viewport_rect();
        let mut manager = PropertyTreeManager::new(
            &mut client,
            host,
            root,
            &mut builder,
            self.context.layer,
            property_tree_sequence_number,
            scale,
            viewport_rect,
            RootEffectElementId(),
        );
        UpdateCompositorViewportProperties(self.viewport, &mut manager, host);
        for entry in manager.ClientMutable().cache.iter_mut() {
            entry.in_use = false;
        }
        for node in &self.scroll_translation_nodes {
            manager.EnsureCompositorScrollNode(node);
        }
        let painted = manager.ClientMutable().FinishViewportWrites();
        for node in painted.keys() {
            manager.EnsureCompositorScrollAndTransformNode(node);
        }
        drop(setup_trace);
        let report_metrics = self.context.services.Platform().ShouldRecordSubsampledMetric(0.01);
        let mut fixed_count = 0;
        let mut merged_fixed_count = 0;
        let mut sticky_count = 0;
        let mut merged_sticky_count = 0;
        let mut selection = crate::cc::input::layer_selection_bound::LayerSelection::default();
        let mut layers_having_text = HashSet::new();
        let mut layers_having_video = HashSet::new();
        for (index, pending) in compositor.pending_layers_.iter_mut().enumerate() {
            let state = pending.GetPropertyTreeState();
            let state_for_paint = GetPropertyTreeStateForPaint(&state);
            let mut update_trace = browser_tracing::span(
                "compositor.layerize",
                "Compositor.Layerize.BuildPropertyTrees.UpdateCompositedLayer",
            );
            update_trace.set("index", index as f64);
            update_trace.set("chunks", pending.Chunks().len() as f64);
            let old = old_matcher.Find(pending);
            update_trace.set("matched_old", old.is_some() as u8 as f64);
            pending.UpdateCompositedLayer(
                old,
                state_for_paint,
                &mut selection,
                compositor.tracks_raster_invalidations_,
                Some(host),
                manager.LayerContextMutable(),
                self.context.services,
            );
            drop(update_trace);
            let _assign_trace = browser_tracing::span(
                "compositor.layerize",
                "Compositor.Layerize.BuildPropertyTrees.AssignNodes",
            );
            let layer = pending.CcLayer();
            if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DIAG_STACKING").is_some()) } {
                eprintln!(
                    "pending-layer index={} cc_layer={} {:?}",
                    index,
                    layer.id(),
                    pending.ToJSON()
                );
            }
            let clip = state.ClipNode();
            let effect = state.EffectNode();
            let transform = if effect.CanvasChildId() != InvalidDomNodeId() {
                effect.CanvasChildContentTransform()
            } else {
                state.TransformNode()
            };
            let transform_id = manager.EnsureCompositorTransformNode(&transform);
            let draws_content = layer.draws_content(manager.LayerContextMutable());
            let effect_id =
                manager.SwitchToEffectNodeWithSynthesizedClip(&effect, &clip, draws_content);
            let clip_id = manager.EnsureCompositorClipNode(&clip);
            if state.EffectRequiresCompositingForBackdropFilterMask()
                && effect.CcNodeId(property_tree_sequence_number) == effect_id
            {
                assert!(pending.GetContentLayerClient().is_some());
                let picture = layer
                    .clone()
                    .IntoPicture()
                    .ok()
                    .expect("source mask PictureLayer static_cast");
                picture.WithPictureLayer(manager.LayerContextMutable(), |picture, c| {
                    picture.SetIsBackdropFilterMask(true, c)
                });
                layer.SetElementId(
                    effect.GetCompositorElementId(),
                    manager.LayerContextMutable(),
                );
                let effect_tree = manager
                    .LayerContextMutable()
                    .HostMut(host)
                    .property_trees_mut()
                    .effect_tree_mutable();
                let parent = effect_tree.Node(effect_id).parent_id;
                if parent != crate::cc::trees::property_ids::kInvalidPropertyNodeId {
                    let node = effect_tree.MutableNode(parent);
                    if !crate::commit::property_types::FilterOperations::IsEmpty(
                        &node.backdrop_filters,
                    ) {
                        node.backdrop_mask_element_id = effect.GetCompositorElementId();
                    }
                }
            } else if pending.GetContentLayerClient().is_some()
                && !state.EffectRequiresCompositingForBackdropFilterMask()
            {
                let picture = layer
                    .clone()
                    .IntoPicture()
                    .ok()
                    .expect("source PictureLayer static_cast");
                picture.WithPictureLayer(manager.LayerContextMutable(), |picture, c| {
                    if picture.is_backdrop_filter_mask() {
                        picture.SetIsBackdropFilterMask(false, c);
                    }
                });
            }
            let scroll_id = manager.EnsureCompositorScrollAndTransformNode(
                &PaintArtifactCompositor::ScrollTranslationStateForLayer(pending),
            );
            manager.LayerListBuilderMutable().Add(layer.clone());
            if pending.HasText() {
                layers_having_text.insert(layer.id());
            }
            if pending.HasVideo() {
                layers_having_video.insert(layer.id());
            }
            let sequence = root.property_tree_sequence_number(manager.LayerContextMutable());
            layer.set_property_tree_sequence_number(sequence, manager.LayerContextMutable());
            layer.SetTransformTreeIndex(transform_id, manager.LayerContextMutable());
            layer.SetScrollTreeIndex(scroll_id, manager.LayerContextMutable());
            layer.SetClipTreeIndex(clip_id, manager.LayerContextMutable());
            layer.SetEffectTreeIndex(effect_id, manager.LayerContextMutable());
            layer.SetShouldCheckBackfaceVisibility(
                transform.IsBackfaceHidden(),
                manager.LayerContextMutable(),
            );
            if effect.CanvasChildId() != InvalidDomNodeId() {
                compositor
                    .canvas_child_layer_map_
                    .insert(effect.CanvasChildId(), index);
                layer.SetCanvasChildId(
                    CompositorElementIdFromDomNodeId(effect.CanvasChildId()),
                    manager.LayerContextMutable(),
                );
            } else {
                assert!(!effect.IsInDrawableCanvasSubtree());
            }
            if layer.subtree_property_changed(manager.LayerContextMutable()) {
                root.SetNeedsCommit(manager.LayerContextMutable());
            }
            if report_metrics {
                if transform.RequiresCompositingForFixedPosition() {
                    fixed_count += 1;
                    merged_fixed_count += pending.MergedAcrossCompositingBoundaryCount();
                }
                if transform.RequiresCompositingForStickyPosition() {
                    sticky_count += 1;
                    merged_sticky_count += pending.MergedAcrossCompositingBoundaryCount();
                }
            }
        }
        if report_metrics {
            self.context
                .services
                .Platform()
                .HistogramCounts100("Blink.Compositor.FixedLayerCount", fixed_count);
            self.context
                .services
                .Platform()
                .HistogramCounts100("Blink.Compositor.MergedFixedLayerCount", merged_fixed_count);
            self.context
                .services
                .Platform()
                .HistogramCounts100("Blink.Compositor.StickyLayerCount", sticky_count);
            self.context.services.Platform().HistogramCounts100(
                "Blink.Compositor.MergedStickyLayerCount",
                merged_sticky_count,
            );
        }
        manager
            .LayerContextMutable()
            .HostMut(host)
            .RegisterSelection(selection);
        let finalize_trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.BuildPropertyTrees.Finalize",
        );
        manager.Finalize();
        {
            let (client, c) = manager.ClientAndLayerContext();
            let mut index = 0;
            while index < client.cache.len() {
                if !client.cache[index].in_use {
                    client.cache.remove(index).synthesized_clip.Release(c);
                } else {
                    index += 1;
                }
            }
        }
        manager
            .LayerContextMutable()
            .HostMut(host)
            .property_trees_mut()
            .set_sequence_number(property_tree_sequence_number);
        drop(finalize_trace);
        let _layer_list_trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.BuildPropertyTrees.LayerList",
        );
        let layers = manager.LayerListBuilderMutable().Finalize();
        let committed_layers = layers.len();
        manager.UpdateConditionalRenderSurfaceReasons(
            &layers,
            &layers_having_text,
            &layers_having_video,
        );
        root.SetChildLayerList(layers, manager.LayerContextMutable());
        manager.EnsureCompositorNodesForAnchorPositionAdjustmentContainers(
            &self.scroll_translation_nodes,
        );
        manager.EnsureCompositorNodesForAnchorPositionAdjustmentContainers(
            &self.merged_sticky_transforms,
        );
        manager
            .LayerContextMutable()
            .HostMut(host)
            .property_trees_mut()
            .set_needs_rebuild(false);
        manager
            .LayerContextMutable()
            .HostMut(host)
            .property_trees_mut()
            .ResetCachedData();
        drop(manager);
        drop(client);
        committed_layers
    }

    fn finish_update_state(&mut self) {
        self.compositor.previous_update_for_testing_ = self.compositor.needs_update_;
        self.compositor
            .UpdateDebugInfo(self.context.layer, self.context.services);
        self.compositor.painted_scroll_translations_.clear();
        self.compositor.needs_update_ = UpdateType::kNone;
        self.compositor.property_tree_sequence_number_ += 1;
    }

    fn clear_paint_property_change_markers(&mut self) -> usize {
        let access = ::paint::artifact::artifact_access();
        let count = ArtifactPaintChunkCount(&self.artifact);
        for index in 0..count {
            let chunk = ArtifactPaintChunk(&self.artifact, &access, index).unwrap();
            ChunkPropertiesUnalias(chunk)
                .ClearChangedToRoot(self.compositor.property_tree_sequence_number_);
            if let Some(translation) = hit_test_data(chunk)
            .and_then(scroll_translation)
            {
                translation.ClearChangedToRoot(self.compositor.property_tree_sequence_number_);
            }
        }
        count
    }

    fn debug_log_result(&mut self) {
        if self.context.services.Platform().VlogIsOn(2) {
            DebugVlogLayers(self.context.services, 
                "PaintArtifactCompositor::Update() done",
                self.compositor.GetLayersAsJSON(
                    super::content_layer_client_impl::LayerTreeFlags(
                        if self.context.services.Platform().VlogIsOn(3) {
                            u32::MAX
                        } else {
                            0
                        },
                    ),
                    self.context.layer,
                    self.context.services,
                ),
            );
        }
    }

    fn release_old_layer_clients(&mut self) {
        self.old_matcher
            .as_mut()
            .expect("prepared old layers")
            .ReleaseClients(self.context.layer);
    }
}

impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1447-1457.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:336-337.
    pub fn CanDirectlyUpdateProperties(&self, c: &LayerContext<'_>) -> bool {
        if self.needs_update_ == UpdateType::kFull {
            return false;
        }
        self.root_layer_
            .as_ref()
            .and_then(|root| root.host_id())
            .is_some_and(|host| !c.Host(host).in_will_commit())
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1458-1469.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:197-197.
    pub fn DirectlyUpdateCompositedOpacityValue(
        &self,
        effect: &EffectPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) -> bool {
        debug_assert!(effect.HasDirectCompositingReasons());
        if self.CanDirectlyUpdateProperties(c) {
            return PropertyTreeManager::DirectlyUpdateCompositedOpacityValue(
                c.HostMut(self.root_layer_.as_ref().unwrap().host_id().unwrap()),
                effect,
            );
        }
        false
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1470-1478.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:198-198.
    pub fn DirectlyUpdateScrollOffsetTransform(
        &self,
        transform: &TransformPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) -> bool {
        if self.CanDirectlyUpdateProperties(c) {
            return PropertyTreeManager::DirectlyUpdateScrollOffsetTransform(
                self.root_layer_.as_ref().unwrap().host_id().unwrap(),
                transform,
                c,
            );
        }
        false
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1479-1495.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:199-199.
    pub fn DirectlyUpdateTransform(
        &self,
        transform: &TransformPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) -> bool {
        debug_assert!(transform.HasDirectCompositingReasons());
        debug_assert!(transform.HasActiveTransformAnimation());
        if self.CanDirectlyUpdateProperties(c) {
            return PropertyTreeManager::DirectlyUpdateTransform(
                c.HostMut(self.root_layer_.as_ref().unwrap().host_id().unwrap()),
                transform,
            );
        }
        false
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1496-1507.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:200-200.
    pub fn DirectlyUpdatePageScaleTransform(
        &self,
        transform: &TransformPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) -> bool {
        debug_assert!(transform.HasDirectCompositingReasons());
        if self.CanDirectlyUpdateProperties(c) {
            return PropertyTreeManager::DirectlyUpdatePageScaleTransform(
                c.HostMut(self.root_layer_.as_ref().unwrap().host_id().unwrap()),
                transform,
            );
        }
        false
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1508-1519.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:201-202.
    pub fn DirectlyUpdateScrollingContentsCullRect(
        &self,
        scroll: &ScrollPaintPropertyNode,
        c: &mut LayerContext<'_>,
    ) -> bool {
        let scrolling_contents_cull_rect_enabled =
            c.Services().ScrollingContentsCullRectOnScrollNodeEnabled();
        assert!(scrolling_contents_cull_rect_enabled);
        if self.CanDirectlyUpdateProperties(c) && !self.range_dependent_scrolls_.contains(scroll) {
            PropertyTreeManager::DirectlyUpdateScrollingContentsCullRect(
                c.HostMut(self.root_layer_.as_ref().unwrap().host_id().unwrap()),
                scroll,
                scrolling_contents_cull_rect_enabled,
            );
            return true;
        }
        false
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1520-1534.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:203-208.
    pub fn DirectlySetScrollOffset(
        &self,
        element_id: ElementId,
        offset: &crate::commit::geometry::PointF,
        c: &mut LayerContext<'_>,
    ) -> bool {
        let Some(host) = self.root_layer_.as_ref().and_then(|root| root.host_id()) else {
            return false;
        };
        if c.Host(host).in_will_commit() {
            return false;
        }
        if c.Host(host)
            .property_trees()
            .scroll_tree()
            .FindNodeFromElementId(element_id)
            .is_none()
        {
            return false;
        }
        PropertyTreeManager::DirectlySetScrollOffset(host, element_id, offset, c);
        true
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1535-1547.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:209-210.
    pub fn DropCompositorScrollDeltaNextCommit(
        &self,
        element_id: ElementId,
        c: &mut LayerContext<'_>,
    ) {
        let Some(host) = self.root_layer_.as_ref().and_then(|root| root.host_id()) else {
            return;
        };
        if c.Host(host)
            .property_trees()
            .scroll_tree()
            .FindNodeFromElementId(element_id)
            .is_none()
        {
            return;
        }
        PropertyTreeManager::DropCompositorScrollDeltaNextCommit(c.HostMut(host), element_id);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1548-1558.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:211-215.
    pub fn GetMainThreadRepaintReasons(
        &self,
        scroll: &ScrollPaintPropertyNode,
        c: &LayerContext<'_>,
    ) -> crate::cc::input::main_thread_scrolling_reason::MainThreadRepaintReasons {
        let root = self.root_layer_.as_ref().expect("source root CHECK");
        let Some(host) = root.host_id() else {
            return Default::default();
        };
        PropertyTreeManager::GetMainThreadRepaintReasons(c.Host(host), scroll)
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1559-1568.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:216-216.
    pub fn UsesCompositedScrolling(&self, scroll: &ScrollPaintPropertyNode, c: &LayerContext<'_>) -> bool {
        let root = self.root_layer_.as_ref().expect("source root CHECK");
        let Some(host) = root.host_id() else {
            return false;
        };
        PropertyTreeManager::UsesCompositedScrolling(c.Host(host), scroll)
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1569-1578.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:217-218.
    pub fn UsesRasterInducingScroll(
        &self,
        scroll: &ScrollPaintPropertyNode,
        c: &LayerContext<'_>,
    ) -> bool {
        let root = self.root_layer_.as_ref().expect("source root CHECK");
        let Some(host) = root.host_id() else {
            return false;
        };
        PropertyTreeManager::UsesRasterInducingScroll(c.Host(host), scroll)
    }
}

use crate::runtime::paint::{CpuPaintOp, CpuPaintOpBuffer, CpuPaintOpRef};
use std::collections::BTreeMap;
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:62-79.
// Walks the record's custom-data ops and, recursively, its DrawRecord ops.
fn FindCustomDataPlaceholders(
    record: &PaintRecord,
    callback: &CanvasSnapshotCallback,
    replacements: &mut BTreeMap<u32, PaintRecord>,
) {
    use crate::commit::paint::display_item_list_types::DisplayPaintOpBuffer as _;
    for op in record.buffer().into_iter().flat_map(|b| b.iter()) {
        let custom_data_id = match op {
            CpuPaintOpRef::PaintRecord { op, .. }
                if op.r#type == ::paint::artifact::DisplayItemType::kCustomData =>
            {
                Some(op.custom_data_id)
            }
            CpuPaintOpRef::Converted(CpuPaintOp::CustomData(id)) => Some(*id),
            CpuPaintOpRef::Converted(CpuPaintOp::DrawRecord(nested)) => {
                FindCustomDataPlaceholders(nested, callback, replacements);
                None
            }
            _ => None,
        };
        if let Some(id) = custom_data_id {
            if let Some(snapshot) = callback(crate::commit::paint::NodeId(id as i32)) {
                replacements.insert(id, snapshot);
            }
        }
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:142-164
// (PaintRecord custom-data replacement over one record and, recursively, its
// nested DrawRecord ops). Moved from runtime/paint/artifact_record.rs.
pub(crate) fn ReplaceCustomDataInRecord(
    record: &PaintRecord,
    replacements: &BTreeMap<u32, PaintRecord>,
) -> PaintRecord {
    use crate::commit::paint::display_item_list_types::DisplayPaintOpBuffer as _;
    if replacements.is_empty() {
        return record.clone();
    }
    let Some(source) = record.buffer() else {
        return record.clone();
    };
    let mut output = CpuPaintOpBuffer::new(source.values().clone());
    for (index, op) in source.iter().enumerate() {
        let custom_data_id = match op {
            CpuPaintOpRef::PaintRecord { op, .. }
                if op.r#type == ::paint::artifact::DisplayItemType::kCustomData =>
            {
                Some(op.custom_data_id)
            }
            CpuPaintOpRef::Converted(CpuPaintOp::CustomData(id)) => Some(*id),
            _ => None,
        };
        if let Some(id) = custom_data_id {
            if let Some(replacement) = replacements.get(&id) {
                output.push(CpuPaintOp::DrawRecord(replacement.clone()));
            } else {
                output.push(CpuPaintOp::CustomData(id));
            }
            continue;
        }
        match op {
            CpuPaintOpRef::Converted(CpuPaintOp::DrawRecord(nested)) => {
                output.push(CpuPaintOp::DrawRecord(ReplaceCustomDataInRecord(
                    nested,
                    replacements,
                )));
            }
            _ => {
                output.push(source.RetainOpAt(index));
            }
        }
    }
    output.ReleaseAsRecord()
}impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:142-164.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:231-232.
    pub fn GetCanvasChildPaintRecord(
        &self,
        child: DomNodeId,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) -> Option<CanvasChildPaintRecord> {
        let index = *self.canvas_child_layer_map_.get(&child)?;
        let mut record = self.pending_layers_[index].GetCanvasChildPaintRecord(c, services)?;
        if let Some(callback) = self.get_canvas_snapshot_callback_.as_ref() {
            let mut replacements = BTreeMap::new();
            FindCustomDataPlaceholders(&record.record, callback, &mut replacements);
            if !replacements.is_empty() {
                record.record = ReplaceCustomDataInRecord(&record.record, &replacements);
            }
        }
        Some(record)
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:196-204.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:240-241.
    pub fn GetPendingLayersAsJSON(
        &self,
        services: &MainPaintServices,
    ) -> Vec<serde_json::Value> {
        let _ = services;
        let mut result = Vec::new();
        for layer in &self.pending_layers_ {
            let v = layer.ToJSON();
            result.push(serde_json::json!({"debug_name":v.debug_name,"bounds":[v.bounds.x(),v.bounds.y(),v.bounds.width(),v.bounds.height()],"rect_known_to_be_opaque":[v.rect_known_to_be_opaque.x(),v.rect_known_to_be_opaque.y(),v.rect_known_to_be_opaque.width(),v.rect_known_to_be_opaque.height()],"text_known_to_be_on_opaque_background":v.text_known_to_be_on_opaque_background,"property_tree_state":v.property_tree_state,"offset_of_decomposited_transforms":[v.offset_of_decomposited_transforms.x(),v.offset_of_decomposited_transforms.y()],"paint_chunks":v.paint_chunks,"draws_content":v.draws_content,"is_solid_color":v.is_solid_color,"hit_test_opaqueness":v.hit_test_opaqueness}));
        }
        result
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:205-238.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:242-243.
    pub fn GetLayersAsJSON(
        &self,
        mut flags: super::content_layer_client_impl::LayerTreeFlags,
        c: &LayerContext<'_>,
        services: &MainPaintServices,
    ) -> serde_json::Value {
        if !self.tracks_raster_invalidations_ {
            flags.0 &= !((1 << 1) | (1 << 2));
        }
        let mut json = super::layers_as_json::LayersAsJSON::new(flags);
        let root = self.root_layer_.as_ref().expect("source root");
        for layer in root.children(c).iter() {
            let mut client = None;
            let mut transform = None;
            for pending in &self.pending_layers_ {
                if *layer == pending.CcLayer() {
                    client = pending.GetContentLayerClient();
                    transform = Some(pending.GetPropertyTreeState().TransformNode());
                    break;
                }
            }
            if transform.is_none() {
                for pending in &self.pending_layers_ {
                    let node = pending.GetPropertyTreeState().TransformNode();
                    if node.CcNodeId(layer.property_tree_sequence_number(c))
                        == layer.transform_tree_index(c)
                    {
                        transform = Some(node);
                        break;
                    }
                }
            }
            debug_assert!(transform.is_some());
            json.AddLayer(
                layer,
                &transform.expect("native DCHECK transform"),
                client,
                c,
                services,
            );
        }
        json.Finalize()
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1746-1754.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:260-261.
    pub fn SynthesizedClipLayersForTesting(&self) -> Vec<Option<LayerRef>> {
        let mut layers = Vec::new();
        for entry in &self.synthesized_clip_cache_ {
            layers.push(entry.synthesized_clip.LayerRef());
        }
        layers
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1755-1769.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:262-263.
    pub fn ApproximateUnsharedMemoryUsage(&self) -> usize {
        let mut result = std::mem::size_of::<Self>()
            + self.synthesized_clip_cache_.capacity()
                * std::mem::size_of::<SynthesizedClipEntry>()
            + self.pending_layers_.capacity() * std::mem::size_of::<PendingLayer>();
        for layer in &self.pending_layers_ {
            if let Some(client) = layer.GetContentLayerClient() {
                result += client.ApproximateUnsharedMemoryUsage();
            }
            let chunks_size = layer.Chunks().approximate_unshared_memory_usage();
            debug_assert!(chunks_size >= std::mem::size_of::<PaintChunkSubset>());
            result += chunks_size - std::mem::size_of::<PaintChunkSubset>();
        }
        result
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1818-1826.
    #[cfg(debug_assertions)]
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:244-247.
    pub fn ShowDebugData(
        &self,
        c: &LayerContext<'_>,
        services: &MainPaintServices,
    ) {
        services.Platform().Diagnostic(&self.GetLayersAsJSON(
            super::content_layer_client_impl::LayerTreeFlags((1 << 0) | (1 << 2)),
            c,
            services,
        ).to_string());
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1827-1837.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:248-250.
    pub fn ContentLayerClientForTesting(
        &self,
        mut index: usize,
    ) -> Option<&super::content_layer_client_impl::ContentLayerClientRef> {
        for layer in &self.pending_layers_ {
            if let Some(client) = layer.GetContentLayerClient() {
                if index == 0 {
                    return Some(client);
                }
                index -= 1;
            }
        }
        None
    }
}

impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1579-1594.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:258-259.
    pub fn SetLayerDebugInfoEnabled(&mut self, enabled: bool, c: &mut LayerContext<'_>) {
        if enabled == self.layer_debug_info_enabled_ {
            return;
        }
        debug_assert!(self.needs_update_ == UpdateType::kFull);
        self.layer_debug_info_enabled_ = enabled;
        let root = self.root_layer_.as_ref().expect("source root");
        if enabled {
            root.SetDebugName("root".into(), c);
        } else {
            root.ClearDebugInfo(c);
            for layer in root.children(c).iter() {
                layer.ClearDebugInfo(c);
            }
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1595-1628.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:342-343.
    pub fn UpdateDebugInfo(
        &self,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) {
        if !self.layer_debug_info_enabled_ {
            return;
        }
        let mut previous_layer_state = PropertyTreeState::new(
            RootTransformNode(),
            RootClipNode(),
            RootEffectNode(),
        );
        for pending in &self.pending_layers_ {
            let layer = pending.CcLayer();
            let mut invalidator = pending
                .GetContentLayerClient()
                .map(|client| client.GetRasterInvalidator());
            let tracking = invalidator
                .as_mut()
                .and_then(|value| value.GetTrackingMutable());
            // Both guards project resident leaf objects. EnsureDebugInfo cannot
            // reenter this ContentLayerClient; no guard crosses a paint callback.
            let mut info = layer.EnsureDebugInfo(c);
            info.name = pending.DebugName();
            if self.needs_update_ == UpdateType::kFull {
                let reasons = self.GetCompositingReasons(pending, &previous_layer_state, services);
                info.compositing_reasons = reasons.descriptions();
                info.compositing_reason_ids = reasons.short_names();
            }
            info.owner_node_id = pending.OwnerNodeId();
            if services.GeometryMapper().IsTracingRasterInvalidations() {
                if let Some(tracking) = tracking {
                    tracking.AddToLayerDebugInfo(&mut info);
                    tracking.ClearInvalidations();
                }
            }
            previous_layer_state = pending.GetPropertyTreeState();
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1629-1745.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:338-341.
    pub fn GetCompositingReasons(
        &self,
        layer: &PendingLayer,
        previous: &PropertyTreeState,
        services: &MainPaintServices,
    ) -> CompositingReasons {
        let access = ::paint::artifact::artifact_access();
        debug_assert!(self.layer_debug_info_enabled_);
        debug_assert!(self.needs_update_ == UpdateType::kFull);
        let singleton = |reason| {
            let mut result = CompositingReasons::default();
            result.Put(reason);
            result
        };
        if layer.GetCompositingType() == CompositingType::kScrollHitTestLayer {
            return singleton(CompositingReason::OverflowScrolling);
        }
        if layer.Chunks().len() == 1 && (layer.FirstPaintChunk(&access).size() as usize) == 1 {
            let item = &DisplayItemsForChunk(&access, layer.Chunks().artifact(), layer.FirstPaintChunk(&access))[0];
            let reason = match DisplayItemGetType(item) {
                ArtifactDisplayItemType::FixedAttachmentBackground => {
                    Some(CompositingReason::FixedAttachmentBackground)
                }
                ArtifactDisplayItemType::Caret => Some(CompositingReason::Caret),
                ArtifactDisplayItemType::ScrollbarHorizontal
                | ArtifactDisplayItemType::ScrollbarVertical => Some(CompositingReason::Scrollbar),
                ArtifactDisplayItemType::ForeignLayerCanvas => Some(CompositingReason::Canvas),
                ArtifactDisplayItemType::ForeignLayerDevToolsOverlay => {
                    Some(CompositingReason::DevToolsOverlay)
                }
                ArtifactDisplayItemType::ForeignLayerPlugin => Some(CompositingReason::Plugin),
                ArtifactDisplayItemType::ForeignLayerVideo => Some(CompositingReason::Video),
                ArtifactDisplayItemType::ForeignLayerRemoteFrame => Some(CompositingReason::IFrame),
                ArtifactDisplayItemType::ForeignLayerLinkHighlight => {
                    Some(CompositingReason::LinkHighlight)
                }
                ArtifactDisplayItemType::ForeignLayerViewportScroll => {
                    Some(CompositingReason::Viewport)
                }
                ArtifactDisplayItemType::ForeignLayerViewportScrollbar => {
                    Some(CompositingReason::Scrollbar)
                }
                ArtifactDisplayItemType::ForeignLayerViewTransitionContent => {
                    Some(CompositingReason::ViewTransitionContent)
                }
                _ => None,
            };
            if let Some(reason) = reason {
                return singleton(reason);
            }
        }
        let mut reasons = CompositingReasons::default();
        let transform = layer.GetPropertyTreeState().TransformNode();
        if transform.IsBackfaceHidden() && !previous.TransformNode().IsBackfaceHidden() {
            reasons = singleton(CompositingReason::BackfaceVisibilityHidden);
        }
        if layer.GetCompositingType() == CompositingType::kOverlap {
            if reasons.empty() {
                return singleton(CompositingReason::Overlap);
            }
            return reasons;
        }
        let composited_ancestor = |transform: &TransformPaintPropertyNode| {
            let ancestor = transform.NearestDirectlyCompositedAncestor();
            let scroll = transform.PropertyTreeNearestScrollTranslationNode();
            if self.ScrollState(services).NeedsCompositedScrolling(&scroll)
                && ancestor
                    .as_ref()
                    .is_none_or(|value| value.IsAncestorOf(&scroll))
            {
                return Some(scroll);
            }
            ancestor
        };
        let transform_reasons = |transform: &TransformPaintPropertyNode, previous: &TransformPaintPropertyNode| {
            let mut reasons = CompositingReasons::default();
            if let Some(ancestor) = composited_ancestor(transform) {
                if Some(ancestor.clone()) != composited_ancestor(previous) {
                    reasons = ancestor.DirectCompositingReasonsForDebugging();
                    if ancestor.ScrollNode().is_some() {
                        reasons.Put(CompositingReason::OverflowScrolling);
                    }
                }
            }
            reasons
        };
        let clip_reasons = |clip: &ClipPaintPropertyNode, previous: &ClipPaintPropertyNode| {
            transform_reasons(
                &clip.LocalTransformSpaceUnalias(),
                &previous.LocalTransformSpaceUnalias(),
            )
        };
        reasons.PutAll(transform_reasons(&transform, &previous.TransformNode()));
        let effect = layer.GetPropertyTreeState().EffectNode();
        if effect != previous.EffectNode() {
            reasons.PutAll(effect.DirectCompositingReasonsForDebugging());
            if reasons.empty() {
                reasons = transform_reasons(
                    &effect.LocalTransformSpaceUnalias(),
                    &previous.EffectNode().LocalTransformSpaceUnalias(),
                );
                if reasons.empty() {
                    if let (Some(clip), Some(previous_clip)) =
                        (effect.OutputClip(), previous.EffectNode().OutputClip())
                    {
                        reasons = clip_reasons(&clip, &previous_clip);
                    }
                }
            }
        }
        if reasons.empty() {
            reasons = clip_reasons(
                &layer.GetPropertyTreeState().ClipNode(),
                &previous.ClipNode(),
            );
        }
        reasons
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1770-1783.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:264-267.
    pub fn SetScrollbarNeedsDisplay(
        &self,
        element: ElementId,
        c: &mut LayerContext<'_>,
    ) -> bool {
        debug_assert!(self.root_layer_.is_some());
        assert!(IsScrollbarElementId(element));
        if let Some(host) = self.root_layer_.as_ref().expect("source root").host_id() {
            if let Some(layer) = c.Host(host).LayerByElementId(element) {
                layer.WithSource(c, |object, context| {
                    let bounds = object.base().bounds(context);
                    let rect = Rect::new(0, 0, bounds.width(), bounds.height());
                    drop(bounds);
                    object.SetNeedsDisplayRect(&rect, context);
                });
                return true;
            }
        }
        false
    }
    /// Rechrom's immutable PaintArtifact boundary cannot retain Blink's live
    /// WebScrollbar adapter.  Apply the same source-owned animated values to
    /// the resident PaintedScrollbarLayer before taking Chromium's
    /// SetScrollbarNeedsDisplay path. Returning false preserves Blink's
    /// non-composited scrollbar fallback.
    pub fn UpdateScrollbarPaintedAnimation(
        &self,
        element: ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
        c: &mut LayerContext<'_>,
    ) -> bool {
        debug_assert!(self.root_layer_.is_some());
        assert!(IsScrollbarElementId(element));
        let Some(host) = self.root_layer_.as_ref().expect("source root").host_id() else {
            return false;
        };
        let Some(layer) = c.Host(host).LayerByElementId(element) else {
            return false;
        };
        layer.WithSource(c, |object, context| {
            if !object.UpdatePaintedScrollbarAnimation(
                opacity,
                thumb_width,
                needs_repaint,
            ) {
                return false;
            }
            let bounds = object.base().bounds(context);
            let rect = Rect::new(0, 0, bounds.width(), bounds.height());
            drop(bounds);
            object.SetNeedsDisplayRect(&rect, context);
            true
        })
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1784-1802.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:268-271.
    pub fn SetScrollbarSolidColor(
        &self,
        element: ElementId,
        color: ::compositor_values::color4f::Color4f,
        c: &mut LayerContext<'_>,
    ) -> bool {
        debug_assert!(self.root_layer_.is_some());
        assert!(IsScrollbarElementId(element));
        if let Some(host) = self.root_layer_.as_ref().expect("source root").host_id() {
            if let Some(layer) = c.Host(host).LayerByElementId(element) {
                return layer.WithSource(c, |object, context| {
                    let scrollbar = object
                        .AsScrollbarLayer()
                        .expect("source scrollbar static_cast precondition");
                    if scrollbar.GetScrollbarLayerType()
                        == crate::cc::layers::scrollbar_layer_base::ScrollbarLayerType::kSolidColor
                    {
                        scrollbar
                            .AsSolidColorScrollbarLayer()
                            .expect("source solid scrollbar static_cast")
                            .SetColor(color, context);
                        return true;
                    }
                    false
                });
            }
        }
        false
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1105-1152.
// The native PAC callback receiver is the manager's actual borrowed client.
// Its typed generic projection permits short mutations of the same map.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:297-300.
fn UpdateCompositorViewportProperties(
    properties: &ViewportProperties,
    manager: &mut PropertyTreeManager<'_, '_, '_>,
    host: crate::cc::layers::layer::MainLayerHostId,
) {
    assert_eq!(
        properties.outer_scroll_translation.is_some(),
        properties.inner_scroll_translation.is_some()
    );
    assert!(properties.outer_clip.is_none() || properties.inner_scroll_translation.is_some());
    let mut ids = crate::cc::trees::viewport_property_ids::ViewportPropertyIds::default();
    if let Some(node) = &properties.overscroll_elasticity_transform {
        ids.overscroll_elasticity_transform = manager.EnsureCompositorTransformNode(node);
    }
    if let Some(node) = &properties.page_scale {
        ids.page_scale_transform = manager.EnsureCompositorPageScaleTransformNode(node);
    }
    if let Some(inner) = &properties.inner_scroll_translation {
        ids.inner_scroll = manager.EnsureCompositorInnerScrollAndTransformNode(inner);
        if let Some(clip) = &properties.outer_clip {
            ids.outer_clip = manager.EnsureCompositorClipNode(clip);
        }
        let outer = properties
            .outer_scroll_translation
            .as_ref()
            .expect("source outer viewport CHECK");
        ids.outer_scroll = manager.EnsureCompositorOuterScrollAndTransformNode(outer);
        assert!(manager.ClientMutable().NeedsCompositedScrolling(inner));
        assert!(manager.ClientMutable().NeedsCompositedScrolling(outer));
        manager
            .ClientMutable()
            .painted_mut
            .as_deref_mut()
            .expect("source viewport write phase")
            .entry(inner.clone())
            .or_insert(ScrollTranslationInfo {
                is_composited: true,
                ..Default::default()
            });
        manager
            .ClientMutable()
            .painted_mut
            .as_deref_mut()
            .expect("source viewport write phase")
            .entry(outer.clone())
            .or_insert(ScrollTranslationInfo {
                is_composited: true,
                ..Default::default()
            });
    }
    manager
        .LayerContextMutable()
        .HostMut(host)
        .RegisterViewportPropertyIds(ids);
}

struct FastPathUpdateAdapter<'a, 'b, 'c, 'd> {
    compositor: &'a mut PaintArtifactCompositor,
    artifact: Arc<PaintArtifact>,
    context: &'b mut PaintArtifactCompositorContext<'c, 'd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum FastPathUpdateKind {
    NoChanges,
    RasterInducingScroll,
    Repaint,
    Full,
}

impl FastPathUpdateAdapter<'_, '_, '_, '_> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1397-1446.
    fn Run(&mut self) -> bool {
        let mut trace =
            browser_tracing::span("compositor.layerize", "Compositor.Layerize.FastPathUpdate");
        self.validate_fast_path_inputs();
        let kind = self.update_kind();
        trace.set("kind", kind as u8 as f64);
        let layers_updated = match kind {
            FastPathUpdateKind::NoChanges => return true,
            FastPathUpdateKind::RasterInducingScroll => self.update_raster_inducing_scroll(),
            FastPathUpdateKind::Repaint => self.update_repaint(),
            FastPathUpdateKind::Full => return false,
        };
        self.finish_fast_path_update(kind);
        self.debug_log_fast_path_result();
        trace.set("layers_updated", layers_updated as f64);
        true
    }
    fn validate_fast_path_inputs(&mut self) {
        #[cfg(debug_assertions)]
        if self.compositor.needs_update_ != UpdateType::kFull {
            let access = ::paint::artifact::artifact_access();
            for index in 0..ArtifactPaintChunkCount(&self.artifact) {
                debug_assert!(
                    !ChunkPropertiesUnalias(ArtifactPaintChunk(&self.artifact, &access, index).unwrap())
                        .ChangedToRoot(PaintPropertyChange::ChangedOnlySimpleValues)
                );
            }
        }
    }

    fn update_kind(&self) -> FastPathUpdateKind {
        match self.compositor.needs_update_ {
            UpdateType::kNone => FastPathUpdateKind::NoChanges,
            UpdateType::kRasterInducingScroll => FastPathUpdateKind::RasterInducingScroll,
            UpdateType::kRepaint => FastPathUpdateKind::Repaint,
            UpdateType::kFull => FastPathUpdateKind::Full,
        }
    }

    fn update_raster_inducing_scroll(&mut self) -> usize {
        for layer in &mut self.compositor.pending_layers_ {
            layer.UpdateForRasterInducingScroll();
        }
        self.compositor.pending_layers_.len()
    }

    fn update_repaint(&mut self) -> usize {
        let mut selection = crate::cc::input::layer_selection_bound::LayerSelection::default();
        for layer in &mut self.compositor.pending_layers_ {
            let state = GetPropertyTreeStateForPaint(&layer.GetPropertyTreeState());
            layer.UpdateCompositedLayerForRepaint(
                self.artifact.clone(),
                state,
                &mut selection,
                self.context.layer,
                self.context.services,
            );
        }
        let host = self
            .compositor
            .root_layer_
            .as_ref()
            .expect("source root")
            .host_id()
            .expect("source attached host");
        self.context
            .layer
            .HostMut(host)
            .RegisterSelection(selection);
        self.compositor
            .UpdateDebugInfo(self.context.layer, self.context.services);
        self.compositor.pending_layers_.len()
    }

    fn finish_fast_path_update(
        &mut self,
        _kind: FastPathUpdateKind,
    ) {
        self.compositor.previous_update_for_testing_ = self.compositor.needs_update_;
        self.compositor.needs_update_ = UpdateType::kNone;
    }

    fn debug_log_fast_path_result(&mut self) {
        if self.context.services.Platform().VlogIsOn(3) {
            DebugVlogLayers(self.context.services, 
                "PaintArtifactCompositor::TryFastPathUpdate() done",
                self.compositor.GetLayersAsJSON(
                    super::content_layer_client_impl::LayerTreeFlags(
                        if self.context.services.Platform().VlogIsOn(3) {
                            u32::MAX
                        } else {
                            0
                        },
                    ),
                    self.context.layer,
                    self.context.services,
                ),
            );
        }
    }
}

impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1397-1446.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:180-183.
    pub fn TryFastPathUpdate(
        &mut self,
        artifact: Arc<PaintArtifact>,
        context: &mut PaintArtifactCompositorContext<'_, '_>,
    ) -> bool {
        FastPathUpdateAdapter {
            compositor: self,
            artifact,
            context,
        }.Run()
    }
}

impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1153-1396.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:184-196.
    pub fn Update(
        &mut self,
        artifact: Arc<PaintArtifact>,
        viewport: &ViewportProperties,
        scroll_translation_nodes: Vec<TransformPaintPropertyNode>,
        transition_requests: Vec<Box<ViewTransitionRequest>>,
        context: &mut PaintArtifactCompositorContext<'_, '_>,
    ) {
        FullUpdateAdapter {
            compositor: self,
            artifact,
            viewport,
            scroll_translation_nodes,
            transition_requests,
            context,
            update_trace: None,
            old_size: 0,
            old_matcher: None,
            merged_sticky_transforms: Vec::new(),
        }.Run();
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:331-335.
// UpdateRenderSurfaceForEffects is declared but has no definition or call in
// this pinned Chromium revision. No speculative Rust implementation is added.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:383-392.
// Test friendship, namespace close and WTF allocation decorations are Rust
// module visibility/type allocation rules; they add no runtime control flow.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:53-61.
// The source static sequence is PaintArtifactCompositor::
// property_tree_sequence_number_ (see that field).
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:80-81.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:630-632.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:1838-1839.
// Native anonymous/Blink namespace boundaries are the Rust module boundary.

impl PaintArtifactCompositor {
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:120-120.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:344-382.
    // Native destructor body is empty; members are released in reverse order.
    // Rust exposes current-call finalization because child ClearClient virtual
    // calls require the actual live LayerContext, never a stored host pointer.
    pub fn Destroy(mut self, c: &mut LayerContext<'_>) {
        self.range_dependent_scrolls_.clear();
        self.painted_scroll_translations_.clear();
        self.get_canvas_snapshot_callback_ = None;
        self.canvas_child_layer_map_.clear();
        for pending in &mut self.pending_layers_ {
            pending.ReleaseContentLayerClient(c);
        }
        self.pending_layers_.clear();
        for entry in self.synthesized_clip_cache_.drain(..) {
            entry.synthesized_clip.Release(c);
        }
        self.root_layer_.take();
    }
}
impl Drop for PaintArtifactCompositor {
    fn drop(&mut self) {
        assert!(
            self.pending_layers_.is_empty() && self.synthesized_clip_cache_.is_empty(),
            "native child client finalization requires Destroy with current LayerContext"
        );
    }
}

// The custom-data replacement of GetCanvasChildPaintRecord
// (paint_artifact_compositor.cc:62-79,142-164), restored from the deleted
// runtime/paint/artifact_record.rs unit test.
#[cfg(test)]
mod custom_data_tests {
    use super::{PaintRecord, ReplaceCustomDataInRecord};
    use crate::{
        commit::{
            main_paint_config::{CpuPaintFeatures, SkiaPaintDiagnostics},
            paint::display_item_list_types::DisplayPaintOpBuffer as _,
        },
        runtime::{
            paint::{CpuPaintOp, CpuPaintOpRef, NewCpuMainPaintServices},
            paint_services::CpuMainPaintServices,
        },
    };
    use std::collections::BTreeMap;

    fn services() -> CpuMainPaintServices {
        NewCpuMainPaintServices(
            CpuPaintFeatures {
                cc_slimming: false,
                singular_transform_fix: false,
                merge_fixed_layers: false,
                merge_sticky_layers: false,
                raster_inducing_scroll: false,
                scrolling_contents_cull_rect: false,
                remove_scroll_node_workaround: false,
                selection_edge_visibility_uses_full_edge: false,
                canvas_draw_element: false,
                expensive_dchecks: false,
                paint_under_invalidation_checking: false,
                layer_merge_distance_limit: 0,
            },
            SkiaPaintDiagnostics {
                trace: false,
                verbose_level: 0,
                histogram: false,
            },
        )
        .expect("CPU Paint services")
    }

    /// The converted ops of a record: Some(Ok(nested)) for DrawRecord,
    /// Some(Err(id)) for CustomData, None for any other op.
    fn ops(record: &PaintRecord) -> Vec<Option<Result<&PaintRecord, u32>>> {
        record
            .buffer()
            .into_iter()
            .flat_map(|buffer| buffer.iter())
            .map(|op| match op {
                CpuPaintOpRef::Converted(CpuPaintOp::DrawRecord(nested)) => Some(Ok(nested)),
                CpuPaintOpRef::Converted(CpuPaintOp::CustomData(id)) => Some(Err(*id)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn replaces_custom_data_in_outer_and_nested_records() {
        let services = services();
        let mut replacement = services.CreatePaintOpBuffer();
        replacement.push(CpuPaintOp::Noop);
        let replacement = replacement.ReleaseAsRecord();

        let mut nested = services.CreatePaintOpBuffer();
        nested.push(CpuPaintOp::CustomData(7));
        let nested = nested.ReleaseAsRecord();

        let mut source = services.CreatePaintOpBuffer();
        source.push(CpuPaintOp::CustomData(7));
        source.push(CpuPaintOp::CustomData(8));
        source.push(CpuPaintOp::DrawRecord(nested));
        let source = source.ReleaseAsRecord();

        let replacements = BTreeMap::from([(7, replacement)]);
        let replaced = ReplaceCustomDataInRecord(&source, &replacements);

        // The replaced id becomes a DrawRecord, an unmatched id stays a
        // CustomData placeholder, and nested records are replaced too.
        let outer = ops(&replaced);
        assert_eq!(outer.len(), 3);
        assert!(matches!(outer[0], Some(Ok(_))));
        assert!(matches!(outer[1], Some(Err(8))));
        let Some(Ok(nested)) = outer[2] else {
            panic!("recursive DrawRecord replacement");
        };
        assert!(matches!(ops(nested).first(), Some(Some(Ok(_)))));
    }
}
