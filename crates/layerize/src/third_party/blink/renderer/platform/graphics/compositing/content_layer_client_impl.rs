// Translation status: complete
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:1-35,65-68,80-84.
// Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:1-36,53-54,270-271.
// Includes, namespaces, noncopyable declaration, and Oilpan allocation map to
// Rust modules and the single resident Arc allocation. The display list,
// invalidator and canvas-child state are the actual owners; no snapshot.
use super::{
    adjust_mask_layer_geometry::AdjustMaskLayerGeometry,
    paint_chunks_to_cc_layer::{ConvertInto, RasterUnderInvalidationCheckingParams},
    pending_layer::PendingLayer,
};
use crate::{
    adapter::{
        display_item_list::DisplayPaintOpBuffer,
        geometry::{Rect, RectF, Vector2dF},
        layer_tree_impl::Color4f,
        main_layer::LayerContext,
        pending_layer::{PendingPropertyTreeState, PendingTransformNode},
        property_types::BlendMode,
    },
    cc::layers::{
        content_layer_client::ContentLayerClient,
        layer::{Layer, PictureLayerRef},
        picture_layer::{PictureLayer, PictureLayerClientWeak},
    },
    commit::{skia_region::SkRegion, MainFamily},
    runtime::{
        paint::{
            ContentDisplayItemList, CpuCanvasChildPaintRecord, CpuLoggingCanvas, CpuPaintOp,
            PaintArtifact, PaintChunkSubset, PropertyTreeState,
        },
        paint_services::CpuMainPaintServices,
    },
    third_party::blink::renderer::platform::graphics::paint::raster_invalidator::RasterInvalidator,
};
use paint_artifact::paint_property_tree::PaintCanvasChildState;
use std::sync::{Arc, RwLock, Weak};

type DisplayItemList = ContentDisplayItemList<SkRegion>;
type PaintServices = CpuMainPaintServices<SkRegion>;
/// CanvasChildPaintState (canvas_child_paint_state.h), shared with the
/// effect node that carries it.
pub type CanvasChildPaintState = Arc<PaintCanvasChildState>;

/// Finalized immutable source list and the exact prefix offset from
/// ContentLayerClientImpl::GetCanvasChildPaintRecord. No mutable engine owner.
pub struct CanvasChildPaintRecordReadLease {
    pub state: CanvasChildPaintState,
    pub list: Arc<DisplayItemList>,
    pub offset: Vector2dF,
}

// CanvasChildPaintState::reference_box_offset (canvas_child_paint_state.h).
fn reference_box_offset(state: &CanvasChildPaintState) -> Vector2dF {
    Vector2dF::new(
        state.paint_state.reference_box_offset.x as f32,
        state.paint_state.reference_box_offset.y as f32,
    )
}

// Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:69-79.
pub struct ContentLayerClientImpl {
    // Source unique/scoped owners in reverse member destruction order.
    paint_chunk_debug_data_: Option<Vec<serde_json::Value>>,
    debug_name_: String,
    has_empty_invalidations_: bool,
    canvas_child_paint_state_: Option<CanvasChildPaintState>,
    raster_invalidator_: RasterInvalidator,
    cc_display_item_list_: Option<Arc<DisplayItemList>>,
    cc_picture_layer_: PictureLayerRef<MainFamily>,
    // Rust-only nonowning identity validates source CHECK_EQ(client(), this).
    identity_: PictureLayerClientWeak<MainFamily>,
    destroyed_: bool,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:37-51.
fn DrawingShouldFillScrollingContentsLayer(
    state: &PropertyTreeState<SkRegion>,
    layer: &Layer<MainFamily>,
    c: &LayerContext<'_, MainFamily>,
) -> bool {
    if !layer.draws_content(c) {
        return false;
    }
    let translation = state.transform().PropertyTreeNearestScrollTranslationNode();
    let scroll_rect = paint_artifact::property_cell::with_access(|a| {
        translation
            .node()
            .ScrollNode(a)
            .map(|scroll| scroll.ContentsRect(a))
    })
    .map(|contents| {
        crate::adapter::geometry::ToEnclosingRect(RectF::new(
            contents.x as f32,
            contents.y as f32,
            contents.width as f32,
            contents.height as f32,
        ))
    });
    if let Some(scroll_rect) = scroll_rect {
        let bounds = layer.bounds(c);
        return bounds.width() >= scroll_rect.width && bounds.height() >= scroll_rect.height;
    }
    false
}

impl ContentLayerClientImpl {
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:31;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:55-57.
    // Arc::new_cyclic supplies exactly the source weak client binding before
    // returning the sole resident object. No owner/service is captured by it.
    pub fn new(
        c: &mut LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) -> Arc<RwLock<Self>> {
        Arc::new_cyclic(|weak: &Weak<RwLock<Self>>| {
            let client: PictureLayerClientWeak<MainFamily> = weak.clone();
            let picture = PictureLayer::<MainFamily>::Create(Some(client.clone()), c);
            let invalidator = RasterInvalidator::new(services.GeometryMapper().clone());
            RwLock::new(Self {
                cc_picture_layer_: picture,
                cc_display_item_list_: None,
                raster_invalidator_: invalidator,
                canvas_child_paint_state_: None,
                has_empty_invalidations_: false,
                debug_name_: String::new(),
                paint_chunk_debug_data_: None,
                identity_: client,
                destroyed_: false,
            })
        })
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:34;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:59-61.
    // ClearClient needs the current canonical LayerContext. The owner calls
    // this at native finalization, before dropping its last GC/strong handle.
    pub fn Destroy(&mut self, c: &mut LayerContext<'_, MainFamily>) {
        assert!(!self.destroyed_);
        self.cc_picture_layer_
            .WithPictureLayer(c, |layer, c| layer.ClearClient(c));
        self.destroyed_ = true;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:36.
    // Rust's owned invalidator is traced by ownership; there is no GC visitor.

    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:49.
    pub fn Layer(&self) -> &crate::cc::layers::layer::LayerRef<MainFamily> {
        self.cc_picture_layer_.LayerRef()
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:56.
    pub fn GetRasterInvalidator(&mut self) -> &mut RasterInvalidator {
        &mut self.raster_invalidator_
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:59-61.
    pub fn canvas_child_paint_state(&self) -> Option<&CanvasChildPaintState> {
        self.canvas_child_paint_state_.as_ref()
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:45-47;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:63-96.
    pub fn AppendAdditionalInfoAsJSON(
        &self,
        flags: LayerTreeFlags,
        layer: &Layer<MainFamily>,
        json: &mut serde_json::Value,
        c: &LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) {
        if services.features.expensive_dchecks && flags.includes_debug_info() {
            json["paintChunkContents"] = serde_json::Value::Array(
                self.paint_chunk_debug_data_
                    .as_ref()
                    .expect("source debug data")
                    .clone(),
            );
        }
        if flags.includes_invalidations() || flags.includes_detailed_invalidations() {
            if let Some(tracking) = self.raster_invalidator_.GetTracking() {
                tracking.AsJSON(json, flags.includes_detailed_invalidations());
            }
        }
        #[cfg(debug_assertions)]
        if flags.includes_paint_records() {
            let mut canvas: CpuLoggingCanvas<SkRegion> = services.Platform().CreateLoggingCanvas();
            let mut offsets = crate::adapter::prioritized_tile::ScrollOffsetMap::new();
            let list = self
                .cc_display_item_list_
                .as_ref()
                .expect("source display list");
            for element in list.raster_inducing_scrolls().keys().copied() {
                // Source: content_layer_client_impl.cc:86-89 reads the live
                // scroll offset of the layer's property trees.
                let trees = layer
                    .layer_tree_host(c)
                    .expect("source attached layer")
                    .property_trees();
                offsets.insert(
                    element,
                    trees.scroll_tree().current_scroll_offset(element, trees.state()),
                );
            }
            list.Raster(&mut canvas, Some(&offsets));
            json["paintRecord"] = canvas.0.IntoLog();
        }
        #[cfg(not(debug_assertions))]
        let _ = (layer, c);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:51-52;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:98-114.
    pub fn UpdateCcPictureLayer(
        &mut self,
        pending: &PendingLayer<MainFamily>,
        property_state_for_paint: PropertyTreeState<SkRegion>,
        c: &mut LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) {
        let chunks = pending.Chunks();
        self.cc_picture_layer_.WithPictureLayer(c, |layer, _| {
            assert!(
                layer
                    .client()
                    .as_ref()
                    .is_some_and(|client| client.ptr_eq(&self.identity_))
            );
        });
        if services.features.expensive_dchecks {
            let access = ::paint::artifact::artifact_access();
            let data = (0..chunks.len())
                .map(|index| {
                    serde_json::Value::String(format!("{:?}", chunks.chunk(&access, index).id))
                })
                .collect();
            self.paint_chunk_debug_data_ = Some(data);
        }
        // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:116-129.
        let layer_state = pending.GetPropertyTreeState();
        let (mut offset, mut bounds) = pending.Bounds();
        let old_bounds = self.raster_invalidator_.LayerBounds();
        let is_mask = layer_state.EffectBlendMode() == BlendMode::kDstIn;
        if is_mask {
            AdjustMaskLayerGeometry(
                services,
                &pending.GetPropertyTreeState().transform(),
                &mut offset,
                &mut bounds,
            );
        }
        debug_assert_eq!(old_bounds, *self.Layer().bounds(c));
        self.has_empty_invalidations_ = false;
        {
            let mut generate_trace = browser_tracing::span(
                "compositor.layerize",
                "Compositor.Layerize.RasterInvalidator.Generate",
            );
            generate_trace.set("chunks", chunks.len() as f64);
            // Borrow split for RasterInvalidator::AddRasterInvalidation ->
            // Callback::InvalidateRect. The same synchronous source body below
            // receives only the three resident fields it actually mutates.
            let list = &mut self.cc_display_item_list_;
            let has_empty = &mut self.has_empty_invalidations_;
            let picture = &self.cc_picture_layer_;
            let raster_inducing_scroll = services.features.raster_inducing_scroll;
            let c = &mut *c;
            self.raster_invalidator_.Generate(
                chunks,
                offset,
                bounds,
                &layer_state,
                &mut |rect: Rect, full_replay: Option<(Rect, Rect)>| {
                    InvalidateRect(list, has_empty, picture, c, raster_inducing_scroll, rect);
                    if let Some((inner, replay_rect)) = full_replay {
                        picture.WithPictureLayer(c, |picture, c| {
                            picture.SetNeedsFullReplayForPartialRaster(rect, inner, replay_rect, c)
                        });
                    }
                },
            );
        }
        // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:131-144.
        let checking = if services.features.paint_under_invalidation_checking {
            let access = ::paint::artifact::artifact_access();
            let first_client = chunks.chunk(&access, 0).id.client_id as usize;
            Some(RasterUnderInvalidationCheckingParams {
                tracking: self
                    .raster_invalidator_
                    .GetTrackingMutable()
                    .expect("source tracking enabled"),
                interest_rect: Rect::new(0, 0, bounds.width(), bounds.height()),
                debug_name: chunks.artifact().ClientDebugName(first_client).to_owned(),
            })
        } else {
            None
        };
        self.canvas_child_paint_state_ = paint_artifact::property_cell::with_access(|a| {
            layer_state
                .effect()
                .node()
                .state(a)
                .compositor
                .canvas_child_state
                .clone()
        });
        // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:146-172.
        self.cc_picture_layer_
            .LayerRef()
            .SetOffsetToTransformParent(offset, c);
        self.cc_picture_layer_.LayerRef().SetBounds(bounds, c);
        self.cc_picture_layer_
            .LayerRef()
            .SetHitTestOpaqueness(pending.GetHitTestOpaqueness(), c);
        let may_be_unchanged = self.cc_display_item_list_.is_some()
            && bounds == old_bounds
            && self.cc_picture_layer_.LayerRef().draws_content(c) == pending.DrawsContent()
            && checking.is_none();
        let only_empty_invalidations =
            self.has_empty_invalidations_ && self.cc_display_item_list_.is_some();
        if may_be_unchanged {
            debug_assert_eq!(*self.cc_picture_layer_.LayerRef().bounds(c), bounds);
            if !services.features.raster_inducing_scroll || !only_empty_invalidations {
                return;
            }
        }
        // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:174-192.
        let had_raster_inducing_scroll =
            Self::ListHasRasterInducingScroll(&self.cc_display_item_list_);
        let previous = self.cc_display_item_list_.take();
        let mut convert_trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.PaintChunksToCcLayer.Convert",
        );
        convert_trace.set("chunks", chunks.len() as f64);
        self.cc_display_item_list_ = Some(Arc::new(services.CreateDisplayItemList()));
        ConvertInto(
            chunks,
            &property_state_for_paint,
            offset,
            checking,
            Arc::get_mut(self.cc_display_item_list_.as_mut().unwrap())
                .expect("new unshared display list"),
            services,
        );
        drop(convert_trace);
        if services.features.raster_inducing_scroll {
            if (had_raster_inducing_scroll || self.HasRasterInducingScroll())
                && only_empty_invalidations
            {
                self.cc_picture_layer_
                    .WithPictureLayer(c, |layer, c| layer.SetForceUpdateRecordingSource(c));
            } else if may_be_unchanged {
                self.cc_display_item_list_ = previous;
                return;
            }
        }
        // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:194-221.
        self.cc_picture_layer_
            .LayerRef()
            .SetIsDrawable(pending.DrawsContent(), c);
        if is_mask || DrawingShouldFillScrollingContentsLayer(&layer_state, self.Layer(), c) {
            let list = Arc::get_mut(self.cc_display_item_list_.as_mut().unwrap())
                .expect("unfinalized display list");
            list.StartPaint();
            list.push(CpuPaintOp::Noop);
            list.EndPaintOfUnpaired(Rect::new(0, 0, bounds.width(), bounds.height()));
        }
        Arc::get_mut(self.cc_display_item_list_.as_mut().unwrap())
            .expect("unfinalized display list")
            .Finalize();
        self.cc_picture_layer_
            .LayerRef()
            .SetBackgroundColor(pending.ComputeBackgroundColor(services), c);
        let contents_opaque = self.cc_picture_layer_.LayerRef().background_color(c)
            != Color4f::default()
            && pending.RectKnownToBeOpaque().Contains(RectF::new(
                offset.x(),
                offset.y(),
                bounds.width() as f32,
                bounds.height() as f32,
            ));
        if browser_tracing::enabled() {
            let opaque = *pending.RectKnownToBeOpaque();
            let background = self.cc_picture_layer_.LayerRef().background_color(c);
            browser_tracing::instant(
                "compositor.layerize",
                "Layerize.ContentsOpaque",
                &[
                    ("contents_opaque", contents_opaque as u8 as f64),
                    ("background_alpha", f64::from(background.alpha)),
                    ("bounds_width", f64::from(bounds.width())),
                    ("bounds_height", f64::from(bounds.height())),
                    ("offset_x", f64::from(offset.x())),
                    ("offset_y", f64::from(offset.y())),
                    ("opaque_x", f64::from(opaque.x())),
                    ("opaque_y", f64::from(opaque.y())),
                    ("opaque_width", f64::from(opaque.width())),
                    ("opaque_height", f64::from(opaque.height())),
                ],
            );
        }
        self.cc_picture_layer_
            .LayerRef()
            .SetContentsOpaque(contents_opaque, c);
        if !contents_opaque {
            self.cc_picture_layer_.LayerRef().SetContentsOpaqueForText(
                self.cc_display_item_list_
                    .as_ref()
                    .unwrap()
                    .has_draw_text_ops()
                    && pending.TextKnownToBeOnOpaqueBackground(),
                c,
            );
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:54;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:223-226.
    pub fn HasRasterInducingScroll(&self) -> bool {
        Self::ListHasRasterInducingScroll(&self.cc_display_item_list_)
    }
    fn ListHasRasterInducingScroll(list: &Option<Arc<DisplayItemList>>) -> bool {
        list.as_ref()
            .is_some_and(|list| !list.raster_inducing_scrolls().is_empty())
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:58;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:247-264.
    pub fn GetCanvasChildPaintRecord(
        &self,
        c: &LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) -> Option<CpuCanvasChildPaintRecord<SkRegion>> {
        let view = self.GetCanvasChildPaintRecordReadLease(c)?;
        let offset = view.offset;
        let list = view.list.as_ref();
        let record = if offset.x() == 0.0 && offset.y() == 0.0 {
            list.paint_op_buffer().DeepCopyAsRecord()
        } else {
            let mut result = services.CreatePaintOpBuffer();
            result.push(CpuPaintOp::Translate(offset.x(), offset.y()));
            result.AppendBuffer(list.paint_op_buffer());
            result.ReleaseAsRecord()
        };
        Some(CpuCanvasChildPaintRecord {
            state: view.state,
            record,
        })
    }
    pub fn GetCanvasChildPaintRecordReadLease(
        &self,
        c: &LayerContext<'_, MainFamily>,
    ) -> Option<CanvasChildPaintRecordReadLease> {
        let state = self.canvas_child_paint_state_.as_ref()?;
        let offset = self.Layer().offset_to_transform_parent(c) - reference_box_offset(state);
        let list = self
            .cc_display_item_list_
            .as_ref()
            .expect("source finalized canvas child display list")
            .clone();
        Some(CanvasChildPaintRecordReadLease {
            state: state.clone(),
            list,
            offset,
        })
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:63;
    // Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:266-269.
    pub fn ApproximateUnsharedMemoryUsage(&self) -> usize {
        std::mem::size_of::<Self>() + self.raster_invalidator_.ApproximateUnsharedMemoryUsage()
            - std::mem::size_of::<RasterInvalidator>()
    }
}
// Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.h:38-42.
impl<'c> ContentLayerClient<DisplayItemList, LayerContext<'c, MainFamily>>
    for ContentLayerClientImpl
{
    fn PaintContentsToDisplayList(
        &mut self,
        _context: &mut LayerContext<'c, MainFamily>,
    ) -> Option<Arc<DisplayItemList>> {
        self.cc_display_item_list_.clone()
    }
    fn FillsBoundsCompletely(&self) -> bool {
        false
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/content_layer_client_impl.cc:228-245.
// The source callback body, given only the client fields it mutates so that
// Generate can borrow the invalidator at the same time.
fn InvalidateRect(
    list: &mut Option<Arc<DisplayItemList>>,
    has_empty: &mut bool,
    picture: &PictureLayerRef<MainFamily>,
    c: &mut LayerContext<'_, MainFamily>,
    raster_inducing_scroll: bool,
    rect: Rect,
) {
    if rect.IsEmpty() {
        if raster_inducing_scroll {
            *has_empty = true;
        }
        return;
    }
    *list = None;
    picture.LayerRef().SetNeedsDisplayRect(&rect, c);
}

// Native unsigned LayersAsJSON flag value. Unknown/native helper bits survive
// unchanged; only the four source ContentLayerClient flags are inspected here.
#[derive(Clone, Copy, Default)]
pub struct LayerTreeFlags(pub u32);
impl LayerTreeFlags {
    pub fn includes_debug_info(self) -> bool {
        self.0 & (1 << 0) != 0
    }
    pub fn includes_invalidations(self) -> bool {
        self.0 & (1 << 1) != 0
    }
    pub fn includes_detailed_invalidations(self) -> bool {
        self.0 & (1 << 2) != 0
    }
    pub fn includes_paint_records(self) -> bool {
        self.0 & (1 << 6) != 0
    }
}

impl Drop for ContentLayerClientImpl {
    fn drop(&mut self) {
        assert!(
            self.destroyed_,
            "source ClearClient must run with live LayerContext before finalization"
        );
    }
}

// Rust ownership mapping of Oilpan Member<ContentLayerClientImpl> and the
// cc::PictureLayer's nonowning virtual client pointer. Every handle refers to
// the same allocation; all guards below are call-scoped live field borrows.
#[derive(Clone)]
pub struct ContentLayerClientRef(Arc<RwLock<ContentLayerClientImpl>>);
pub type CanvasStateRead<'a> = crate::adapter::main_layer::LiveFieldRead<
    std::sync::RwLockReadGuard<'a, ContentLayerClientImpl>,
    CanvasChildPaintState,
>;
impl ContentLayerClientRef {
    pub fn GetCanvasChildPaintRecordReadLease(
        &self,
        c: &LayerContext<'_, MainFamily>,
    ) -> Option<CanvasChildPaintRecordReadLease> {
        self.0.read().unwrap().GetCanvasChildPaintRecordReadLease(c)
    }
    pub fn AppendAdditionalInfoAsJSON(
        &self,
        flags: LayerTreeFlags,
        layer: &Layer<MainFamily>,
        json: &mut serde_json::Value,
        c: &LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) {
        self.0
            .read()
            .unwrap()
            .AppendAdditionalInfoAsJSON(flags, layer, json, c, services)
    }
    pub fn new(c: &mut LayerContext<'_, MainFamily>, services: &PaintServices) -> Self {
        Self(ContentLayerClientImpl::new(c, services))
    }
    pub fn LayerRef(&self) -> crate::cc::layers::layer::LayerRef<MainFamily> {
        self.0.read().unwrap().Layer().clone()
    }
    pub fn SetTracksRasterInvalidations(&self, value: bool) {
        self.0
            .write()
            .unwrap()
            .raster_invalidator_
            .SetTracksRasterInvalidations(value);
    }
    pub fn SetOldPaintArtifact(&self, artifact: Arc<PaintArtifact>) {
        self.0
            .write()
            .unwrap()
            .raster_invalidator_
            .SetOldPaintArtifact(artifact);
    }
    pub fn HasRasterInducingScroll(&self) -> bool {
        self.0.read().unwrap().HasRasterInducingScroll()
    }
    pub fn UpdateForRasterInducingScroll(&self, chunks: &PaintChunkSubset) {
        self.0
            .write()
            .unwrap()
            .raster_invalidator_
            .UpdateForRasterInducingScroll(chunks);
    }
    pub fn UpdateCcPictureLayer(
        &self,
        pending: &PendingLayer<MainFamily>,
        state: PropertyTreeState<SkRegion>,
        c: &mut LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) {
        // Generate receives only the split invalidation callback fields. It
        // cannot acquire this client lock or dispatch to the whole client.
        self.0
            .write()
            .unwrap()
            .UpdateCcPictureLayer(pending, state, c, services);
    }
    pub fn GetCanvasChildPaintRecord(
        &self,
        c: &LayerContext<'_, MainFamily>,
        services: &PaintServices,
    ) -> Option<CpuCanvasChildPaintRecord<SkRegion>> {
        self.0
            .read()
            .unwrap()
            .GetCanvasChildPaintRecord(c, services)
    }
    pub fn canvas_child_paint_state(&self) -> Option<CanvasStateRead<'_>> {
        let owner = self.0.read().unwrap();
        owner.canvas_child_paint_state_.as_ref()?;
        Some(crate::adapter::main_layer::LiveFieldRead::new(
            owner,
            |client| client.canvas_child_paint_state_.as_ref().unwrap(),
        ))
    }
    pub fn GetRasterInvalidator(
        &self,
    ) -> crate::adapter::main_layer::LiveFieldWrite<
        std::sync::RwLockWriteGuard<'_, ContentLayerClientImpl>,
        RasterInvalidator,
    > {
        crate::adapter::main_layer::LiveFieldWrite::new(
            self.0.write().unwrap(),
            |c| &c.raster_invalidator_,
            |c| &mut c.raster_invalidator_,
        )
    }
    pub fn ApproximateUnsharedMemoryUsage(&self) -> usize {
        self.0.read().unwrap().ApproximateUnsharedMemoryUsage()
    }
    pub fn Release(self, c: &mut LayerContext<'_, MainFamily>) {
        if Arc::strong_count(&self.0) == 1 {
            self.0.write().unwrap().Destroy(c);
        }
        drop(self);
    }
}
